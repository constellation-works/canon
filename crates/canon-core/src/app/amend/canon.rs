//! What every `amend` flow reads first and writes last: the canon's
//! declaration, its standards in the working tree and at `HEAD`, the lock
//! that keeps two amends of one canon apart, and the guarded write of the
//! files a change produced.

use canon_store::Hold;
use std::collections::BTreeMap;
use std::path::PathBuf;

use super::Error;
use crate::composition::Ctx;
use crate::format::config::{self, Refusal};
use crate::format::foresight::{self, FILE as FORESIGHT};
use crate::format::lint::Problem;
use crate::format::{FileKind, Tree, standard_id};
use crate::git::{Error as GitError, Repository};
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

/// A file to write: its path beneath the standards directory, the bytes it
/// held when read (`None` for a new file), and its new bytes.
pub(crate) type Write = (String, Option<Vec<u8>>, Vec<u8>);

#[cfg(test)]
type UndoProbe = std::cell::Cell<Option<Box<dyn FnMut(&str)>>>;

#[cfg(test)]
thread_local! {
    pub(super) static BEFORE_ROLLBACK_UNDO: UndoProbe = const { std::cell::Cell::new(None) };
}

/// One file a change leaves different, relative to the canon's root: the
/// bytes it held when read and the bytes it holds after, `None` for a file
/// that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Step {
    /// The file, relative to the root.
    pub(super) path: String,
    /// Its bytes when read; `None` for a new file.
    pub(super) before: Option<Vec<u8>>,
    /// Its bytes after; `None` for a file the change removes.
    pub(super) after: Option<Vec<u8>>,
    /// Whether a new file takes the executable bit.
    pub(super) executable: bool,
}

/// A canon opened for one change, holding its lock until dropped.
pub(crate) struct Canon {
    /// The canon's root.
    pub(crate) worktree: Worktree,
    /// The text of `canon.toml`.
    pub(crate) config: String,
    /// Its `[canon]` table.
    pub(crate) declaration: config::Canon,
    /// The standards directory, beneath the root.
    pub(crate) path: String,
    /// The standards directory's files in the working tree.
    pub(crate) tree: Tree,
    /// The standards directory's files at `HEAD`; empty when `HEAD` has
    /// none.
    pub(crate) head: Tree,
    /// The lock, released when the canon is dropped.
    _hold: Hold,
}

