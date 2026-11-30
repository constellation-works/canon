//! `lint`: read a canon's `canon.toml` and standards, then lint them.

use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::config;
use crate::format::{Tree, lint};
use crate::git::{Error as GitError, Repository};
use crate::worktree::{Error as WorktreeError, Worktree};
use std::path::PathBuf;

/// The file a canon's root holds its declaration in.
const CONFIG: &str = "canon.toml";

/// Lint the canon in `dir`, from its working tree or at `rev`. When
/// `canon.toml` cannot be parsed, the standards are not read and the lint
/// reports the declaration's problem alone.
pub(super) fn canon(ctx: &Ctx<'_>, dir: PathBuf, rev: Option<String>) -> Result<Outcome, Error> {
    let (commit, config, tree) = match rev {
        None => {
            let worktree = Worktree::new(dir.clone());
            let config = match worktree.read(CONFIG) {
                Ok(bytes) => text(bytes),
                Err(WorktreeError::NotFound { .. }) => {
                    return Err(Error::NoConfig { dir, commit: None });
                }
                Err(other) => return Err(other.into()),
            };
            let tree = match standards(&config) {
                Some(path) => worktree.tree(&path)?,
                None => Tree::default(),
            };
            (None, config, tree)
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
            let tree = match standards(&config) {
                Some(path) => repository.tree(&commit, &path)?,
                None => Tree::default(),
            };
            (Some(commit), config, tree)
        }
    };
    let report = lint::canon(&config, &tree);
    Ok(Outcome::Linted {
        dir,
        commit,
        report,
    })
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
