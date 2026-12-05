//! `list`: read a canon's `foresight.toml` and pair each shipped question
//! with its answer.

use super::{Error, Outcome};
use crate::foresight;
use crate::format::config;
use crate::format::foresight::{self as answers, FILE};
use crate::worktree::{Error as WorktreeError, Worktree};
use std::path::PathBuf;

/// The file a canon's root holds its declaration in.
const CONFIG: &str = "canon.toml";

/// List every shipped question with the answer the canon in `dir` gives it,
/// from the `foresight.toml` in the directory `[canon] path` names. A canon
/// with no `foresight.toml` answers nothing; a malformed one lists nothing.
pub(super) fn list(dir: PathBuf) -> Result<Outcome, Error> {
    let worktree = Worktree::new(dir.clone());
    let config = match worktree.read(CONFIG) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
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
    let mut given = match worktree.read(&format!("{}/{FILE}", canon.path)) {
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
