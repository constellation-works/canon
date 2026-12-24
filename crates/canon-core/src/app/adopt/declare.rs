//! `adopt`: check the ids to add against the canon without the worktree
//! lock, then, under it, read `canon.toml`, change its `[adopt] standards`
//! in memory and write it back whole. A new table takes the canon's format.

use std::path::{Path, PathBuf};

use super::{Change, Checked, Detected, Error, Outcome, canon, rule};
use crate::app::sync::{Head, Refusal as CanonRefusal};
use crate::composition::Ctx;
use crate::format::adopt::{self, Edited, Refusal};
use crate::format::config;
use crate::format::lint::adopter;
use crate::format::vocabulary;
use crate::git::Error as GitError;
use crate::git::mirror::validate_publication;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

/// A change computed from one read of `canon.toml`, not yet written.
struct Edit {
    /// The file as read; `None` when there is none.
    source: Option<String>,
    /// The new text and what it declares.
    edited: Edited,
}

/// What the ids to add were looked up in, before the lock.
struct LookedUp {
    /// The canon's URL then.
    url: String,
    /// Whether the ids were looked up.
    checked: Checked,
    /// The format a new table takes: the canon's, or the first when no
    /// mirror can hold the canon, so none was read.
    format: u32,
    /// Whether there was no `[adopt]` table then.
    started: bool,
    /// What profile detection found in the repository, when a format 2 table
    /// is to be started.
    detected: Option<Detected>,
}

/// Change `ids` in the declaration at `root`. Ids to add are first looked
/// up in the canon, which may fetch its first mirror: slow work, done before
/// the worktree lock is taken (STD-03 R1), as is the walk of the repository
/// for a new format 2 table's notice. The lock then covers a fresh read and
/// the durable write, which replaces the file whole, keeping its mode, or
/// creates it. The change is refused when the canon declared by then is not
/// the one the ids were looked up in, or the `[adopt]` table they were to
/// join is gone. Nothing is vendored.
pub(super) fn declare(
    ctx: &Ctx<'_>,
    root: PathBuf,
    change: Change,
    ids: Vec<String>,
    canon: Option<&str>,
) -> Result<Outcome, Error> {
    let worktree = Worktree::new(root.clone());
    let edit = |format| edit(&worktree, &root, change, &ids, canon, format);
    let looked_up = match change {
        Change::Add => {
            // A change the file refuses is refused before any fetch.
            let first = edit(config::FORMAT)?.edited;
            let url = first.adopt.canon;
            let (checked, head) = look_up(ctx, &root, &url, &ids)?;
            let format = head
                .as_ref()
                .map_or(config::FORMAT, |head| head.canon.format);
            let detected = match (&checked, head) {
                (Checked::Offered { fetched }, Some(head))
                    if first.started && head.canon.format >= 2 =>
                {
                    Some(matched(&worktree, &root, &head, fetched.as_deref())?)
                }
                _ => None,
            };
            Some(LookedUp {
                url,
                checked,
                format,
                started: first.started,
                detected,
            })
        }
        Change::Remove => None,
    };
    let _hold = worktree.hold_root()?;
    let format = looked_up
        .as_ref()
        .map_or(config::FORMAT, |looked| looked.format);
    let Edit { source, edited } = edit(format)?;
    let (checked, detected) = match looked_up {
        Some(looked) if looked.url != edited.adopt.canon || (edited.started && !looked.started) => {
            return Err(WorktreeError::Changed {
                path: config::FILE.to_owned(),
            }
            .into());
        }
        Some(looked) => (looked.checked, looked.detected),
        None => (Checked::NotNeeded, None),
    };
    // Check again for edits from writers that do not take the lock.
    let created = source.is_none();
    match &source {
        None => worktree
            .create(config::FILE, edited.text.as_bytes(), Mode::Plain)
            .map_err(|err| {
                if let WorktreeError::Exists { path } = err {
                    WorktreeError::Changed { path }
                } else {
                    err
                }
            })?,
        Some(read) => {
            worktree.replace_unchanged(config::FILE, read.as_bytes(), edited.text.as_bytes())?;
        }
    }
    Ok(Outcome::Declared {
        root,
        change,
        ids,
        standards: edited.adopt.standards,
        created,
        checked,
        warnings: edited.warnings,
        // A table that appeared meanwhile was not started by this run.
        detected: detected.filter(|_| edited.started),
    })
}

/// Read `canon.toml` in `worktree` and compute its new text, which is read
/// back before it is returned. A new table gets `format`.
fn edit(
    worktree: &Worktree,
    root: &Path,
    change: Change,
    ids: &[String],
    canon: Option<&str>,
    format: u32,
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
    let edited = adopt::change(source.as_deref(), change, ids, canon, format).map_err(refused)?;
    // Only a new table takes the URL. It meets the rules `sync` holds the
    // declared one to before it reaches a file that is committed.
    if let Some(url) = canon
        && edited.started
    {
        validate_publication(url)?;
    }
    Ok(Edit { source, edited })
}

/// Refuse any of `ids` the canon at `url` does not offer, and give the canon
/// read. A canon no mirror can hold, such as one at a local path, is not
/// read.
fn look_up(
    ctx: &Ctx<'_>,
    root: &Path,
    url: &str,
    ids: &[String],
) -> Result<(Checked, Option<Head>), Error> {
    let read = match canon::read(ctx, root, url) {
        Ok(read) => read,
        Err(Error::Git(GitError::UrlUnsupported { .. })) => return Ok((Checked::NoMirror, None)),
        Err(err) => return Err(err),
    };
    let fetched = read.fetched.then(|| url.to_owned());
    match rule::offers(&read.head.canon, &read.head.tree, ids) {
        Ok(()) => Ok((Checked::Offered { fetched }, Some(read.head))),
        Err(refusal) => Err(Error::Canon {
            root: root.to_path_buf(),
            refusal: Box::new(CanonRefusal::Vendor(refusal)),
            fetched,
        }),
    }
}

/// The profile keys of the format 2 canon `head` whose `detect` globs match
/// a file in `worktree`, or why walking `worktree` failed. A vocabulary
/// `sync` would refuse is refused, and the refusal names `fetched`, the
/// canon's URL when this run fetched its first mirror.
fn matched(
    worktree: &Worktree,
    root: &Path,
    head: &Head,
    fetched: Option<&str>,
) -> Result<Detected, Error> {
    let invalid = |reason: String| Error::Canon {
        root: root.to_path_buf(),
        refusal: Box::new(CanonRefusal::Canon(reason)),
        fetched: fetched.map(str::to_owned),
    };
    let text = head
        .tree
        .text(vocabulary::FILE)
        .ok_or_else(|| invalid(format!("{} is missing", vocabulary::FILE)))?;
    let (found, problems) = vocabulary::parse(&text);
    if let Some(problem) = problems.into_iter().next() {
        return Err(invalid(problem));
    }
    match worktree.file_names() {
        Ok(names) => Ok(Detected::Matched(
            adopter::detected(&found, &names).into_iter().collect(),
        )),
        Err(err) => Ok(Detected::Unread {
            reason: err.to_string(),
        }),
    }
}
