//! `canon gap`: file an item under the next id, and the canon a directory
//! names, which filing and listing both read.

use super::rule::{self, Named, NewItem};
use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::vendor::LOCK;
use crate::format::vendor::lock::Lock;
use crate::worktree::{Error as WorktreeError, Worktree};
use std::path::Path;

/// `canon.toml`, at a canon's or an adopter's root.
const CONFIG: &str = "canon.toml";

/// Check the item and resolve its canon before any side effect, then
/// assign the next id and store it in one write.
pub(super) fn file(ctx: &Ctx<'_>, new: NewItem) -> Result<Outcome, Error> {
    let now = ctx.now();
    let now = now.replace_nanosecond(0).unwrap_or(now);
    let store = ctx.state().store();
    let canon = match new.canon.clone() {
        Some(canon) => canon,
        None => canon_of(&new.dir)?.ok_or_else(|| Error::CanonUnknown {
            dir: new.dir.clone(),
        })?,
    };
    let mut new = new;
    if new.repo.is_none() {
        new.repo = repo_of(&new.dir);
    }
    // Every refusal of the input runs before the store is created
    // (STD-02 R34): the id here is a placeholder, assigned again below.
    rule::item(
        new.clone(),
        &canon,
        canon_store::contract::ItemId::FIRST,
        now,
    )?;

    // The id is decided inside the write, against what the store holds
    // under its write lock.
    let item = store.write(|tx| {
        let id = rule::next_id(tx.inbox().last_row()?)
            .ok_or_else(|| cw_base::Error::from(Error::IdExhausted { path: store.path() }))?;
        let item = rule::item(new, &canon, id, now).map_err(cw_base::Error::from)?;
        tx.inbox().put(&item)?;
        Ok(item)
    })?;
    tracing::info!(id = %item.id, kind = %item.kind, "inbox item filed");
    Ok(Outcome::Changed {
        item,
        path: store.path(),
    })
}

/// The canon `dir` belongs to, by name: `[canon] name` of its `canon.toml`,
/// or for an adopter the canon its vendored lock names. `None` when `dir`
/// has no `canon.toml`, or one that neither hosts nor adopts a canon, or an
/// adopter with no lock yet.
pub(super) fn canon_of(dir: &Path) -> Result<Option<String>, Error> {
    let worktree = Worktree::new(dir.to_path_buf());
    let Some(config) = text(&worktree, CONFIG)? else {
        return Ok(None);
    };
    match rule::named(&config)? {
        Named::Canon(name) => Ok(Some(name)),
        Named::Neither => Ok(None),
        Named::Adopter(path) => {
            let Some(lock) = text(&worktree, &format!("{path}/{LOCK}"))? else {
                return Ok(None);
            };
            let lock = Lock::parse(&lock).map_err(|err| Error::Declaration {
                code: "lock_invalid",
                message: format!("{path}/{LOCK}: {err}"),
            })?;
            Ok(Some(lock.canon.name))
        }
    }
}

/// The name of `dir` when it is a git checkout's root, its toplevel:
/// where an item surfaced when `--repo` names nothing. `None` for a
/// directory that is not a checkout's root, or has no plain name.
fn repo_of(dir: &Path) -> Option<String> {
    let worktree = Worktree::new(dir.to_path_buf());
    let root = worktree.resolved().ok()?;
    if !Worktree::new(root.clone()).holds_git() {
        return None;
    }
    root.file_name()?.to_str().map(str::to_owned)
}

/// The file at `path` as text, or `None` when it or the root is absent.
fn text(worktree: &Worktree, path: &str) -> Result<Option<String>, Error> {
    match worktree.read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| Error::Invalid(format!("{path} is not UTF-8"))),
        Err(WorktreeError::NotFound { .. } | WorktreeError::NotDirectory { .. }) => Ok(None),
        Err(err) => Err(err.into()),
    }
}
