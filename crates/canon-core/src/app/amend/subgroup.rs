//! `subgroup` and `status` (docs/format.md §9.3): a subgroup created or
//! moved forward in its status, and a standard moved forward in its own.
//! A status only moves forward: `draft`, `active`, `deprecated`, and for a
//! subgroup `retired`. Neither op changes a rule, so neither takes a
//! version.

use std::path::PathBuf;

use super::change::{Change, Op};
use super::draft::Draft;
use super::edit::{invalid, refused};
use super::relocation::part;
use super::text::subgroup::{self, Subgroup};
use super::text::{check, standard};
use super::{Amended, Error};
use crate::composition::Ctx;
use crate::format::frontmatter;
use crate::format::part::{SUBGROUP_RULES, SUBGROUP_STATUSES};

/// The refusal of a status that does not move forward.
fn backward(what: &str, from: &str, to: &str) -> Error {
    refused(
        "status_backward",
        format!("{what} is {from} and a status only moves forward; {to} is not ahead of it"),
    )
}

/// `subgroup`: create a subgroup of a standard, or move one forward.
pub(super) fn create(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Subgroup)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let book = draft.book(id, change.expect_version)?;
    let key = change.subgroup.as_deref().unwrap_or_default();
    let action = change.action.as_deref().unwrap_or_default();
    let file = book.part_file(Some(key), SUBGROUP_RULES);
    if action == "create" {
        let vocabulary = draft.vocabulary();
        let Some(profile) = vocabulary.profile.get(key) else {
            return Err(refused(
                "unknown_subgroup",
                format!(
                    "{key:?} is not a [profile] key of vocabulary.toml, so it names no subgroup; add the profile first"
                ),
            ));
        };
        if draft
            .parts(&book)
            .iter()
            .any(|part| part.key.as_deref() == Some(key))
        {
            return Err(refused(
                "subgroup_exists",
                format!("{id} already has a subgroup {key}"),
            ));
        }
        let main = draft.lines(&book.main_path());
        let title = main
            .iter()
            .find_map(|line| line.strip_prefix("# "))
            .map_or_else(|| id.to_owned(), |title| title.trim().to_owned());
        let own = std::slice::from_ref(&change.subgroup)
            .iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        let files = subgroup::render(&Subgroup {
            key,
            title: change.title.as_deref().unwrap_or(&profile.title),
            status: change.status.as_deref().unwrap_or("active"),
            tags: change.tags.as_deref().unwrap_or(&own),
            bind_tags: change
                .binds
                .as_ref()
                .map_or(&[], |binds| binds.tags.as_slice()),
            globs: change
                .binds
                .as_ref()
                .map_or(profile.detect.as_slice(), |binds| binds.globs.as_slice()),
            standard: &title,
            table: &check::head(&draft.lines(&book.at("checks.md"))).unwrap_or_default(),
        });
        for (name, content) in files {
            draft.put(&book.at(&name), &content);
        }
    } else {
        let found = part(&draft, &book, Some(key))?;
        let to = match action {
            "activate" => "active",
            "deprecate" => "deprecated",
            _ => "retired",
        };
        let from = found.status.clone().unwrap_or_default();
        let rank = |status: &str| SUBGROUP_STATUSES.iter().position(|known| *known == status);
        if rank(to) <= rank(&from) {
            return Err(backward(&format!("{id}'s subgroup {key}"), &from, to));
        }
        let live: Vec<String> = found
            .rules
            .iter()
            .filter(|bullet| !bullet.retired)
            .map(|bullet| format!("R{}", bullet.number))
            .collect();
        if to == "retired" && !live.is_empty() {
            return Err(refused(
                "subgroup_not_empty",
                format!(
                    "{id}'s subgroup {key} still holds {}; retire each, or place it in another part, first",
                    live.join(", ")
                ),
            ));
        }
        let mut lines = draft.lines(&file);
        standard::set_field(&mut lines, "status", to, "title")
            .map_err(|reason| invalid(id, &reason))?;
        draft.put_lines(&file, &lines);
    }
    draft.note(&book, &change.changelog_text(&[]));
    let facts = draft.facts(&book)?;
    draft.seal(&book, &facts);
    let files = draft.publish(&[&book], &[])?;
    Ok(draft.amended(Op::Subgroup, &book, Vec::new(), files, Vec::new()))
}

/// `status`: move a standard forward, `draft` to `active` or `active` to
/// `deprecated`.
pub(super) fn status(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Status)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let book = draft.book(id, change.expect_version)?;
    let to = change.status.as_deref().unwrap_or_default();
    let file = book.main_path();
    let mut lines = draft.lines(&file);
    let from = frontmatter::fields(&draft.text(&file).unwrap_or_default())
        .get("status")
        .cloned()
        .unwrap_or_default();
    let step = matches!(
        (from.as_str(), to),
        ("draft", "active") | ("active", "deprecated")
    );
    if from.is_empty() {
        return Err(refused(
            "status_invalid",
            format!("{id} has no status yet; op convert brings a format 1 standard into format 2"),
        ));
    }
    if !step {
        return Err(backward(id, &from, to));
    }
    standard::set_field(&mut lines, "status", to, "version")
        .map_err(|reason| invalid(id, &reason))?;
    if let Some(successor) = &change.successor {
        draft.book(successor, None)?;
        standard::set_field(&mut lines, "successor", successor, "status")
            .map_err(|reason| invalid(id, &reason))?;
    }
    draft.put_lines(&file, &lines);
    draft.note(&book, &change.changelog_text(&[]));
    let facts = draft.facts(&book)?;
    draft.seal(&book, &facts);
    let files = draft.publish(&[&book], &[])?;
    Ok(draft.amended(Op::Status, &book, Vec::new(), files, Vec::new()))
}
