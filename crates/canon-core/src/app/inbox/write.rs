//! `canon amend --item`: write a drafted item's change through the amend
//! app. The item does not change: `resolve --applied` records the change
//! once it has landed.

use super::rule;
use super::{Error, Outcome};
use crate::app::amend::{self, Input};
use crate::composition::Ctx;
use canon_store::contract::ItemId;
use std::path::PathBuf;

/// Read the item's draft, refusing a missing, bad, resolved or undrafted
/// item, then hand it to the amend app as its input.
pub(super) fn write(ctx: &Ctx<'_>, id: ItemId, dir: PathBuf) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let input = {
        let snapshot = store.read()?;
        let item = rule::found(snapshot.inbox().get(id)?, id, store.path())?;
        let draft = rule::draft_of(&item)?;
        let json = serde_json::to_vec(draft.as_map())
            .map_err(|err| Error::Invalid(format!("inbox item {id}'s draft: {err}")))?;
        Input::Json(json)
    };
    let amended = amend::apply(ctx, dir, &input)?;
    Ok(Outcome::Written { id, amended })
}
