//! `setup`'s two flows: install, and remove. Each holds the `setup` lock in
//! the data directory, reads the receipt, decides each file with the pure
//! `rule`, writes the files, and records the receipt in one store write.

use super::provider::{self, Target};
use super::rule::{self, Found, Step};
use super::{
    Action, Error, FileReport, FileStatus, Outcome, Provider, ProviderReport, ProviderState,
};
use crate::composition::Ctx;
use crate::contract::Installed;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The lock two setups of one data directory take in turn.
const LOCK: &str = "setup";

/// One provider's receipt rows to store, under its root.
struct Receipt {
    provider: Provider,
    root: String,
    rows: Vec<Installed>,
}

/// Install for `named`, or for each provider whose home exists.
pub(super) fn install(ctx: &Ctx<'_>, named: &[Provider]) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let _hold = store.try_hold(LOCK)?.ok_or(Error::Busy)?;
    let receipt = store.read_before_write()?.setup().all()?;
    let chosen: Vec<Provider> = if named.is_empty() {
        Provider::ALL.to_vec()
    } else {
        named.to_vec()
    };
    let mut ready = Vec::new();
    let mut reports = Vec::new();
    let mut refusals = Vec::new();
    for provider in chosen {
        let Some(target) = provider::target(ctx.state().env(), provider) else {
            refusals.push(format!("{}: HOME is not set", provider.title()));
            reports.push(skipped(
                provider,
                PathBuf::new(),
                "HOME is not set".to_owned(),
            ));
            continue;
        };
        let recorded = recorded(&receipt, &target);
        let refusal = match Worktree::new(target.home.clone()).root_private() {
            Ok(None) if named.is_empty() => continue,
            Ok(None) => Some(format!("{} does not exist", target.home.display())),
            Ok(Some(false)) => Some(format!(
                "{} is writable by others; run chmod go-w on it",
                target.home.display()
            )),
            Ok(Some(true)) => provider::plugin_installed(&target, !recorded.is_empty()),
            Err(err) => Some(err.to_string()),
        };
        match refusal {
            Some(reason) => {
                refusals.push(format!("{}: {reason}", provider.title()));
                reports.push(skipped(provider, target.root.clone(), reason));
            }
            None => ready.push((target, recorded)),
        }
    }
    if ready.is_empty() {
        return Err(if refusals.is_empty() {
            Error::NoProvider
        } else {
            Error::Conflict(refusals.join("; "))
        });
    }
    let version = env!("CARGO_PKG_VERSION");
    let mut receipts = Vec::new();
    let mut next = Vec::new();
    for (target, recorded) in ready {
        let (report, rows) = install_one(&target, &recorded, version)?;
        next.extend(install_steps(target.provider));
        receipts.push(Receipt {
            provider: target.provider,
            root: root_text(&target.root),
            rows,
        });
        reports.push(report);
    }
    commit(ctx, &receipts)?;
    reports.sort_by_key(|report| report.provider);
    Ok(Outcome {
        action: Action::Install,
        providers: reports,
        next,
    })
}

/// Remove what setup installed for `named`, or for every provider the
/// receipt names.
pub(super) fn remove(ctx: &Ctx<'_>, named: &[Provider]) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let _hold = store.try_hold(LOCK)?.ok_or(Error::Busy)?;
    let receipt = store.read_before_write()?.setup().all()?;
    let mut roots: BTreeMap<(Provider, String), Vec<&Installed>> = BTreeMap::new();
    for row in &receipt {
        let Some(provider) = Provider::ALL
            .into_iter()
            .find(|known| known.name() == row.provider)
        else {
            continue;
        };
        if named.is_empty() || named.contains(&provider) {
            roots
                .entry((provider, row.root.clone()))
                .or_default()
                .push(row);
        }
    }
    let mut reports = Vec::new();
    let mut receipts = Vec::new();
    let mut next = Vec::new();
    for ((provider, root), rows) in roots {
        let worktree = Worktree::new(PathBuf::from(&root));
        let mut files = Vec::new();
        let mut kept = Vec::new();
        for row in rows {
            let step = rule::remove(&found(&worktree, &row.path)?, &row.digest);
            let report = apply_removal(&worktree, &row.path, step)?;
            if report.status == FileStatus::Preserved {
                kept.push(row.clone());
            }
            files.push(report);
        }
        next.extend(remove_steps(provider));
        reports.push(ProviderReport {
            provider,
            root: PathBuf::from(&root),
            state: ProviderState::Removed,
            reason: None,
            files,
        });
        receipts.push(Receipt {
            provider,
            root,
            rows: kept,
        });
    }
    commit(ctx, &receipts)?;
    Ok(Outcome {
        action: Action::Remove,
        providers: reports,
        next,
    })
}

