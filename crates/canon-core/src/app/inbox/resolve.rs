//! `canon inbox resolve`: record an item's outcome.

use super::rule::{self, Resolution};
use super::{Error, Outcome, backend, transition};
use crate::composition::Ctx;
use canon_store::contract::ItemId;

/// Check the transition before the store is created, then record it in one
/// write, deciding it again against what the write sees. A command backend
/// is sent the resolved item with the state it was read in.
pub(super) fn resolve(
    ctx: &Ctx<'_>,
    id: &ItemId,
    resolution: &Resolution,
) -> Result<Outcome, Error> {
    let now = ctx.now();
    let now = now.replace_nanosecond(0).unwrap_or(now);
    let (item, path) = transition(ctx, id, backend::resolve, |item| {
        rule::resolved(item, resolution.clone(), now)
    })?;
    tracing::info!(id = %item.id, state = %item.state.name(), "inbox item resolved");
    Ok(Outcome::Changed { item, path })
}
