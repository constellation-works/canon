//! `canon amend --item`: write a drafted item's change through the amend
//! app. The item does not change: `resolve --applied` records the change
//! once it has landed.

use canon_store::contract::ItemId;
use std::path::PathBuf;

use super::backend::{Access, Inbox};
use super::file::canon_of;
use super::redact::Redactor;
use super::rule;
use super::{Error, Outcome};
use crate::app::amend::{self, Input};
use crate::composition::Ctx;

/// Read the item's draft, refusing a missing, bad, resolved or undrafted
/// item, or one for a canon other than the one `dir` holds, then hand it to
/// the amend app as its input.
pub(super) fn write(ctx: &Ctx<'_>, id: ItemId, dir: PathBuf) -> Result<Outcome, Error> {
    let inbox = Inbox::open(ctx.state(), Access::Write)?;
    let redactor = Redactor::from_env(ctx.state().env());
    let (input, expected) = {
        let item = rule::found(inbox.get(&id)?, &id, inbox.path())?;
        // The quote guard runs on the draft as stored and again on what
        // amend is given: a redacted quote and an unredacted draft meet
        // only after the draft is masked.
        rule::draft_of(&item)?;
        let redacted = redactor.item(item.clone())?;
        let draft = rule::draft_of(&redacted)?;
        // A draft is for its canon: another canon with the same standard
        // at the same version would take it silently.
        if let Some(held) = canon_of(&dir)?
            && held != item.canon.as_str()
        {
            return Err(Error::OtherCanon {
                id,
                item: item.canon.to_string(),
                dir: held,
                path: dir,
            });
        }
        let json = serde_json::to_vec(draft.as_map())
            .map_err(|err| Error::Invalid(format!("inbox item {id}'s draft: {err}")))?;
        (Input::Json(json), item.canon.to_string())
    };
    #[cfg(test)]
    run_test_hook();
    let amended = match amend::apply(ctx, dir.clone(), &input, Some(&expected)) {
        Err(amend::Error::CanonMismatch { actual, .. }) => {
            return Err(Error::OtherCanon {
                id,
                item: expected,
                dir: actual,
                path: dir,
            });
        }
        other => other?,
    };
    Ok(Outcome::Written { id, amended })
}

#[cfg(test)]
thread_local! {
    static TEST_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(super) fn set_test_hook(hook: impl FnOnce() + 'static) {
    TEST_HOOK.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

#[cfg(test)]
fn run_test_hook() {
    if let Some(hook) = TEST_HOOK.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
}
