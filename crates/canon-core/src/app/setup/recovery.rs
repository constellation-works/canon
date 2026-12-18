//! A provider's durable instruction and its replay under setup.lock.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::file::{Replay, guarded, install_files, removal_aside, remove_files};
use super::provider::{self, Target};
use super::rule::digest;
use super::{Action, Error, FileReport, Provider};
use crate::composition::Ctx;
use crate::contract::{Installed, PendingSetup};
use crate::format::is_plain_segment;
use crate::worktree::{Error as WorktreeError, Worktree};

#[derive(Serialize, Deserialize)]
enum Operation {
    Install(Vec<(String, Vec<u8>)>),
    Remove,
}

/// The old binary's inputs to the conditional file rules. Never take
/// replacement bytes from the recovering binary.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    provider: String,
    root: PathBuf,
    identity: Option<(u64, u64)>,
    version: String,
    recorded: BTreeMap<String, Installed>,
    operation: Operation,
}

impl Decision {
    pub(super) fn install(
        target: &Target,
        recorded: BTreeMap<String, Installed>,
    ) -> Result<Self, Error> {
        let tree = Worktree::new(target.root.clone());
        tree.make_closed_root()?;
        Ok(Self {
            provider: target.provider.name().to_owned(),
            root: target.root.clone(),
            identity: tree.root_identity()?,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            recorded,
            operation: Operation::Install(
                target
                    .files
                    .iter()
                    .map(|(path, bytes)| (path.clone(), bytes.to_vec()))
                    .collect(),
            ),
        })
    }

    pub(super) fn remove(
        provider: Provider,
        root: PathBuf,
        recorded: BTreeMap<String, Installed>,
    ) -> Result<Self, Error> {
        let tree = Worktree::new(root.clone());
        Ok(Self {
            provider: provider.name().to_owned(),
            root,
            identity: tree.root_identity()?,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            recorded,
            operation: Operation::Remove,
        })
    }

    pub(super) fn pending(&self) -> Result<PendingSetup, Error> {
        let decision = serde_json::to_string(self).map_err(|_| invalid())?;
        Ok(PendingSetup {
            provider: self.provider.clone(),
            digest: digest(decision.as_bytes()),
            decision,
        })
    }

    pub(super) fn start(
        &self,
        ctx: &Ctx<'_>,
        provider: Provider,
        files: &mut Vec<FileReport>,
    ) -> Result<(), Error> {
        self.validate(provider)?;
        let pending = self.pending()?;
        self.ensure_asides_absent(provider, &pending.digest)?;
        ctx.state()
            .store()
            .write(|tx| tx.setup().decide(&pending))?;
        self.apply(ctx, provider, &pending.digest, files)
    }

    fn ensure_asides_absent(&self, provider: Provider, operation_id: &str) -> Result<(), Error> {
        let paths = match &self.operation {
            Operation::Install(payload) => self
                .recorded
                .keys()
                .filter(|path| !payload.iter().any(|(shipped, _)| shipped == *path))
                .map(String::as_str)
                .collect::<Vec<_>>(),
            Operation::Remove => self.recorded.keys().map(String::as_str).collect(),
        };
        let worktree = Worktree::new(self.root.clone());
        for path in paths {
            let aside = removal_aside(provider, operation_id, path);
            match worktree.exists(&aside) {
                Ok(false) => {}
                Ok(true) => {
                    return Err(Error::Conflict(format!(
                        "setup recovery path {aside} is already occupied"
                    )));
                }
                // A symlinked ancestor means no unlinked aside directory exists
                // under the root; `remove_files` will preserve `path` without
                // crossing the link.
                Err(WorktreeError::Link { .. }) => {}
                Err(other) => return Err(other.into()),
            }
        }
        Ok(())
    }

