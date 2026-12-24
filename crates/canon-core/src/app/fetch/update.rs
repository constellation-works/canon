//! `fetch`: read the declared canon URL, then clone its mirror or bring it
//! up to date. Nothing in the adopter is written. `adopt` fills a missing
//! mirror through the same [`fill`], for a URL not declared yet.

use std::path::Path;

use super::{Error, Outcome, Refusal, declared};
use crate::composition::Ctx;
use crate::git::mirror::{DEFAULT_REV, Fetched, Mirror};
use crate::worktree::Worktree;

/// Fetch the canon `canon.toml` at `root` declares.
pub(super) fn update(ctx: &Ctx<'_>, root: &Path) -> Result<Outcome, Error> {
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let declared = declared(&Worktree::new(root.to_path_buf()))?.map_err(refused)?;
    fill(ctx, root, declared.adopt.canon)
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