impl Canon {
    /// Every standard directory, `STD-nn` to its directory name, in the
    /// working tree and at `HEAD`.
    pub(crate) fn directories(&self) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        (directories(&self.tree), directories(&self.head))
    }

    /// The foresight answers `after` (the standards directory and the
    /// declaration the change would leave) newly leaves citing a rule of
    /// `standard` that is gone, unknown or retired: each names the question
    /// and the rule. A citation already broken in the working tree is not
    /// this change's to refuse, and nothing else in `foresight.toml` is
    /// looked at.
    pub(crate) fn broken_answers(
        &self,
        after: &Tree,
        declaration: &config::Canon,
        standard: &str,
    ) -> Vec<Problem> {
        let Some(text) = after.text(FORESIGHT) else {
            return Vec::new();
        };
        let before = self
            .tree
            .text(FORESIGHT)
            .map(|text| {
                foresight::citation_problems(&text, &self.declaration, &self.tree, standard)
            })
            .unwrap_or_default();
        foresight::citation_problems(&text, declaration, after, standard)
            .into_iter()
            .filter(|problem| {
                !before.iter().any(|prior| {
                    prior.question == problem.question && prior.citation == problem.citation
                })
            })
            .map(|problem| problem.problem)
            .collect()
    }

    /// Refuse a format 2 canon for `what`, which writes format 1 only.
    pub(crate) fn format_one(&self, what: &str) -> Result<(), Error> {
        if self.declaration.format == config::FORMAT {
            return Ok(());
        }
        Err(Error::Refused {
            code: "format_unsupported",
            message: format!(
                "canon.toml: format {} is not supported by {what}, which writes format {}",
                self.declaration.format,
                config::FORMAT
            ),
        })
    }

    /// Whether `id` is retired in `[canon] retired` and not given out
    /// again by the renumbering.
    pub(super) fn retired(&self, id: &str) -> bool {
        self.declaration.is_retired(id)
    }

    /// Write `steps`, each a file created, replaced or removed. A file that
    /// changed since it was read is refused as `concurrent_edit`: before
    /// anything is written, or, for an edit in the window, by the guarded
    /// write itself (STD-03 R5). A failed step puts back every file this
    /// call changed, newest first; a directory a removal emptied is pruned.
    pub(super) fn apply(&self, steps: &[Step]) -> Result<(), Error> {
        self.write_guarded(
            steps,
            |step| (&step.path, step.before.as_deref(), step.after.as_deref()),
            |step| self.forward(step),
            |step| match (&step.before, &step.after) {
                (None, Some(after)) => {
                    self.remove_created(&step.path, after)?;
                    self.prune(&step.path)
                }
                _ => {
                    let back = Step {
                        path: step.path.clone(),
                        before: step.after.clone(),
                        after: step.before.clone(),
                        executable: step.executable,
                    };
                    self.forward(&back)
                }
            },
        )?;
        for step in steps.iter().filter(|step| step.after.is_none()) {
            self.prune(&step.path)?;
        }
        Ok(())
    }

    /// Recheck the answers file before publishing: a regular `foresight.toml`
    /// that appeared, changed or went away since the tree was read refuses
    /// the change. A directory, a link or any other entry that is not a
    /// regular file is not an answers file on either side of the check, as
    /// `Tree::text` ignores it; it is not read through.
    pub(super) fn check_answers(&self) -> Result<(), Error> {
        let answers = self.at(FORESIGHT);
        let now = match self.worktree.read(&answers) {
            Ok(bytes) => Some(bytes),
            Err(
                WorktreeError::NotFound { .. }
                | WorktreeError::NotRegular { .. }
                | WorktreeError::Link { .. },
            ) => None,
            Err(other) => return Err(other.into()),
        };
        let before = self
            .tree
            .files
            .get(FORESIGHT)
            .filter(|file| file.kind != FileKind::Other)
            .map(|file| &file.bytes);
        if now.as_ref() != before {
            return Err(concurrent(&format!(
                "{answers} changed while the change was prepared; nothing was written, retry"
            )));
        }
        Ok(())
    }

    /// Write `files` (each relative to the standards directory, with the
    /// bytes it held when read, `None` for a new file, and its new bytes).
    /// A file that changed since it was read is refused as
    /// `concurrent_edit`: before anything is written, or, for an edit in the
    /// window, by the replace itself (STD-03 R5). A failed write puts back
    /// every file this call wrote, the failed one included when its rename
    /// happened before the failure.
    pub(crate) fn write(&self, files: &[Write]) -> Result<(), Error> {
        let entries: Vec<Plain<'_>> = files
            .iter()
            .map(|(file, before, after)| Plain {
                path: self.at(file),
                before: before.as_deref(),
                after,
            })
            .collect();
        self.write_guarded(
            &entries,
            |entry| (&entry.path, entry.before, Some(entry.after)),
            |entry| match entry.before {
                Some(expected) => {
                    self.worktree
                        .replace_unchanged(&entry.path, expected, entry.after)
                }
                None => self.worktree.create(&entry.path, entry.after, Mode::Plain),
            },
            |entry| match entry.before {
                Some(bytes) => self
                    .worktree
                    .replace_unchanged(&entry.path, entry.after, bytes),
                None => self.remove_created(&entry.path, entry.after),
            },
        )
    }

    /// A path beneath the standards directory, relative to the root.
    pub(crate) fn at(&self, file: &str) -> String {
        format!("{}/{file}", self.path)
    }

    /// Check every entry against the working tree, run each forward write,
    /// and on failure roll back every applied entry in reverse order.
    fn write_guarded<T>(
        &self,
        entries: &[T],
        parts: impl Fn(&T) -> (&str, Option<&[u8]>, Option<&[u8]>),
        forward: impl Fn(&T) -> Result<(), WorktreeError>,
        undo: impl Fn(&T) -> Result<(), WorktreeError>,
    ) -> Result<(), Error> {
        for entry in entries {
            let (path, before, _) = parts(entry);
            if self.read_optional(path)?.as_deref() != before {
                return Err(concurrent(&format!(
                    "{path} changed while the change was prepared; nothing was written, retry"
                )));
            }
        }
        let mut applied: Vec<&T> = Vec::new();
        for entry in entries {
            match forward(entry) {
                Ok(()) => applied.push(entry),
                // Someone else's bytes are there: this write never landed.
                Err(write @ (WorktreeError::Changed { .. } | WorktreeError::Exists { .. })) => {
                    return Err(self.rollback(write, &applied, &parts, &undo));
                }
                // The write may have landed before the failure.
                Err(write) => {
                    applied.push(entry);
                    return Err(self.rollback(write, &applied, &parts, &undo));
                }
            }
        }
        Ok(())
    }

    /// Put back each entry in `applied` whose file still holds this run's
    /// result, newest first, after `write` failed. A file holding anything
    /// else holds nothing of this run and is left alone.
    fn rollback<T>(
        &self,
        write: WorktreeError,
        applied: &[&T],
        parts: &impl Fn(&T) -> (&str, Option<&[u8]>, Option<&[u8]>),
        undo: &impl Fn(&T) -> Result<(), WorktreeError>,
    ) -> Error {
        let mut cleanup = Vec::new();
        let mut remaining = Vec::new();
        for entry in applied.iter().rev() {
            let (path, _, after) = parts(entry);
            let current = match self.read_optional(path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    remaining.push(path.to_owned());
                    cleanup.push(error);
                    continue;
                }
            };
            if current.as_deref() != after {
                continue;
            }
            #[cfg(test)]
            BEFORE_ROLLBACK_UNDO.with(|slot| {
                if let Some(mut probe) = slot.take() {
                    probe(path);
                    let replacement = slot.take();
                    slot.set(replacement.or(Some(probe)));
                }
            });
            if let Err(error) = undo(entry) {
                remaining.push(path.to_owned());
                cleanup.push(error);
            }
        }
        if cleanup.is_empty() {
            return write.into();
        }
        Error::Rollback {
            write,
            cleanup,
            remaining,
        }
    }

    /// Remove a file this change created only while it still holds
    /// `expected`; an already-absent file is already in its original state.
    fn remove_created(&self, path: &str, expected: &[u8]) -> Result<(), WorktreeError> {
        match self.worktree.remove_unchanged(path, expected) {
            Ok(()) => Ok(()),
            Err(WorktreeError::Changed { .. }) if !self.worktree.exists_unlinked(path)? => Ok(()),
            Err(other) => Err(other),
        }
    }

    /// Read `path` in the working tree; missing returns `None`.
    fn read_optional(&self, path: &str) -> Result<Option<Vec<u8>>, WorktreeError> {
        match self.worktree.read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(WorktreeError::NotFound { .. }) => Ok(None),
            Err(other) => Err(other),
        }
    }

    /// Carry out one step.
    fn forward(&self, step: &Step) -> Result<(), WorktreeError> {
        match (&step.before, &step.after) {
            (None, Some(after)) => {
                if let Some((parent, _)) = step.path.rsplit_once('/') {
                    self.worktree.create_dir(parent)?;
                }
                let mode = if step.executable {
                    Mode::Executable
                } else {
                    Mode::Plain
                };
                self.worktree.create(&step.path, after, mode)
            }
            (Some(before), Some(after)) => {
                self.worktree.replace_unchanged(&step.path, before, after)
            }
            (Some(before), None) => self.worktree.remove_unchanged(&step.path, before),
            (None, None) => Ok(()),
        }
    }

    /// Remove each directory above `path` that a removal left empty, up to
    /// the canon's root.
    fn prune(&self, path: &str) -> Result<(), WorktreeError> {
        let mut at = path;
        while let Some((parent, _)) = at.rsplit_once('/') {
            if !self.worktree.prune_dir(parent)? {
                break;
            }
            at = parent;
        }
        Ok(())
    }
}

