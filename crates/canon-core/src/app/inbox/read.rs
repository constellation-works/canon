//! `canon inbox` list and show: read-only, so they write nothing, not even
//! an audit line (STD-01 R31).

use super::file::canon_of;
use super::rule::{self, Filter};
use super::{Error, Listed, Outcome};
use crate::composition::Ctx;
use canon_store::contract::ItemId;

/// The items `filter` selects, lowest id first, with every bad row.
pub(super) fn list(ctx: &Ctx<'_>, filter: &Filter) -> Result<Listed, Error> {
    // A named canon reads no directory.
    let canon = match &filter.canon {
        Some(canon) => Some(canon.clone()),
        None => canon_of(&filter.dir)?,
    };
    let store = ctx.state().store();
    let snapshot = store.read()?;
    let mut items = Vec::new();
    let mut bad = Vec::new();
    for row in snapshot.inbox().all()? {
        match row {
            Ok(item) if rule::selects(filter, canon.as_deref(), &item) => items.push(item),
            Ok(_) => {}
            Err(record) => bad.push(record),
        }
    }
    Ok(Listed {
        items,
        bad,
        canon,
        path: store.path(),
    })
}

/// The item with this id, whatever its canon.
pub(super) fn show(ctx: &Ctx<'_>, id: ItemId) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let snapshot = store.read()?;
    let item = rule::found(snapshot.inbox().get(id)?, id, store.path())?;
    Ok(Outcome::Shown(item))
}