    fn validate(&self, provider: Provider) -> Result<(), Error> {
        let prefix = format!("{}/", provider::own_dir(provider));
        let valid = |path: &str| path.starts_with(&prefix) && path.split('/').all(is_plain_segment);
        if self.provider != provider.name()
            || self.version.is_empty()
            || !self.root.is_absolute()
            || self.root.to_str().is_none()
            || self.recorded.iter().any(|(path, row)| {
                !valid(path)
                    || row.path != *path
                    || row.provider != self.provider
                    || Some(row.root.as_str()) != self.root.to_str()
                    || row.digest.len() != 64
                    || !row.digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(invalid());
        }
        match &self.operation {
            Operation::Install(files) => {
                let mut seen = BTreeSet::new();
                if self.identity.is_none()
                    || files.is_empty()
                    || files
                        .iter()
                        .any(|(path, _)| !valid(path) || !seen.insert(path))
                {
                    return Err(invalid());
                }
            }
            Operation::Remove if self.recorded.is_empty() => return Err(invalid()),
            Operation::Remove => {}
        }
        Ok(())
    }

    fn apply(
        &self,
        ctx: &Ctx<'_>,
        provider: Provider,
        operation_id: &str,
        files: &mut Vec<FileReport>,
    ) -> Result<(), Error> {
        let tree = Worktree::new(self.root.clone());
        if tree.root_private()? == Some(false) || tree.root_identity()? != self.identity {
            return Err(Error::Conflict("setup directory was replaced".into()));
        }
        let mut rows = self.recorded.clone();
        match &self.operation {
            Operation::Install(payload) => install_files(
                &tree,
                provider,
                payload,
                &self.recorded,
                &Replay {
                    version: &self.version,
                    operation_id,
                },
                files,
                &mut rows,
            )?,
            Operation::Remove => remove_files(
                &tree,
                provider,
                &self.recorded,
                operation_id,
                files,
                &mut rows,
            )?,
        }
        let root = self.root.to_str().ok_or_else(invalid)?;
        let rows: Vec<_> = rows.into_values().collect();
        ctx.state()
            .store()
            .write(|tx| tx.setup().replace(provider.name(), root, &rows))?;
        Ok(())
    }
}

/// Recover the saved root for a failure report even when validation failed.
/// This is diagnostic only; replay still validates the whole decision.
pub(super) fn reported_root(pending: &PendingSetup) -> Option<PathBuf> {
    serde_json::from_str::<Decision>(&pending.decision)
        .ok()
        .map(|decision| decision.root)
}

pub(super) fn recover(
    ctx: &Ctx<'_>,
    provider: Provider,
    pending: &PendingSetup,
) -> Result<(Action, PathBuf, Vec<FileReport>), Error> {
    if digest(pending.decision.as_bytes()) != pending.digest {
        return Err(invalid());
    }
    let decision: Decision = serde_json::from_str(&pending.decision).map_err(|_| invalid())?;
    // A missing optional field would otherwise deserialize as None.
    if decision.pending()?.decision != pending.decision {
        return Err(invalid());
    }
    decision.validate(provider)?;
    match &decision.operation {
        Operation::Install(_) => {
            let target = provider::target(ctx.state().env(), provider)
                .filter(|target| target.root == decision.root)
                .ok_or_else(|| {
                    Error::Conflict("restore the original setup directory to recover".into())
                })?;
            if let Some(reason) = guarded(&target.guarded) {
                return Err(Error::Conflict(reason));
            }
            if Worktree::new(target.home.clone()).root_private()? != Some(true) {
                return Err(Error::Conflict(
                    "restore the original provider home to recover".into(),
                ));
            }
            if let Some(reason) = provider::plugin_installed(&target, true) {
                return Err(Error::Conflict(reason));
            }
        }
        Operation::Remove => {
            let checked = provider::removal_guarded(ctx.state().env(), provider, &decision.root);
            if let Some(reason) = guarded(&checked) {
                return Err(Error::Conflict(reason));
            }
        }
    }
    let action = match &decision.operation {
        Operation::Install(_) => Action::Install,
        Operation::Remove => Action::Remove,
    };
    let mut files = Vec::new();
    decision.apply(ctx, provider, &pending.digest, &mut files)?;
    Ok((action, decision.root, files))
}

fn invalid() -> Error {
    Error::Conflict("incomplete or invalid setup decision".into())
}
