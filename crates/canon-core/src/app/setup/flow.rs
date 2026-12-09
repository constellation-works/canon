//! `setup`'s two flows: install, and remove. Each holds the `setup` lock in
//! the data directory, reads the receipt, decides each file with the pure
//! `rule`, writes the files, and records each provider's receipt in one
//! store write once its files are handled.

use super::provider::{self, Target};
use super::rule::{self, Found, Step};
use super::{
    Action, Error, FileReport, FileStatus, Outcome, Provider, ProviderReport, ProviderState,
};
use crate::composition::Ctx;
use crate::contract::Installed;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// The lock two setups of one data directory take in turn.
const LOCK: &str = "setup";

/// What the providers of one run came to: each one's report, the steps
/// the successful ones leave, the first error and whether any succeeded.
#[derive(Default)]
struct Tally {
    reports: Vec<ProviderReport>,
    next: Vec<String>,
    first_failure: Option<Error>,
    succeeded: bool,
}

impl Tally {
    /// Count one provider whose files and receipt are handled. On success
    /// it is reported in `done` with its `steps`; on failure it is reported
    /// skipped with the error and the files handled so far.
    fn record(
        &mut self,
        provider: Provider,
        root: PathBuf,
        result: Result<(), Error>,
        files: Vec<FileReport>,
        (done, steps): (ProviderState, fn(Provider) -> Vec<String>),
    ) {
        match result {
            Ok(()) => {
                self.succeeded = true;
                self.next.extend(steps(provider));
                self.reports.push(ProviderReport {
                    provider,
                    root,
                    state: done,
                    reason: None,
                    files,
                });
            }
            Err(err) => {
                let mut report = skipped(provider, root, failure(&err));
                report.files = files;
                self.reports.push(report);
                self.first_failure.get_or_insert(err);
            }
        }
    }
}

/// Install for `named`, or for each provider whose home exists. Each
/// provider's receipt is committed once its files are handled, so a
/// provider that fails leaves the others recorded; the failing one is
/// reported skipped with its error, and the run fails only when every
/// provider did.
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
    let mut tally = Tally::default();
    let mut refusals = Vec::new();
    for provider in chosen {
        let Some(target) = provider::target(ctx.state().env(), provider) else {
            refusals.push(format!("{}: HOME is not set", provider.title()));
            tally.reports.push(skipped(
                provider,
                PathBuf::new(),
                "HOME is not set".to_owned(),
            ));
            continue;
        };
        let recorded = recorded(&receipt, provider, &root_text(&target.root));
        let refusal = match Worktree::new(target.home.clone()).root_private() {
            Ok(None) if named.is_empty() => continue,
            Ok(None) => Some(format!("{} does not exist", target.home.display())),
            Ok(Some(_)) | Err(_) => guarded(&target.guarded)
                .or_else(|| provider::plugin_installed(&target, !recorded.is_empty())),
        };
        match refusal {
            Some(reason) => {
                refusals.push(format!("{}: {reason}", provider.title()));
                tally
                    .reports
                    .push(skipped(provider, target.root.clone(), reason));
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
    for (target, recorded) in ready {
        let mut files = Vec::new();
        let mut rows = recorded.clone();
        let installed = install_files(&target, &recorded, version, &mut files, &mut rows);
        let committed = commit(ctx, target.provider, &root_text(&target.root), rows);
        tally.record(
            target.provider,
            target.root.clone(),
            installed.and(committed),
            files,
            (ProviderState::Installed, install_steps),
        );
    }
    let Tally {
        mut reports,
        next,
        first_failure,
        succeeded,
    } = tally;
    if let Some(err) = first_failure.filter(|_| !succeeded) {
        return Err(err);
    }
    reports.sort_by_key(|report| report.provider);
    Ok(Outcome {
        action: Action::Install,
        providers: reports,
        next,
    })
}

/// Remove what setup installed for `named`, or for every provider the
/// receipt names. A root that is now a link or open to others is left
/// alone with its receipt; each root's receipt is committed once its files
/// are handled.
pub(super) fn remove(ctx: &Ctx<'_>, named: &[Provider]) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let _hold = store.try_hold(LOCK)?.ok_or(Error::Busy)?;
    let receipt = store.read_before_write()?.setup().all()?;
    let mut roots: BTreeSet<(Provider, String)> = BTreeSet::new();
    for row in &receipt {
        let Some(provider) = Provider::ALL
            .into_iter()
            .find(|known| known.name() == row.provider)
        else {
            continue;
        };
        if named.is_empty() || named.contains(&provider) {
            roots.insert((provider, row.root.clone()));
        }
    }
    let mut tally = Tally::default();
    let mut refusals = Vec::new();
    let any = !roots.is_empty();
    for (provider, root) in roots {
        let root_path = PathBuf::from(&root);
        let mut checked = vec![root_path.clone()];
        if let Some(target) = provider::target(ctx.state().env(), provider)
            && root_text(&target.root) == root
        {
            checked = target.guarded;
        }
        if let Some(reason) = guarded(&checked) {
            refusals.push(format!("{}: {reason}", provider.title()));
            tally.reports.push(skipped(provider, root_path, reason));
            continue;
        }
        let recorded = recorded(&receipt, provider, &root);
        let worktree = Worktree::new(root_path.clone());
        let mut files = Vec::new();
        let mut rows = recorded.clone();
        let removed = remove_files(&worktree, provider, &recorded, &mut files, &mut rows);
        let committed = commit(ctx, provider, &root, rows);
        tally.record(
            provider,
            root_path,
            removed.and(committed),
            files,
            (ProviderState::Removed, remove_steps),
        );
    }
    let Tally {
        reports,
        next,
        first_failure,
        succeeded,
    } = tally;
    // As install: the command fails only when every provider it had to
    // handle was refused or failed.
    if any && !succeeded {
        return Err(first_failure.unwrap_or_else(|| Error::Conflict(refusals.join("; "))));
    }
    Ok(Outcome {
        action: Action::Remove,
        providers: reports,
        next,
    })
}

/// Install one provider's files, then remove the files setup wrote there
/// that no longer ship. `files` gets each file's report and `rows` the
/// receipt as each file leaves it, so a failure part way still records
/// what was done.
fn install_files(
    target: &Target,
    recorded: &BTreeMap<String, Installed>,
    version: &str,
    files: &mut Vec<FileReport>,
    rows: &mut BTreeMap<String, Installed>,
) -> Result<(), Error> {
    let worktree = Worktree::new(target.root.clone());
    worktree.make_closed_root()?;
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
                    worktree.create_closed_dir(parent)?;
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
            FileStatus::Preserved => {}
            FileStatus::Created
            | FileStatus::Updated
            | FileStatus::Unchanged
            | FileStatus::Removed
            | FileStatus::Absent => {
                rows.insert(path.clone(), row(path, rule::digest(shipped)));
            }
        }
        files.push(FileReport {
            path: path.clone(),
            status,
            reason,
        });
    }
    let gone: BTreeMap<String, Installed> = recorded
        .iter()
        .filter(|(path, _)| !target.files.iter().any(|(shipped, _)| shipped == *path))
        .map(|(path, old)| (path.clone(), old.clone()))
        .collect();
    remove_files(&worktree, target.provider, &gone, files, rows)
}

