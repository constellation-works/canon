//! `canon inbox` list and show: read-only, so they write nothing, not even
//! an audit line (STD-01 R31).

use canon_store::contract::ItemId;

use super::backend::{Access, Inbox};
use super::file::canon_of;
use super::rule::{self, Filter};
use super::{Error, Listed, Outcome};
use crate::composition::Ctx;

/// The items `filter` selects, lowest id first, with every bad row.
pub(super) fn list(ctx: &Ctx<'_>, filter: &Filter) -> Result<Listed, Error> {
    // A named canon reads no directory.
    let canon = match &filter.canon {
        Some(canon) => Some(canon.clone()),
        None => canon_of(&filter.dir)?,
    };
    let inbox = Inbox::open(ctx.state(), Access::Read)?;
    let mut items = Vec::new();
    let mut bad = Vec::new();
    for row in inbox.all()? {
        match row {
            Ok(item) if rule::selects(filter, canon.as_deref(), &item) => items.push(item),
            Ok(_) => {}
            Err(record) => bad.push(record),
        }
    }
    // A command backend answers in any order; the store's rows already come
    // in id order, so this sorts only what a command gave out of order.
    items.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(Listed {
        items,
        bad,
        canon,
        path: inbox.path(),
        shadowed: inbox.shadowed(ctx.state()),
    })
}

/// The item with this id, whatever its canon.
pub(super) fn show(ctx: &Ctx<'_>, id: &ItemId) -> Result<Outcome, Error> {
    let inbox = Inbox::open(ctx.state(), Access::Read)?;
    let item = rule::found(inbox.get(id)?, id, inbox.path())?;
    Ok(Outcome::Shown(item))
}
