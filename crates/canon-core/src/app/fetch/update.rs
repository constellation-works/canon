//! `fetch`: read the declared canon URL, then clone its mirror or bring it
//! up to date. Nothing in the adopter is written.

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
    let state = ctx.state();
    let canons = state
        .canons()
        .cloned()
        .ok_or_else(|| refused(Refusal::NoDataDir))?;
    let url = declared.adopt.canon;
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
