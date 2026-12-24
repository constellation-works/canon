//! The canon an `adopt` run reads: its mirror's default commit, found as
//! `sync` finds it. Only [`read`], for ids to add, fetches, and only when
//! there is no mirror yet; [`stored`] never does. Slow work, so a caller does
//! it before it takes the worktree lock (STD-03 R1).

use std::path::Path;

use super::Error;
use crate::app::fetch;
use crate::app::sync::{Failure, Head, Located, Refusal, head, locate};
use crate::composition::Ctx;
use crate::git::mirror::validate_fetch;

/// A canon as this run read it.
pub(super) struct Read {
    /// The default commit, its `[canon]` table and its files.
    pub(super) head: Head,
    /// Whether this run fetched the mirror.
    pub(super) fetched: bool,
}

/// Read the canon at `url` for the repository at `root`, after its first
/// fetch when there is no mirror yet.
///
/// # Errors
///
/// [`Error::Git`] with `UrlUnsupported` when no mirror can hold `url`;
/// [`Error::Fetch`] when the first fetch fails; [`Error`] otherwise when the
/// mirror or the canon in it cannot be read.
pub(super) fn read(ctx: &Ctx<'_>, root: &Path, url: &str) -> Result<Read, Error> {
    validate_fetch(url)?;
    if let Some(head) = open(ctx, root, url, false)? {
        return Ok(Read {
            head,
            fetched: false,
        });
    }
    fetch::fill(ctx, root, url.to_owned())?;
    let head = open(ctx, root, url, true)?.ok_or_else(|| not_fetched(root, url))?;
    Ok(Read {
        head,
        fetched: true,
    })
}

/// Read the canon at `url` from the mirror that is there, writing nothing
/// and with no network (STD-01 R31).
///
/// # Errors
///
/// [`Error::NotFetched`] when there is no mirror; otherwise as [`read`].
pub(super) fn stored(ctx: &Ctx<'_>, root: &Path, url: &str) -> Result<Head, Error> {
    validate_fetch(url)?;
    open(ctx, root, url, false)?.ok_or_else(|| not_fetched(root, url))
}

/// The canon in the mirror of `url`; `None` when there is no mirror.
/// `fetched` says whether this run made it, for the error to name.
fn open(ctx: &Ctx<'_>, root: &Path, url: &str, fetched: bool) -> Result<Option<Head>, Error> {
    let refused = |refusal| Error::Canon {
        root: root.to_path_buf(),
        refusal: Box::new(refusal),
        fetched: fetched.then(|| url.to_owned()),
    };
    let (repository, rev) = match locate(ctx.state(), url, None, None)? {
        Located::Found(repository, rev) => (repository, rev),
        Located::NotFetched => return Ok(None),
        Located::NoDataDir => {
            return Err(refused(Refusal::Declaration(fetch::Refusal::NoDataDir)));
        }
    };
    head(&repository, &rev)
        .map(Some)
        .map_err(|failure| match failure {
            Failure::Refused(refusal) => refused(refusal),
            Failure::Git(err) => Error::Git(err),
        })
}

/// There is no mirror of the canon at `url`.
fn not_fetched(root: &Path, url: &str) -> Error {
    Error::NotFetched {
        root: root.to_path_buf(),
        url: url.to_owned(),
    }
}
