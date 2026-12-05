//! `adopt`: read `canon.toml`, change its `[adopt] standards` in memory,
//! then write it back whole.

use super::{Change, Error, Outcome};
use crate::composition::Ctx;
use crate::format::adopt::{self, Refusal};
use crate::format::config;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};
use std::path::PathBuf;

/// The file a repository holds its declaration in.
const CONFIG: &str = "canon.toml";

/// Change `ids` in the declaration at `root`. The new text is computed and
/// read back before anything is written; then it replaces the file whole
/// (staged and renamed, keeping its mode) only while the file still holds
/// the bytes read, or is created new when there was no file. Nothing from
/// a canon is read or vendored.
pub(super) fn declare(
    _ctx: &Ctx<'_>,
    root: PathBuf,
    change: Change,
    ids: Vec<String>,
    canon: Option<&str>,
) -> Result<Outcome, Error> {
    let worktree = Worktree::new(root.clone());
    let refused = |refusal| Error::Refused {
        root: root.clone(),
        refusal,
    };
    let source = match worktree.read(CONFIG) {
        Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| {
            refused(Refusal::Config(config::Refusal::Invalid(
                "is not valid UTF-8".to_owned(),
            )))
        })?),
        Err(WorktreeError::NotFound { .. }) => None,
        Err(other) => return Err(other.into()),
    };
    let text = adopt::change(source.as_deref(), change, &ids, canon).map_err(refused)?;
    let standards = config::parse(&text)
        .ok()
        .and_then(|parsed| parsed.adopt)
        .map(|declared| declared.standards)
        .unwrap_or_default();
    // The file is written only while it still holds what was read, so a
    // concurrent edit is refused (`concurrent_edit`), never lost.
    let created = source.is_none();
    match &source {
        None => worktree
            .create(CONFIG, text.as_bytes(), Mode::Plain)
            .map_err(|err| {
                if let WorktreeError::Exists { path } = err {
                    WorktreeError::Changed { path }
                } else {
                    err
                }
            })?,
        Some(read) => worktree.replace_unchanged(CONFIG, read.as_bytes(), text.as_bytes())?,
    }
    Ok(Outcome::Declared {
        root,
        change,
        ids,
        standards,
        created,
    })
}
