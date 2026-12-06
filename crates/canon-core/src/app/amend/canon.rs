//! What every `amend` flow reads first and writes last: the canon's
//! declaration, its standards in the working tree and at `HEAD`, the lock
//! that keeps two amends of one canon apart, and the guarded write of the
//! files a change produced.

use super::Error;
use crate::composition::Ctx;
use crate::format::config::{self, Refusal};
use crate::format::foresight::{self, FILE as FORESIGHT};
use crate::format::lint::Problem;
use crate::format::{FileKind, Tree, standard_id};
use crate::git::{Error as GitError, Repository};
use crate::worktree::{Error as WorktreeError, Mode, Worktree};
use canon_store::Hold;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A file to write: its path beneath the standards directory, the bytes it
/// held when read (`None` for a new file), and its new bytes.
pub(crate) type Write = (String, Option<Vec<u8>>, Vec<u8>);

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

    /// The foresight answers `after` (the standards directory the change
    /// would leave) newly leaves citing a rule of `standard` that is gone,
    /// unknown or retired: each names the question and the rule. A citation
    /// already broken in the working tree is not this change's to refuse,
    /// and nothing else in `foresight.toml` is looked at.
    pub(crate) fn broken_answers(&self, after: &Tree, standard: &str) -> Vec<Problem> {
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
        foresight::citation_problems(&text, &self.declaration, after, standard)
            .into_iter()
            .filter(|problem| {
                !before.iter().any(|prior| {
                    prior.question == problem.question && prior.citation == problem.citation
                })
            })
            .map(|problem| problem.problem)
            .collect()
    }

    /// Whether `id` is retired in `[canon] retired`.
    pub(super) fn retired(&self, id: &str) -> bool {
        self.declaration
            .retired
            .iter()
            .any(|retired| retired.id == id)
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
        for (file, before, _) in files {
            let at = self.at(file);
            let now = match self.worktree.read(&at) {
                Ok(bytes) => Some(bytes),
                Err(WorktreeError::NotFound { .. }) => None,
                Err(other) => return Err(other.into()),
            };
            if now != *before {
                return Err(concurrent(&format!(
                    "{at} changed while the change was prepared; nothing was written, retry"
                )));
            }
        }
        let mut touched: Vec<Touched<'_>> = Vec::new();
        for (file, before, after) in files {
            let at = self.at(file);
            let written = match before {
                Some(expected) => self.worktree.replace_unchanged(&at, expected, after),
                None => self.worktree.create(&at, after, Mode::Plain),
            };
            match written {
                Ok(()) => touched.push((at, before.as_deref(), after)),
                // Someone else's bytes are there: this write never landed.
                Err(write @ (WorktreeError::Changed { .. } | WorktreeError::Exists { .. })) => {
                    return Err(self.restore(write, &touched));
                }
                // The rename may have landed before the failure.
                Err(write) => {
                    touched.push((at, before.as_deref(), after));
                    return Err(self.restore(write, &touched));
                }
            }
        }
        Ok(())
    }

    /// A path beneath the standards directory, relative to the root.
    pub(crate) fn at(&self, file: &str) -> String {
        format!("{}/{file}", self.path)
    }

    /// Put back each file in `touched` that holds this run's bytes, newest
    /// first, after `write` failed. A file holding anything else holds
    /// nothing of this run and is left alone.
    fn restore(&self, write: WorktreeError, touched: &[Touched<'_>]) -> Error {
        let mut cleanup = Vec::new();
        let mut remaining = Vec::new();
        for (at, before, after) in touched.iter().rev() {
            let current = match self.worktree.read(at) {
                Ok(bytes) => Some(bytes),
                Err(WorktreeError::NotFound { .. }) => None,
                Err(error) => {
                    remaining.push(at.clone());
                    cleanup.push(error);
                    continue;
                }
            };
            if current.as_deref() != Some(*after) {
                continue;
            }
            let undone = match before {
                Some(bytes) => self.worktree.replace_unchanged(at, after, bytes),
                None => self.worktree.remove_file(at),
            };
            if let Err(error) = undone {
                remaining.push(at.clone());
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
}

/// A file a write may have changed: its path relative to the root, the
/// bytes to put back (`None`: remove it), and the bytes this run wrote.
type Touched<'files> = (String, Option<&'files [u8]>, &'files [u8]);

/// Open the canon whose `canon.toml` is in `dir` for one change: take its
/// lock, then read its declaration, its standards and its `HEAD`.
pub(crate) fn open(ctx: &Ctx<'_>, dir: PathBuf) -> Result<Canon, Error> {
    open_for(ctx, dir, None)
}

/// Open a canon and check an optional inbox destination against its declaration.
pub(super) fn open_for(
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
    let declaration = match config::parse(&config) {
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
                message: refusal.message(),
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
