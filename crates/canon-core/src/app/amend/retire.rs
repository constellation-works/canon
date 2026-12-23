//! `retire-standard` (docs/format.md §9.6): a standard leaves the canon.
//! Its last text is copied under `retired/`, its directory is removed, and
//! `[canon] retired` gains its entry: every rule and principle number it
//! ever defined with where each went. A live rule named as a successor
//! records the retired rule in `moved_from`, and its standard takes a
//! version.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::change::{Change, Op};
use super::draft::{Book, Draft};
use super::edit::{invalid, refused};
use super::{Amended, Error};
use crate::composition::Ctx;
use crate::format::config::Retired;
use crate::format::index::State;
use crate::format::part::Part;
use crate::format::{FileKind, adopt, part, retire, rule};

/// The directory, beneath the standards directory, that keeps the last
/// text of each retired standard.
pub(super) const RETIRED: &str = "retired";

/// Every rule and principle number `book` ever defined, as `Rn` and `Pn`:
/// in its parts, in its `rules.toml`, and in its text at `HEAD`.
fn defined(draft: &Draft, book: &Book) -> Result<BTreeSet<String>, Error> {
    let facts = draft.facts(book)?;
    let (_, head_dirs) = draft.canon.directories();
    let committed: Vec<Part> = head_dirs
        .get(&book.id)
        .map(|head| part::parts(&draft.canon.head, head, &book.main))
        .unwrap_or_default();
    let now = draft.parts(book);
    let mut numbers = BTreeSet::new();
    for part in now.iter().chain(&committed) {
        numbers.extend(
            part.rules
                .iter()
                .map(|bullet| format!("R{}", bullet.number)),
        );
        numbers.extend(
            part.principles
                .iter()
                .map(|bullet| format!("P{}", bullet.number)),
        );
    }
    numbers.extend(facts.rules.keys().map(|number| format!("R{number}")));
    numbers.extend(facts.principles.keys().map(|number| format!("P{number}")));
    Ok(numbers)
}

/// `Rn` and `Pn` keys in the order of their numbers, rules first.
fn ordered(keys: &BTreeSet<String>) -> Vec<String> {
    let mut sorted: Vec<&String> = keys.iter().collect();
    sorted.sort_by_key(|key| {
        (
            key.starts_with('P'),
            key.get(1..).and_then(|digits| digits.parse::<u32>().ok()),
        )
    });
    sorted.into_iter().cloned().collect()
}

/// `retire-standard`: write `change` into the canon in `dir`.
pub(super) fn retire(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::RetireStandard)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let book = draft.book(id, change.expect_version)?;
    let successors = change.successors.clone().unwrap_or_default();
    let numbers = defined(&draft, &book)?;
    let given: BTreeSet<String> = successors.keys().cloned().collect();
    let missing: BTreeSet<String> = numbers.difference(&given).cloned().collect();
    if !missing.is_empty() {
        return Err(refused(
            "rules_map_incomplete",
            format!(
                "successors misses {}; it names every rule and principle number {id} ever defined, with an empty list for one that went nowhere",
                ordered(&missing).join(", ")
            ),
        ));
    }
    let unknown: BTreeSet<String> = given.difference(&numbers).cloned().collect();
    if !unknown.is_empty() {
        return Err(refused(
            "rules_map_incomplete",
            format!(
                "successors names {}, which {id} never defined",
                ordered(&unknown).join(", ")
            ),
        ));
    }
    if let Some(into) = &change.into {
        if into == id {
            return Err(refused("invalid_input", format!("into names {id} itself")));
        }
        draft.book(into, None)?;
    }
    // The last text goes under retired/, and the directory goes.
    let prefix = format!("{}/", book.directory);
    let held: Vec<String> = draft
        .tree
        .files
        .keys()
        .filter(|path| path.starts_with(&prefix))
        .cloned()
        .collect();
    for path in held {
        let kept = format!("{RETIRED}/{path}");
        let Some(file) = draft.tree.files.remove(&path) else {
            continue;
        };
        if file.kind == FileKind::Other || draft.tree.files.contains_key(&kept) {
            return Err(refused(
                "retired_exists",
                format!(
                    "{}/{kept} is already there, or {path} is not a regular file; nothing was written",
                    draft.canon.path
                ),
            ));
        }
        draft.tree.files.insert(kept, file);
    }
    // Each live rule that takes one over says so.
    let mut receiving: BTreeMap<String, Vec<(u32, String)>> = BTreeMap::new();
    for (key, targets) in &successors {
        if rule::parse_rule_number(key).is_none() {
            continue;
        }
        for target in targets {
            if let Some((standard, number)) = adopt::parse_citation(target)
                .filter(|cited| cited.version.is_none())
                .map(|cited| (cited.id, cited.rule))
            {
                receiving
                    .entry(standard)
                    .or_default()
                    .push((number, format!("{id} §{key}")));
            }
        }
    }
    let entry_text = change.changelog_text(&[]);
    let mut books = Vec::new();
    for (standard, taken) in &receiving {
        if standard == id {
            return Err(refused(
                "invalid_input",
                format!("successors sends a rule of {id} to {id} itself"),
            ));
        }
        let mut other = draft.book(standard, None)?;
        let mut facts = draft.facts(&other)?;
        let mut changed = false;
        for (number, from) in taken {
            let live = facts
                .rules
                .get(number)
                .is_some_and(|entry| entry.state == State::Live);
            let reach = facts.reach.entry(*number).or_default();
            if live && !reach.moved_from.contains(from) {
                reach.moved_from.push(from.clone());
                changed = true;
            }
        }
        if changed {
            draft.bump(&mut other, &entry_text)?;
            draft.seal(&other, &facts);
            books.push(other);
        }
    }
    let mut declaration = draft.declaration()?;
    declaration.retired.push(Retired {
        id: id.to_owned(),
        into: change.into.clone(),
        rules: Some(successors),
        relocated: change.relocated.clone().unwrap_or_default(),
        until: None,
    });
    draft.config = retire::set_retired(&draft.config, &declaration.retired)
        .map_err(|reason| invalid("canon.toml", &reason))?;
    let touched: Vec<&Book> = books.iter().collect();
    let files = draft.publish(&touched, &["canon", id])?;
    let kept = draft.canon.at(&format!("{RETIRED}/{}", book.directory));
    let mut follow_up = vec![
        format!(
            "Show the diff to the owner, then commit it: {id} is retired at v{}, its last text is {kept}/ and canon.toml says where each rule went; amend commits nothing.",
            book.head_version
        ),
        format!(
            "An adopter that lists {id} is told where its rules went by canon sync; it removes {id} from [adopt] standards."
        ),
    ];
    for other in &books {
        follow_up.push(format!(
            "{} took rules of {id} and is at v{}; commit it with the retirement.",
            other.id, other.to_version
        ));
    }
    Ok(Amended {
        dir: draft.dir.clone(),
        standard: id.to_owned(),
        op: Op::RetireStandard,
        rules: Vec::new(),
        directory: kept,
        from_version: book.head_version,
        to_version: book.to_version,
        pending: book.pending,
        files,
        warnings: Vec::new(),
        follow_up,
        others: books
            .iter()
            .map(|other| other.other(&draft.canon))
            .collect(),
    })
}