/// Remove each recorded file that still holds what setup wrote, pruning
/// the directories that leaves empty within the provider's own directory.
/// `files` and `rows` are kept as in [`install_files`].
fn remove_files(
    worktree: &Worktree,
    provider: Provider,
    recorded: &BTreeMap<String, Installed>,
    files: &mut Vec<FileReport>,
    rows: &mut BTreeMap<String, Installed>,
) -> Result<(), Error> {
    let own = provider::own_dir(provider);
    for (path, old) in recorded {
        let now = found(worktree, path)?;
        let (status, reason) = match (rule::remove(&now, &old.digest), &now) {
            (Step::Remove, Found::File(bytes)) => match worktree.remove_unchanged(path, bytes) {
                Ok(()) => {
                    prune(worktree, path, own)?;
                    (FileStatus::Removed, None)
                }
                Err(WorktreeError::Changed { .. }) => (
                    FileStatus::Preserved,
                    Some("it changed while setup removed it".to_owned()),
                ),
                Err(other) => return Err(other.into()),
            },
            (Step::Gone, _) => (FileStatus::Absent, None),
            (Step::Preserve(why), _) => (FileStatus::Preserved, Some(why)),
            (Step::Remove | Step::Create | Step::Keep | Step::Update, _) => {
                (FileStatus::Unchanged, None)
            }
        };
        if matches!(status, FileStatus::Removed | FileStatus::Absent) {
            rows.remove(path);
        }
        files.push(FileReport {
            path: path.clone(),
            status,
            reason,
        });
    }
    Ok(())
}

/// Remove the directories above `path` that are left empty, up to and
/// including `own`, never a directory outside it.
fn prune(worktree: &Worktree, path: &str, own: &str) -> Result<(), Error> {
    let mut dir = path;
    while let Some((parent, _)) = dir.rsplit_once('/') {
        let inside = parent == own || parent.starts_with(&format!("{own}/"));
        if !inside || !worktree.prune_dir(parent)? {
            break;
        }
        dir = parent;
    }
    Ok(())
}

/// Why setup refuses to write under `dirs`, if it does: one of them is a
/// link, not a directory, or open to others. A missing one is fine.
fn guarded(dirs: &[PathBuf]) -> Option<String> {
    dirs.iter()
        .find_map(|dir| match Worktree::new(dir.clone()).root_private() {
            Ok(None | Some(true)) => None,
            Ok(Some(false)) => Some(format!(
                "{} is writable by others; run chmod go-w on it",
                dir.display()
            )),
            Err(err) => Some(err.to_string()),
        })
}

/// A provider's failure as its report gives it: the code, then the message.
fn failure(err: &Error) -> String {
    format!("{}: {err}", err.code())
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

/// The receipt's rows for `provider` under `root`, by path.
fn recorded(receipt: &[Installed], provider: Provider, root: &str) -> BTreeMap<String, Installed> {
    receipt
        .iter()
        .filter(|row| row.provider == provider.name() && row.root == root)
        .map(|row| (row.path.clone(), row.clone()))
        .collect()
}

/// Record one provider's rows under `root` in one store write.
fn commit(
    ctx: &Ctx<'_>,
    provider: Provider,
    root: &str,
    rows: BTreeMap<String, Installed>,
) -> Result<(), Error> {
    let rows: Vec<Installed> = rows.into_values().collect();
    ctx.state()
        .store()
        .write(|tx| tx.setup().replace(provider.name(), root, &rows))?;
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
