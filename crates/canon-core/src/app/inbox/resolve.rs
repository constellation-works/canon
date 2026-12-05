//! `canon inbox resolve`: record an item's outcome.

use super::backend::{self, Expect, Inbox};
use super::rule::{self, Resolution};
use super::{Error, Outcome};
use crate::composition::Ctx;
use canon_store::contract::ItemId;

/// Check the transition before the store is created, then record it in one
/// write, deciding it again against what the write sees. A command backend
/// is sent the resolved item with the state it was read in.
pub(super) fn resolve(
    ctx: &Ctx<'_>,
    id: &ItemId,
    resolution: Resolution,
) -> Result<Outcome, Error> {
    let now = ctx.now();
    let now = now.replace_nanosecond(0).unwrap_or(now);
    let inbox = Inbox::open(ctx.state())?;
    if let Some(call) = inbox.command() {
        let item = rule::found(inbox.get(id)?, id, inbox.path())?;
        let expect = Expect::of(&item);
        let item = rule::resolved(item, resolution, now)?;
        let item = backend::resolve(call, &item, &expect)?;
        tracing::info!(id = %item.id, state = %item.state.name(), "inbox item resolved");
        return Ok(Outcome::Changed {
            item,
            path: inbox.path(),
        });
    }
    let store = ctx.state().store();
    {
        let snapshot = store.read_before_write()?;
        let item = rule::found(snapshot.inbox().get(id)?, id, store.path())?;
        rule::resolved(item, resolution.clone(), now)?;
    }
    let item = store.write(|tx| {
        let item = rule::found(tx.inbox().get(id)?, id, store.path())
            .and_then(|item| rule::resolved(item, resolution, now))
            .map_err(cw_base::Error::from)?;
        tx.inbox().put(&item)?;
        Ok(item)
    })?;
    tracing::info!(id = %item.id, state = %item.state.name(), "inbox item resolved");
    Ok(Outcome::Changed {
        item,
        path: store.path(),
    })
}
