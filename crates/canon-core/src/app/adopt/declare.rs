//! `adopt`: check the ids to add against the canon without the worktree
//! lock, then, under it, read `canon.toml`, change its `[adopt] standards`
//! in memory and write it back whole.

use std::path::{Path, PathBuf};

use super::{Change, Checked, Error, Outcome, canon, rule};
use crate::app::sync::Refusal as CanonRefusal;
use crate::composition::Ctx;
use crate::format::adopt::{self, Refusal};
use crate::format::config::{self, Adopt};
use crate::git::Error as GitError;
use crate::git::mirror::validate_publication;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

/// A change computed from one read of `canon.toml`, not yet written.
struct Edit {
    /// The file as read; `None` when there is none.
    source: Option<String>,
    /// The whole new text.
    text: String,
    /// The canon's URL in the new text.
    url: String,
    /// The declared standards in the new text.
    standards: Vec<String>,
}

/// Change `ids` in the declaration at `root`. Ids to add are first looked
/// up in the canon, which may fetch its first mirror: slow work, done before
/// the worktree lock is taken (STD-03 R1). The lock then covers a fresh read
/// and the durable write, which replaces the file whole, keeping its mode,
/// or creates it. The change is refused when the canon declared by then is
/// not the one the ids were looked up in. Nothing is vendored.
pub(super) fn declare(
    ctx: &Ctx<'_>,
    root: PathBuf,
    change: Change,
    ids: Vec<String>,
    canon: Option<&str>,
) -> Result<Outcome, Error> {
    let worktree = Worktree::new(root.clone());
    let edit = || edit(&worktree, &root, change, &ids, canon);
    let looked_up = match change {
        Change::Add => {
            // A change the file refuses is refused before any fetch.
            let url = edit()?.url;
            let checked = look_up(ctx, &root, &url, &ids)?;
            Some((url, checked))
        }
        Change::Remove => None,
    };
    let _hold = worktree.hold_root()?;
    let Edit {
        source,
        text,
        url,
        standards,
    } = edit()?;
    let checked = match looked_up {
        Some((known, _)) if known != url => {
            return Err(WorktreeError::Changed {
                path: config::FILE.to_owned(),
            }
            .into());
        }
        Some((_, checked)) => checked,
        None => Checked::NotNeeded,
    };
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
        checked,
    })
}

/// Read `canon.toml` in `worktree` and compute its new text, which is read
/// back before it is returned.
fn edit(
    worktree: &Worktree,
    root: &Path,
    change: Change,
    ids: &[String],
    canon: Option<&str>,
) -> Result<Edit, Error> {
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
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
    let text = adopt::change(source.as_deref(), change, ids, canon).map_err(refused)?;
    let declared = |text: &str| config::parse(text).ok().and_then(|parsed| parsed.adopt);
    // Only a new table takes the URL. It meets the rules `sync` holds the
    // declared one to before it reaches a file that is committed.
    if let Some(url) = canon
        && source.as_deref().and_then(declared).is_none()
    {
        validate_publication(url)?;
    }
    let (url, standards) = declared(&text)
        .map(
            |Adopt {
                 canon, standards, ..
             }| (canon, standards),
        )
        .unwrap_or_default();
    Ok(Edit {
        source,
        text,
        url,
        standards,
    })
}

/// Refuse any of `ids` the canon at `url` does not offer. A canon no mirror
/// can hold, such as one at a local path, is not read.
fn look_up(ctx: &Ctx<'_>, root: &Path, url: &str, ids: &[String]) -> Result<Checked, Error> {
    let read = match canon::read(ctx, root, url) {
        Ok(read) => read,
        Err(Error::Git(GitError::UrlUnsupported { .. })) => return Ok(Checked::NoMirror),
        Err(err) => return Err(err),
    };
    let fetched = read.fetched.then(|| url.to_owned());
    match rule::offers(&read.head.canon, &read.head.tree, ids) {
        Ok(()) => Ok(Checked::Offered { fetched }),
        Err(refusal) => Err(Error::Canon {
            root: root.to_path_buf(),
            refusal: Box::new(CanonRefusal::Vendor(refusal)),
            fetched,
        }),
    }
}
