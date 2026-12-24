//! The canon an `adopt` run reads: its mirror's default commit, found as
//! `sync` finds it, after the first fetch when there is no mirror yet. A
//! mirror that is there is read as it is, with no network. Slow work, so a
//! caller does it before it takes the worktree lock (STD-03 R1).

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

/// Read the canon at `url` for the repository at `root`.
///
/// # Errors
///
/// [`Error::Git`] with `UrlUnsupported` when no mirror can hold `url`;
/// [`Error::Fetch`] when the first fetch fails; [`Error`] otherwise when the
/// mirror or the canon in it cannot be read.
pub(super) fn read(ctx: &Ctx<'_>, root: &Path, url: &str) -> Result<Read, Error> {
    validate_fetch(url)?;
    let mut located = locate(ctx.state(), url, None, None)?;
    let fetched = matches!(located, Located::NotFetched);
    if fetched {
        fetch::fill(ctx, root, url.to_owned())?;
        located = locate(ctx.state(), url, None, None)?;
    }
    let refused = |refusal| Error::Canon {
        root: root.to_path_buf(),
        refusal: Box::new(refusal),
        fetched: fetched.then(|| url.to_owned()),
    };
    let (repository, rev) = match located {
        Located::Found(repository, rev) => (repository, rev),
        Located::NotFetched => {
            return Err(refused(Refusal::NotFetched {
                url: url.to_owned(),
            }));
        }
        Located::NoDataDir => {
            return Err(refused(Refusal::Declaration(fetch::Refusal::NoDataDir)));
        }
    };
    let head = head(&repository, &rev).map_err(|failure| match failure {
        Failure::Refused(refusal) => refused(refusal),
        Failure::Git(err) => Error::Git(err),
    })?;
    Ok(Read { head, fetched })
}
