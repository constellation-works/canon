//! `canon gap`: file an item under the next id, and the canon a directory
//! names, which filing and listing both read.

use canon_store::contract::{Item, ItemId};
use std::path::Path;

use super::backend::{self, Access, Inbox};
use super::redact::Redactor;
use super::rule::{self, Named, NewItem};
use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::config;
use crate::format::config::{FORMAT, LATEST};
use crate::format::vendor::LOCK;
use crate::format::vendor::lock::{Lock, Unreadable};
use crate::git::Repository;
use crate::worktree::{Error as WorktreeError, Worktree};

/// Check the item and resolve its canon before any side effect, then
/// assign the next id and store it in one write. `--repo` defaults to DIR's
/// name when DIR is a checkout's root.
pub(super) fn file(ctx: &Ctx<'_>, new: NewItem) -> Result<Outcome, Error> {
    let canon = match new.canon.clone() {
        Some(canon) => canon,
        None => canon_of(&new.dir)?.ok_or_else(|| Error::CanonUnknown {
            dir: new.dir.clone(),
        })?,
    };
    let mut new = new;
    if new.repo.is_none() {
        new.repo = repo_of(ctx, &new.dir);
    }
    let inbox = Inbox::open(ctx.state(), Access::Write)?;
    let item = filed(ctx, &inbox, new, &canon)?;
    Ok(Outcome::Changed {
        item,
        path: inbox.path(),
    })
}

/// Put `new` for `canon` in `inbox` under the next id, as given: no field
/// is defaulted. Every refusal of the input runs before the store is
/// created (STD-02 R34); a command backend assigns the id itself. Every
/// free-text field passes the redactor before it is sent or stored
/// (STD-05 R13).
pub(super) fn filed(
    ctx: &Ctx<'_>,
    inbox: &Inbox<'_>,
    new: NewItem,
    canon: &str,
) -> Result<Item, Error> {
    let now = super::stamp(ctx);
    let store = ctx.state().store();
    let redactor = Redactor::from_env(ctx.state().env());
    // The id here is a placeholder, assigned again below.
    let checked = redactor.item(rule::item(new.clone(), canon, ItemId::FIRST, now)?)?;
    if let Some(call) = inbox.command() {
        let item = backend::add(call, &checked)?;
        tracing::info!(id = %item.id, kind = %item.kind, "inbox item filed with the backend");
        return Ok(item);
    }

    // The id is decided inside the write, against what the store holds
    // under its write lock.
    let item = store.write(|tx| {
        let id = rule::next_id(tx.inbox().last_row()?)
            .ok_or_else(|| cw_base::Error::from(Error::IdExhausted { path: store.path() }))?;
        let item = rule::item(new, canon, id, now)
            .and_then(|item| redactor.item(item))
            .map_err(cw_base::Error::from)?;
        tx.inbox().put(&item)?;
        Ok(item)
    })?;
    tracing::info!(id = %item.id, kind = %item.kind, "inbox item filed");
    Ok(item)
}

/// The canon `dir` belongs to, by name: `[canon] name` of its `canon.toml`,
/// or for an adopter the canon its vendored lock names. `None` when `dir`
/// has no `canon.toml`, or one that neither hosts nor adopts a canon, or an
/// adopter with no lock yet.
pub(super) fn canon_of(dir: &Path) -> Result<Option<String>, Error> {
    let worktree = Worktree::new(dir.to_path_buf());
    let Some(config) = text(&worktree, config::FILE, "config_invalid")? else {
        return Ok(None);
    };
    match rule::named(&config)? {
        Named::Canon(name) => Ok(Some(name)),
        Named::Neither => Ok(None),
        Named::Adopter(path) => {
            let Some(lock) = text(&worktree, &format!("{path}/{LOCK}"), "lock_invalid")? else {
                return Ok(None);
            };
            let lock = Lock::parse(&lock).map_err(|err| match err {
                Unreadable::FormatUnsupported(found) => Error::Declaration {
                    code: "format_unsupported",
                    message: format!(
                        "{path}/{LOCK}: format {found} is not supported; this tool reads formats {FORMAT} and {LATEST}"
                    ),
                },
                Unreadable::Invalid(reason) => Error::Declaration {
                    code: "lock_invalid",
                    message: format!("{path}/{LOCK}: {reason}"),
                },
            })?;
            Ok(Some(lock.canon.name))
        }
    }
}

/// The name of `dir` when it is a git checkout's root, its toplevel:
/// where an item surfaced when `--repo` names nothing. `None` for a
/// directory that is not a checkout's root (an empty or invalid `.git`
/// entry is none, as git decides), or has no plain name.
fn repo_of(ctx: &Ctx<'_>, dir: &Path) -> Option<String> {
    let worktree = Worktree::new(dir.to_path_buf());
    let root = worktree.resolved().ok()?;
    if !Worktree::new(root.clone()).holds_git()
        || !Repository::new(root.clone(), ctx.state().search_path().cloned()).is_checkout()
    {
        return None;
    }
    root.file_name()?.to_str().map(str::to_owned)
}

/// The file at `path` as text, or `None` when it or the root is absent. A
/// root or a directory on the way that is a file is refused, not absent. A
/// file that is not UTF-8 is refused with the declaration `code` its parse
/// failure would carry, as `lint` does (docs/reference.md).
fn text(worktree: &Worktree, path: &str, code: &'static str) -> Result<Option<String>, Error> {
    match worktree.read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|err| Error::Declaration {
                code,
                message: format!(
                    "{path}: is not valid UTF-8 (invalid byte at offset {})",
                    err.utf8_error().valid_up_to()
                ),
            }),
        Err(WorktreeError::NotFound { .. }) => Ok(None),
        Err(err) => Err(err.into()),
    }
}
