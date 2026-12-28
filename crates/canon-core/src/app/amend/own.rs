//! `add`, `change` and `retire` naming a standard's own principle
//! (docs/format.md §9.4): the `- **Pn.**` bullet under `## Principles` of a
//! part and its `[Pn]` table in `rules.toml`. Each takes a version; a
//! number is never reused.

use std::path::PathBuf;

use super::change::{Change, Op};
use super::draft::{Book, Draft};
use super::edit::{invalid, refused};
use super::relocation::part;
use super::text::standard;
use super::{Amended, Error};
use crate::composition::Ctx;
use crate::format::index::{Dated, PrincipleEntry, Stamp, State};
use crate::format::part::SUBGROUP_RULES;
use crate::format::rule;

/// The part of `book` that holds the live principle `number`.
fn holder(draft: &Draft, book: &Book, number: u32) -> Result<Option<String>, Error> {
    for part in draft.parts(book) {
        match part
            .principles
            .iter()
            .find(|bullet| bullet.number == number)
        {
            Some(bullet) if bullet.retired => {
                return Err(refused(
                    "principle_retired",
                    format!(
                        "P{number} is retired; a retired principle keeps its number and is not changed again"
                    ),
                ));
            }
            Some(_) => return Ok(part.key),
            None => {}
        }
    }
    Err(refused(
        "unknown_principle",
        format!("P{number} is not a principle of {}", book.id),
    ))
}

/// Write `change`, an `op` on a standard's own principle, into the canon
/// in `dir`.
pub(super) fn principle(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    op: Op,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, op)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let mut book = draft.book(id, change.expect_version)?;
    let mut facts = draft.facts(&book)?;
    let named = change.principle.as_deref().unwrap_or_default();
    let wanted = rule::parse_principle_number(named);
    let (_, head_dirs) = draft.canon.directories();
    let committed = head_dirs
        .get(id)
        .map(|head| {
            crate::format::part::parts(
                // `part` is an imported fn here, so no module import
                &draft.canon.head,
                head,
                &book.main,
            )
        })
        .unwrap_or_default();
    let highest = draft
        .parts(&book)
        .iter()
        .chain(&committed)
        .flat_map(|part| part.principles.iter().map(|bullet| bullet.number))
        .chain(facts.principles.keys().copied())
        .max()
        .unwrap_or(0);
    // Only `add` takes a new number; a live principle keeps its own.
    let (number, key) = if op == Op::Add {
        let next = highest.checked_add(1).ok_or_else(|| {
            refused(
                "principle_number_exhausted",
                format!("{id} has no principle number left: P{highest} is used or retired"),
            )
        })?;
        if let Some(number) = wanted.filter(|number| *number != next) {
            return Err(refused(
                "principle_number_used",
                format!(
                    "P{number} is not the next free principle number of {id}; a number is never reused (next free: P{next})"
                ),
            ));
        }
        part(&draft, &book, change.subgroup.as_deref())?;
        (next, change.subgroup.clone())
    } else {
        let number = wanted.unwrap_or_default();
        (number, holder(&draft, &book, number)?)
    };
    draft.bump(&mut book, &change.changelog_text(&[]))?;
    let stamp = Dated {
        version: book.to_version,
        date: draft.today.clone(),
    };
    let file = book.part_file(key.as_deref(), SUBGROUP_RULES);
    let mut lines = draft.lines(&file);
    let words = change.text.as_deref().unwrap_or_default();
    let found = standard::principles(&lines)
        .into_iter()
        .find(|principle| principle.number == number);
    let missing = || {
        invalid(
            id,
            &format!("rules.toml has no [P{number}] to record the change in"),
        )
    };
    match (op, found) {
        (Op::Add, _) => {
            standard::add_principle(&mut lines, number, words)
                .map_err(|reason| invalid(id, &reason))?;
            facts.principles.insert(
                number,
                PrincipleEntry {
                    state: State::Live,
                    added: Stamp::Known(stamp),
                    changed: None,
                    retired: None,
                    subgroup: key.clone(),
                    refines: change.refines.clone().unwrap_or_default(),
                },
            );
        }
        (Op::Retire, Some(bullet)) => {
            let body = format!("*Retired in v{}.* {words}", book.to_version);
            standard::replace(&mut lines, &bullet, body.trim_end());
            let entry = facts.principles.get_mut(&number).ok_or_else(missing)?;
            entry.state = State::Retired;
            entry.retired = Some(stamp);
        }
        (_, Some(bullet)) => {
            standard::replace(&mut lines, &bullet, words);
            let entry = facts.principles.get_mut(&number).ok_or_else(missing)?;
            let added_now =
                matches!(&entry.added, Stamp::Known(added) if added.version == stamp.version);
            if !added_now {
                entry.changed = Some(stamp);
            }
            if let Some(refines) = &change.refines {
                entry.refines.clone_from(refines);
            }
        }
        (_, None) => {}
    }
    draft.put_lines(&file, &lines);
    draft.seal(&book, &facts);
    // A standard that holds the largest principle number cannot be free of
    // gaps, so a principle-number gap it already has does not stop a change
    // or a retire. The series is the lint's record of which numbers are
    // missing; the rendered sentence is not read.
    let limit = op != Op::Add && highest == u32::MAX;
    let files = draft.publish_over(&[&book], &[], |problem| {
        limit && problem.principle_number_gap()
    })?;
    Ok(draft.amended(op, &book, vec![format!("P{number}")], files, Vec::new()))
}
