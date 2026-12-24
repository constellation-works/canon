//! `fetch`: read the declared canon URL, or take the given one when nothing
//! is declared (beside a declaration, another one is refused), then clone its
//! mirror or bring it up to date. Nothing in the adopter is written. `adopt`
//! fills a missing mirror through the same [`fill`], for a URL not declared
//! yet.

use std::path::Path;

use super::{Error, Outcome, Refusal, conflict, declared};
use crate::composition::Ctx;
use crate::git::mirror::{DEFAULT_REV, Fetched, Mirror};
use crate::worktree::Worktree;

/// Fetch the canon `canon.toml` at `root` declares, or the one at `url` when
/// it declares none.
///
/// # Errors
///
/// [`Error`] when the declaration cannot be read or names another canon than
/// `url`; otherwise as [`fill`].
pub(super) fn update(ctx: &Ctx<'_>, root: &Path, url: Option<String>) -> Result<Outcome, Error> {
    let url = match (declared(&Worktree::new(root.to_path_buf()))?, url) {
        (Ok(declared), url) => {
            let canon = declared.adopt.canon;
            conflict(&canon, url)?.map_or(Ok(canon), Err)
        }
        (Err(Refusal::NotDeclared), Some(url)) => Ok(url),
        (Err(refusal), _) => Err(refusal),
    }
    .map_err(|refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    })?;
    fill(ctx, root, url)
}

/// Clone the mirror of the canon at `url`, or bring it up to date, for the
/// repository at `root`, which need not declare it yet.
///
/// # Errors
///
/// [`Error`] when no data directory holds mirrors, no mirror can be made
/// from `url`, or `git` fails.
pub(crate) fn fill(ctx: &Ctx<'_>, root: &Path, url: String) -> Result<Outcome, Error> {
    let state = ctx.state();
    let canons = state.canons().cloned().ok_or_else(|| Error::Refused {
        root: root.to_path_buf(),
        refusal: Refusal::NoDataDir,
    })?;
    let mirror = Mirror::new(&url, canons, state.fetch_vars().to_vec())?;
    let fetched = mirror.fetch(ctx.now())?;
    let commit = mirror
        .repository(state.search_path().cloned())?
        .commit(DEFAULT_REV)
        .ok();
    Ok(Outcome::Fetched {
        url,
        mirror: mirror.path(),
        cloned: fetched == Fetched::Cloned,
        commit,
    })
}
