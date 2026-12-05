//! `list`: read a canon's `foresight.toml` and pair each shipped question
//! with its answer.

use super::{Error, Outcome};
use crate::format::config;
use crate::format::foresight::question as foresight;
use crate::format::foresight::{self as answers, FILE};
use crate::worktree::{Error as WorktreeError, Worktree};
use std::path::PathBuf;

/// The file a canon's root holds its declaration in.
const CONFIG: &str = "canon.toml";

/// List every shipped question with the answer the canon in `dir` gives it,
/// from the `foresight.toml` in the directory `[canon] path` names. A canon
/// with no `foresight.toml` answers nothing; a malformed one, or one that is
/// not a regular file, lists nothing, and so does a `path` that names no
/// directory. A file past the read cap fails as the read's own error, as
/// in `lint`.
pub(super) fn list(dir: PathBuf) -> Result<Outcome, Error> {
    let worktree = Worktree::new(dir.clone());
    let config = match worktree.read(CONFIG) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|err| Error::Config {
            code: "config_invalid",
            message: format!(
                "{CONFIG}: is not valid UTF-8 (invalid byte at offset {})",
                err.utf8_error().valid_up_to()
            ),
        })?,
        Err(WorktreeError::NotFound { .. }) => return Err(Error::NoConfig { dir }),
        Err(other) => return Err(other.into()),
    };
    let canon = config::parse(&config)
        .map_err(|refusal| Error::Config {
            code: refusal.code(),
            message: refusal.message(),
        })?
        .canon
        .ok_or_else(|| Error::NoCanon { dir: dir.clone() })?;
    let path = canon.path;
    if !worktree.exists(&path)? {
        return Err(Error::NoStandards { path });
    }
    let mut given = match worktree.read(&format!("{path}/{FILE}")) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes).map_err(|err| {
                let offset = err.utf8_error().valid_up_to();
                Error::Invalid(format!(
                    "{FILE}: is not valid UTF-8 (invalid byte at offset {offset})"
                ))
            })?;
            answers::parse(&text).map_err(Error::Invalid)?
        }
        Err(WorktreeError::NotFound { .. }) => answers::Answers::new(),
        Err(WorktreeError::NotDirectory { .. }) => return Err(Error::NoStandards { path }),
        Err(WorktreeError::Link { .. } | WorktreeError::NotRegular { .. }) => {
            return Err(Error::Invalid(format!("{FILE}: is not a regular file")));
        }
        Err(other) => return Err(other.into()),
    };
    let questions = foresight::questions()
        .into_iter()
        .map(|question| {
            let answer = given.remove(&question.id);
            (question, answer)
        })
        .collect();
    Ok(Outcome::Listed { dir, questions })
}
