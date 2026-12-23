//! `adopt`: read `canon.toml`, change its `[adopt] standards` in memory,
//! then write it back whole.

use std::path::PathBuf;

use super::{Change, Error, Outcome};
use crate::composition::Ctx;
use crate::format::adopt::{self, Refusal};
use crate::format::config;
use crate::git::mirror::validate_publication;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

/// Change `ids` in the declaration at `root`. The new text is computed and
/// read back before it replaces the file whole, keeping its mode, or is
/// created new. The worktree lock covers the read and the durable write.
/// Nothing from a canon is read or vendored.
pub(super) fn declare(
    _ctx: &Ctx<'_>,
    root: PathBuf,
    change: Change,
    ids: Vec<String>,
    canon: Option<&str>,
) -> Result<Outcome, Error> {
    let worktree = Worktree::new(root.clone());
    let _hold = worktree.hold_root()?;
    let refused = |refusal| Error::Refused {
        root: root.clone(),
        refusal,
    };
    let source = match worktree.read(config::FILE) {
        Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| {
            refused(Refusal::Config(config::Refusal::Invalid(
                "is not valid UTF-8".to_owned(),
            )))
        })?),
        Err(WorktreeError::NotFound { .. }) => None,
        Err(other) => return Err(other.into()),
    };
    let text = adopt::change(source.as_deref(), change, &ids, canon).map_err(refused)?;
    let declared = |text: &str| config::parse(text).ok().and_then(|parsed| parsed.adopt);
    // Only a new table takes the URL. It meets the rules `sync` holds the
    // declared one to before it reaches a file that is committed.
    if let Some(url) = canon
        && source.as_deref().and_then(declared).is_none()
    {
        validate_publication(url)?;
    }
    let standards = declared(&text)
        .map(|adopt| adopt.standards)
        .unwrap_or_default();
    // Check again for edits from writers that do not take the lock.
    let created = source.is_none();
    match &source {
        None => worktree
            .create(config::FILE, text.as_bytes(), Mode::Plain)
            .map_err(|err| {
                if let WorktreeError::Exists { path } = err {
                    WorktreeError::Changed { path }
                } else {
                    err
                }
            })?,
        Some(read) => worktree.replace_unchanged(config::FILE, read.as_bytes(), text.as_bytes())?,
    }
    Ok(Outcome::Declared {
        root,
        change,
        ids,
        standards,
        created,
    })
}