/// Install one provider's files, then remove the files setup wrote there
/// that no longer ship; return its report and its receipt rows.
fn install_one(
    target: &Target,
    recorded: &BTreeMap<String, Installed>,
    version: &str,
) -> Result<(ProviderReport, Vec<Installed>), Error> {
    let worktree = Worktree::new(target.root.clone());
    let mut files = Vec::new();
    let mut rows = Vec::new();
    let row = |path: &str, digest: String| Installed {
        provider: target.provider.name().to_owned(),
        root: root_text(&target.root),
        path: path.to_owned(),
        digest,
        version: version.to_owned(),
    };
    for (path, shipped) in &target.files {
        let before = recorded.get(path);
        let now = found(&worktree, path)?;
        let step = rule::install(&now, shipped, before.map(|row| row.digest.as_str()));
        let (status, reason) = match step {
            Step::Create => {
                if let Some((parent, _)) = path.rsplit_once('/') {
                    worktree.create_dir(parent)?;
                }
                worktree.create(path, shipped, Mode::Plain)?;
                (FileStatus::Created, None)
            }
            Step::Update => {
                // The rule updates only a file it read.
                let Found::File(old) = &now else {
                    return Err(Error::Conflict(format!(
                        "{path} changed while setup read it"
                    )));
                };
                worktree.replace_unchanged(path, old, shipped)?;
                (FileStatus::Updated, None)
            }
            Step::Keep => (FileStatus::Unchanged, None),
            Step::Preserve(why) => (FileStatus::Preserved, Some(why)),
            Step::Remove | Step::Gone => (FileStatus::Unchanged, None),
        };
        match status {
            FileStatus::Preserved => rows.extend(before.cloned()),
            FileStatus::Created
            | FileStatus::Updated
            | FileStatus::Unchanged
            | FileStatus::Removed
            | FileStatus::Absent => rows.push(row(path, rule::digest(shipped))),
        }
        files.push(FileReport {
            path: path.clone(),
            status,
            reason,
        });
    }
    for (path, old) in recorded {
        if target.files.iter().any(|(shipped, _)| shipped == path) {
            continue;
        }
        let step = rule::remove(&found(&worktree, path)?, &old.digest);
        let report = apply_removal(&worktree, path, step)?;
        if report.status == FileStatus::Preserved {
            rows.push(old.clone());
        }
        files.push(report);
    }
    let report = ProviderReport {
        provider: target.provider,
        root: target.root.clone(),
        state: ProviderState::Installed,
        reason: None,
        files,
    };
    Ok((report, rows))
}

/// Carry out a removal step on `path`, pruning the directories it leaves
/// empty, and report it.
fn apply_removal(worktree: &Worktree, path: &str, step: Step) -> Result<FileReport, Error> {
    let (status, reason) = match step {
        Step::Remove => {
            worktree.remove_file(path)?;
            let mut dir = path;
            while let Some((parent, _)) = dir.rsplit_once('/') {
                if !worktree.prune_dir(parent)? {
                    break;
                }
                dir = parent;
            }
            (FileStatus::Removed, None)
        }
        Step::Gone => (FileStatus::Absent, None),
        Step::Preserve(why) => (FileStatus::Preserved, Some(why)),
        Step::Create | Step::Keep | Step::Update => (FileStatus::Unchanged, None),
    };
    Ok(FileReport {
        path: path.to_owned(),
        status,
        reason,
    })
}

/// What is at `path`: a file's bytes, nothing, or something setup leaves.
fn found(worktree: &Worktree, path: &str) -> Result<Found, Error> {
    match worktree.read(path) {
        Ok(bytes) => Ok(Found::File(bytes)),
        Err(WorktreeError::NotFound { .. }) => Ok(Found::Missing),
        Err(
            err @ (WorktreeError::Link { .. }
            | WorktreeError::NotRegular { .. }
            | WorktreeError::TooLarge { .. }),
        ) => Ok(Found::Other(err.to_string())),
        Err(other) => Err(other.into()),
    }
}

/// The receipt's rows for `target`, by path.
fn recorded(receipt: &[Installed], target: &Target) -> BTreeMap<String, Installed> {
    let root = root_text(&target.root);
    receipt
        .iter()
        .filter(|row| row.provider == target.provider.name() && row.root == root)
        .map(|row| (row.path.clone(), row.clone()))
        .collect()
}

/// Record every provider's rows in one store write.
fn commit(ctx: &Ctx<'_>, receipts: &[Receipt]) -> Result<(), Error> {
    ctx.state().store().write(|tx| {
        for receipt in receipts {
            tx.setup()
                .replace(receipt.provider.name(), &receipt.root, &receipt.rows)?;
        }
        Ok(())
    })?;
    Ok(())
}

/// A provider left alone, and why.
fn skipped(provider: Provider, root: PathBuf, reason: String) -> ProviderReport {
    ProviderReport {
        provider,
        root,
        state: ProviderState::Skipped,
        reason: Some(reason),
        files: Vec::new(),
    }
}

/// A root as the receipt keys it.
fn root_text(root: &std::path::Path) -> String {
    root.display().to_string()
}

/// What is left after installing for `provider`: its MCP entry, which setup
/// never writes into another program's configuration, and a restart.
fn install_steps(provider: Provider) -> Vec<String> {
    let restart = format!("restart {} to load the canon skill", provider.title());
    match provider {
        Provider::Claude => vec![
            "claude mcp add --scope user canon -- canon mcp".to_owned(),
            restart,
        ],
        Provider::Codex => vec!["codex mcp add canon -- canon mcp".to_owned(), restart],
        Provider::Antigravity => vec![restart],
    }
}

/// What is left after removing for `provider`: the MCP entry its user added.
fn remove_steps(provider: Provider) -> Vec<String> {
    match provider {
        Provider::Claude => vec!["claude mcp remove --scope user canon".to_owned()],
        Provider::Codex => vec!["codex mcp remove canon".to_owned()],
        Provider::Antigravity => Vec::new(),
    }
}
