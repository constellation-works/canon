//! Conditional file operations shared by setup and journal replay.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::provider;
use super::rule::{self, Found, Step};
use super::{Error, FileReport, FileStatus, Provider};
use crate::contract::Installed;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

/// Inputs saved by one journal entry and reused while replaying it.
pub(super) struct Replay<'a> {
    /// The version whose files this operation installs.
    pub(super) version: &'a str,
    /// The stable digest used to name recoverable removal asides.
    pub(super) operation_id: &'a str,
}

/// Apply a saved payload and retire files it no longer ships.
pub(super) fn install_files(
    worktree: &Worktree,
    provider: Provider,
    payload: &[(String, Vec<u8>)],
    recorded: &BTreeMap<String, Installed>,
    replay: &Replay<'_>,
    files: &mut Vec<FileReport>,
    rows: &mut BTreeMap<String, Installed>,
) -> Result<(), Error> {
    let row = |path: &str, digest: String| Installed {
        provider: provider.name().to_owned(),
        root: worktree.root().display().to_string(),
        path: path.to_owned(),
        digest,
        version: replay.version.to_owned(),
    };
    for (path, shipped) in payload {
        let before = recorded.get(path);
        let now = found(worktree, path)?;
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
        .filter(|(path, _)| !payload.iter().any(|(shipped, _)| shipped == *path))
        .map(|(path, old)| (path.clone(), old.clone()))
        .collect();
    remove_files(worktree, provider, &gone, replay.operation_id, files, rows)
}

/// Remove each recorded file that still holds what setup wrote, pruning
/// the directories that leaves empty within the provider's own directory.
/// `files` and `rows` are kept as in [`install_files`].
pub(super) fn remove_files(
    worktree: &Worktree,
    provider: Provider,
    recorded: &BTreeMap<String, Installed>,
    operation_id: &str,
    files: &mut Vec<FileReport>,
    rows: &mut BTreeMap<String, Installed>,
) -> Result<(), Error> {
    let own = provider::own_dir(provider);
    for (path, old) in recorded {
        let aside = removal_aside(provider, operation_id, path);
        worktree.recover_remove_aside(path, &old.digest, &aside)?;
        let now = found(worktree, path)?;
        let (status, reason) = match (rule::remove(&now, &old.digest), &now) {
            (Step::Remove, Found::File(bytes)) => {
                match worktree.remove_unchanged_aside(path, bytes, &aside) {
                    Ok(()) => {
                        prune(worktree, path, own)?;
                        (FileStatus::Removed, None)
                    }
                    Err(WorktreeError::Changed { .. }) => (
                        FileStatus::Preserved,
                        Some("it changed while setup removed it".to_owned()),
                    ),
                    Err(other) => return Err(other.into()),
                }
            }
            (Step::Gone, _) => {
                prune(worktree, path, own)?;
                (FileStatus::Absent, None)
            }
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

/// A stable sibling name for this decided removal. It is derived from the
/// journal digest so recovery can find a file moved aside before interruption.
pub(super) fn removal_aside(provider: Provider, operation_id: &str, path: &str) -> String {
    let key = format!("{}\0{operation_id}\0{path}", provider.name());
    let name = format!(".canon-setup-{}.del", rule::digest(key.as_bytes()));
    path.rsplit_once('/')
        .map_or(name.clone(), |(parent, _)| format!("{parent}/{name}"))
}

/// Remove the directories above `path` that are left empty, up to and
/// including `own`, never a directory outside it.
fn prune(worktree: &Worktree, path: &str, own: &str) -> Result<(), Error> {
    let mut dir = path;
    while let Some((parent, _)) = dir.rsplit_once('/') {
        let inside = parent == own || parent.starts_with(&format!("{own}/"));
        if !inside {
            break;
        }
        // Keep walking up if a nested directory is already gone so an empty
        // ancestor up to `own` is still pruned.
        if !worktree.prune_dir(parent)? && worktree.exists_unlinked(parent)? {
            break;
        }
        dir = parent;
    }
    Ok(())
}

/// Why setup refuses to write under `dirs`, if it does: one of them is a
/// link, not a directory, or open to others. A missing one is fine.
pub(super) fn guarded(dirs: &[PathBuf]) -> Option<String> {
    dirs.iter().find_map(|dir| {
        if !dir.is_absolute()
            || dir
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        {
            return Some(format!(
                "{} is not an absolute setup directory without '..'",
                dir.display()
            ));
        }
        // Inspect ancestors in traversal order, including those above
        // an environment override. Only the guarded directories require
        // private modes (a shared temporary parent is legitimate). An
        // ancestor may be a link only the superuser can replace or redirect
        // (macOS `/var`); a guarded directory is never a link.
        let mut prefix = PathBuf::new();
        for part in dir.components() {
            prefix.push(part);
            let at = Worktree::new(prefix.clone());
            if prefix != *dir && matches!(at.root_is_protected_link(), Ok(true)) {
                continue;
            }
            if let Err(err) = at.root_private() {
                return Some(err.to_string());
            }
        }
        match Worktree::new(dir.clone()).root_private() {
            Ok(None | Some(true)) => None,
            Ok(Some(false)) => Some(format!(
                "{} is writable by others; run chmod go-w on it",
                dir.display()
            )),
            Err(err) => Some(err.to_string()),
        }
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
            | WorktreeError::NotDirectory { .. }
            | WorktreeError::TooLarge { .. }),
        ) => Ok(Found::Other(err.to_string())),
        Err(other) => Err(other.into()),
    }
}
