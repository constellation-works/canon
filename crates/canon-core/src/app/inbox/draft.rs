//! `canon inbox draft`: attach a change to an open or drafted item.

use super::redact::Redactor;
use super::rule;
use super::{Error, Outcome, backend, transition};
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
    // The quote guard compares what is stored: the stored quote is
    // redacted, so the draft is masked before it is compared with it.
    let redactor = Redactor::from_env(ctx.state().env());
    let draft = redactor.draft(&draft)?;
    let (item, path) = transition(ctx, id, backend::draft, |item| {
        rule::drafted(redactor.item(item)?, draft.clone(), now)
    })?;
    tracing::info!(id = %item.id, "inbox item drafted");
    Ok(Outcome::Changed { item, path })
}
