//! `lint`: read a canon's `canon.toml` and standards, then lint them.

use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::Tree;
use crate::format::config;
use crate::format::lint::{self, Problem, Severity};
use crate::git::{Error as GitError, Repository};
use crate::worktree::{Error as WorktreeError, Worktree};
use std::path::PathBuf;

/// The file a canon's root holds its declaration in.
const CONFIG: &str = "canon.toml";

/// What reading the standards directory gave.
enum Read {
    /// No `path`: the declaration does not parse, and the lint says why.
    Nothing,
    /// The standards' files.
    Tree(Tree),
    /// `path` names no directory beneath the root.
    Missing(String),
}

/// Lint the canon in `dir`, from its working tree or at `rev`. When
/// `canon.toml` cannot be parsed, the standards are not read and the lint
/// reports the declaration's problem alone. A `path` that names no directory
/// beneath the root is a problem in the report, not a failure.
pub(super) fn canon(ctx: &Ctx<'_>, dir: PathBuf, rev: Option<String>) -> Result<Outcome, Error> {
    let (commit, config, read) = match rev {
        None => {
            let worktree = Worktree::new(dir.clone());
            let config = match worktree.read(CONFIG) {
                Ok(bytes) => text(bytes),
                Err(WorktreeError::NotFound { .. }) => {
                    return Err(Error::NoConfig { dir, commit: None });
                }
                Err(other) => return Err(other.into()),
            };
            let read = match standards(&config) {
                None => Read::Nothing,
                Some(path) if !beneath(&path) => Read::Missing(path),
                Some(path) => match worktree.tree(&path) {
                    Ok(tree) => Read::Tree(tree),
                    Err(
                        WorktreeError::OutsideRoot { .. }
                        | WorktreeError::Link { .. }
                        | WorktreeError::NotFound { .. }
                        | WorktreeError::NotRegular { .. },
                    ) => Read::Missing(path),
                    Err(other) => return Err(other.into()),
                },
            };
            (None, config, read)
        }
        Some(rev) => {
            let search_path = ctx.state().search_path().cloned();
            let repository = Repository::new(dir.clone(), search_path);
            let commit = repository.commit(&rev)?;
            let config = match repository.read(&commit, CONFIG) {
                Ok(bytes) => text(bytes),
                Err(GitError::NotFound { .. }) => {
                    let commit = Some(commit);
                    return Err(Error::NoConfig { dir, commit });
                }
                Err(other) => return Err(other.into()),
            };
            let read = match standards(&config) {
                None => Read::Nothing,
                Some(path) if !beneath(&path) => Read::Missing(path),
                Some(path) => match repository.tree(&commit, &path) {
                    Ok(tree) => Read::Tree(tree),
                    Err(
                        GitError::OutsideRoot { .. }
                        | GitError::NotFound { .. }
                        | GitError::NotDirectory { .. },
                    ) => Read::Missing(path),
                    Err(other) => return Err(other.into()),
                },
            };
            (Some(commit), config, read)
        }
    };
    let report = match read {
        Read::Nothing => lint::canon(&config, &Tree::default()),
        Read::Tree(tree) => lint::canon(&config, &tree),
        Read::Missing(path) => {
            let mut report = lint::canon(&config, &Tree::default());
            report.problems.push(missing(&path));
            report
        }
    };
    Ok(Outcome::Linted {
        dir,
        commit,
        report,
    })
}

/// Whether `path` names a directory beneath the root: not empty, and no
/// segment empty, `.` or `..`. The readers refuse most of the rest; this
/// also catches the root itself, which they would read whole.
fn beneath(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// The problem for a `path` that names no directory beneath the root.
fn missing(path: &str) -> Problem {
    Problem {
        standard: "canon".to_owned(),
        code: "layout_missing",
        severity: Severity::Error,
        message: format!("canon.toml: path {path:?} names no directory beneath the canon root"),
    }
}

/// The directory `[canon] path` names, when the declaration parses.
fn standards(config: &str) -> Option<String> {
    config::parse(config).ok()?.canon.map(|canon| canon.path)
}

/// The bytes as text; invalid UTF-8 is replaced, and the lint reports the
/// declaration as invalid TOML.
fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}