/// One plain file write normalized to a root-relative path: the bytes
/// expected before writing (`None` for a new file) and the bytes written.
struct Plain<'files> {
    path: String,
    before: Option<&'files [u8]>,
    after: &'files [u8],
}

/// Open the format 1 canon whose `canon.toml` is in `dir` for one change:
/// take its lock, then read its declaration, its standards and its `HEAD`.
pub(crate) fn open(ctx: &Ctx<'_>, dir: PathBuf) -> Result<Canon, Error> {
    let canon = open_for(ctx, dir, None)?;
    canon.format_one("upkeep")?;
    Ok(canon)
}

/// Open a canon and check an optional inbox destination against its declaration.
pub(crate) fn open_for(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    expected: Option<&str>,
) -> Result<Canon, Error> {
    let worktree = Worktree::new(dir.clone());
    // A missing root or `canon.toml` is `canon_not_found`, before the lock
    // resolves the root's path; the file is read again under the lock.
    if !worktree.exists(config::FILE)? {
        return Err(Error::NoConfig { dir });
    }
    let lock = lock_name(&worktree)?;
    let hold = ctx
        .state()
        .store()
        .try_hold(&lock)
        .map_err(Error::Store)?
        .ok_or_else(|| {
            concurrent(&format!(
                "another amend of {} is running; nothing was written, retry",
                dir.display()
            ))
        })?;
    let bytes = match worktree.read(config::FILE) {
        Ok(bytes) => bytes,
        Err(WorktreeError::NotFound { .. }) => return Err(Error::NoConfig { dir }),
        Err(other) => return Err(other.into()),
    };
    let config = String::from_utf8(bytes).map_err(|_| Error::Refused {
        code: "config_invalid",
        message: format!("{}: is not valid UTF-8", config::FILE),
    })?;
    let declaration = match config::read(&config) {
        Ok(parsed) => parsed.canon.ok_or_else(|| Error::Refused {
            code: "vendored_copy",
            message: format!(
                "{}: canon.toml has no [canon]; amend writes the canon itself, then adopters sync",
                dir.display()
            ),
        })?,
        Err(
            refusal @ (Refusal::FormatUnsupported(_)
            | Refusal::AdoptFormatUnsupported(_)
            | Refusal::Invalid(_)),
        ) => {
            return Err(Error::Refused {
                code: refusal.code(),
                message: refusal.message_for(config::LATEST),
            });
        }
    };
    if let Some(expected) = expected
        && expected != declaration.name
    {
        return Err(Error::CanonMismatch {
            expected: expected.to_owned(),
            actual: declaration.name.clone(),
        });
    }
    let path = declaration.path.clone();
    let repository = Repository::new(dir.clone(), ctx.state().search_path().cloned());
    let commit = repository.commit("HEAD").map_err(|err| {
        if matches!(err, GitError::Unavailable { .. }) {
            return Error::Git(err);
        }
        Error::Refused {
            code: "workspace_not_a_checkout",
            message: format!(
                "{}: not a git checkout with a commit at HEAD to compare the canon against ({err})",
                dir.display()
            ),
        }
    })?;
    let head = match repository.tree(&commit, &path) {
        Ok(tree) => tree,
        Err(GitError::NotFound { .. }) => Tree::default(),
        Err(other) => return Err(other.into()),
    };
    let tree = match worktree.tree(&path) {
        Ok(tree) => tree,
        Err(WorktreeError::NotFound { .. }) => Tree::default(),
        Err(other) => return Err(other.into()),
    };
    Ok(Canon {
        worktree,
        config,
        declaration,
        path,
        tree,
        head,
        _hold: hold,
    })
}

/// The data-directory lock an amend of the canon in `worktree` holds:
/// `amend-` and a hash of the root's resolved path, so every spelling of
/// the root names one lock.
pub(super) fn lock_name(worktree: &Worktree) -> Result<String, Error> {
    Ok(format!("amend-{}", worktree.lock_key()?))
}

/// The `concurrent_edit` refusal.
pub(super) fn concurrent(message: &str) -> Error {
    Error::Refused {
        code: "concurrent_edit",
        message: message.to_owned(),
    }
}

/// Each standard directory of `tree`: `STD-nn` to its name.
fn directories(tree: &Tree) -> BTreeMap<String, String> {
    tree.files
        .keys()
        .filter_map(|path| path.split_once('/'))
        .filter_map(|(directory, _)| Some((standard_id(directory)?, directory.to_owned())))
        .collect()
}
