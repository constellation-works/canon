//! `note show`: one note by id.

use super::{Error, Outcome};
use crate::composition::Ctx;
use canon_store::contract::NoteId;

/// The note with this id, plus any bad records isolated from other entries
/// in the store. If `id` belongs to a bad record, fails with that
/// record's typed error.
pub(super) fn show(ctx: &Ctx<'_>, id: NoteId) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let snapshot = store.read()?;
    let notes = snapshot.notes();
    if let Some(bad) = notes.bad_record(id)? {
        return Err(bad.refusal().into());
    }
    let note = notes.get(id)?.ok_or_else(|| Error::NotFound {
        id,
        path: store.path(),
    })?;
    Ok(Outcome::Shown {
        note,
        bad_records: notes.bad_records()?,
    })
}
