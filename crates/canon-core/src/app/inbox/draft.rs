//! `canon inbox draft`: attach a change to an open or drafted item.

use super::backend::{self, Expect, Inbox};
use super::rule;
use super::{Error, Outcome};
use crate::app::amend::{self, Input};
use crate::composition::Ctx;
use canon_store::contract::{Draft, ItemId};

/// Check the change's shape with the amend app's own checks, then attach
/// it in one write. The canon is not read: the change is checked again,
/// against the canon, when `amend --item` writes it. A command backend is
/// sent the drafted item with the state it was read in.
pub(super) fn draft(ctx: &Ctx<'_>, id: &ItemId, input: &Input) -> Result<Outcome, Error> {
    let now = ctx.now();
    let now = now.replace_nanosecond(0).unwrap_or(now);
    let value = amend::checked(input)?;
    let draft = Draft::try_from(value).map_err(|err| Error::Invalid(err.to_string()))?;
    let inbox = Inbox::open(ctx.state())?;
    if let Some(call) = inbox.command() {
        let item = rule::found(inbox.get(id)?, id, inbox.path())?;
        let expect = Expect::of(&item);
        let item = rule::drafted(item, draft, now)?;
        let item = backend::draft(call, &item, &expect)?;
        tracing::info!(id = %item.id, "inbox item drafted");
        return Ok(Outcome::Changed {
            item,
            path: inbox.path(),
        });
    }
    let store = ctx.state().store();
    {
        // Refuse a missing, bad or resolved item before the store is
        // created (STD-02 R34).
        let snapshot = store.read_before_write()?;
        let item = rule::found(snapshot.inbox().get(id)?, id, store.path())?;
        rule::drafted(item, draft.clone(), now)?;
    }
    let item = store.write(|tx| {
        let item = rule::found(tx.inbox().get(id)?, id, store.path())
            .and_then(|item| rule::drafted(item, draft, now))
            .map_err(cw_base::Error::from)?;
        tx.inbox().put(&item)?;
        Ok(item)
    })?;
    tracing::info!(id = %item.id, "inbox item drafted");
    Ok(Outcome::Changed {
        item,
        path: store.path(),
    })
}
