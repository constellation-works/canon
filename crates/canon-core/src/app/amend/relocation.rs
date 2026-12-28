//! `place`, `transfer` and `split` (docs/format.md §9.5): a rule moved
//! between the parts or clusters of its standard, moved to another
//! standard, or split in two. A number that moves away is retired in place
//! and names where it went; the rule that takes over names where it came
//! from.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::change::{COMMON, Change, Op};
use super::draft::{Book, Draft};
use super::edit::{invalid, next_rule_number, refused};
use super::text::{self, check, standard, why};
use super::{Amended, Error};
use crate::composition::Ctx;
use crate::format::index::{Dated, Entry, Facts, Stamp, State};
use crate::format::part::{Part, SUBGROUP_RULES};
use crate::format::rule;

/// A live rule of a standard, found in one of its parts.
pub(super) struct Found {
    /// The part's key; `None` for the common part.
    pub(super) key: Option<String>,
    /// The rule's cluster.
    pub(super) cluster: Option<String>,
    /// The rule's words, without its lead.
    pub(super) words: String,
}

/// What a rule entering a part is written from.
pub(super) struct Entering<'rule> {
    /// Its number.
    pub(super) number: u32,
    /// The part it enters; `None` for the common part.
    pub(super) key: Option<&'rule str>,
    /// Its cluster.
    pub(super) cluster: Option<&'rule str>,
    /// Its words.
    pub(super) words: &'rule str,
    /// Its reason.
    pub(super) why: &'rule str,
    /// Its gate cell.
    pub(super) gate: &'rule str,
}

/// The live rule `name` (`Rn`) of `book`, with the part that holds it.
pub(super) fn find(draft: &Draft, book: &Book, name: &str) -> Result<(u32, Found), Error> {
    let number = rule::parse_rule_number(name).unwrap_or_default();
    for part in draft.parts(book) {
        let lines = text::lines(&part.text);
        let Some(found) = standard::rules(&lines)
            .into_iter()
            .find(|rule| rule.number == number)
        else {
            continue;
        };
        if found.retired {
            return Err(refused(
                "rule_retired",
                format!(
                    "R{number} is retired; a retired rule keeps its number and is not changed again"
                ),
            ));
        }
        let block = lines.get(found.start..found.end).unwrap_or_default();
        return Ok((
            number,
            Found {
                key: part.key,
                cluster: found.cluster,
                words: standard::words(block, 'R'),
            },
        ));
    }
    Err(refused(
        "unknown_rule",
        format!("R{number} is not defined in {}", book.id),
    ))
}

/// The next free rule number of `book`: one past every number its parts,
/// its `rules.toml` and its text at `HEAD` ever held, or a refusal when no
/// rule number is left.
pub(super) fn next_number(draft: &Draft, book: &Book, facts: &Facts) -> Result<u32, Error> {
    let (_, head_dirs) = draft.canon.directories();
    let committed: Vec<Part> = head_dirs
        .get(&book.id)
        .map(|head| {
            crate::format::part::parts(
                // `part` is a fn defined here, so no module import
                &draft.canon.head,
                head,
                &book.main,
            )
        })
        .unwrap_or_default();
    let highest = draft
        .parts(book)
        .iter()
        .chain(&committed)
        .flat_map(|part| part.rules.iter().map(|bullet| bullet.number))
        .chain(facts.rules.keys().copied())
        .max()
        .unwrap_or(0);
    next_rule_number(&book.id, highest)
}

/// The part `key` of `book`, which must exist; `None` is the common part.
pub(super) fn part(draft: &Draft, book: &Book, key: Option<&str>) -> Result<Part, Error> {
    draft
        .parts(book)
        .into_iter()
        .find(|part| part.key.as_deref() == key)
        .ok_or_else(|| {
            refused(
                "unknown_subgroup",
                format!(
                    "{} has no subgroup {}; op subgroup creates one",
                    book.id,
                    key.unwrap_or(COMMON)
                ),
            )
        })
}

/// Move the rules `numbers` of `book` from the part `from` to the part
/// `to`: each bullet as written, under `cluster` or else the cluster it
/// had, with its `why.md` entry and its `checks.md` row.
pub(super) fn relocate(
    draft: &mut Draft,
    book: &Book,
    numbers: &BTreeSet<u32>,
    (from, to): (Option<&str>, Option<&str>),
    cluster: Option<&str>,
) -> Result<(), Error> {
    let shared = |reason: String| refused("shared_entry", format!("{}: {reason}", book.id));
    let source = book.part_file(from, SUBGROUP_RULES);
    let target = book.part_file(to, SUBGROUP_RULES);
    let mut lines = draft.lines(&source);
    let mut taken: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for found in standard::rules(&lines).iter().rev() {
        if numbers.contains(&found.number) {
            let block = standard::cut(&mut lines, found);
            taken.push((found.cluster.clone(), block));
        }
    }
    taken.reverse();
    standard::drop_empty_clusters(&mut lines);
    let mut placed = if source == target {
        lines
    } else {
        draft.put_lines(&source, &lines);
        draft.lines(&target)
    };
    for (had, block) in taken {
        let wanted = cluster.map(str::to_owned).or(had);
        if let Some(name) = &wanted {
            standard::ensure_cluster(&mut placed, name);
        }
        let rules = standard::rules(&placed);
        standard::paste(&mut placed, &rules, block, wanted.as_deref())
            .map_err(|reason| invalid(&book.id, &reason))?;
    }
    draft.put_lines(&target, &placed);
    if from == to {
        return Ok(());
    }
    let mut reasons = draft.lines(&book.part_file(from, "why.md"));
    let entries = why::take(&mut reasons, numbers).map_err(shared)?;
    draft.put_lines(&book.part_file(from, "why.md"), &reasons);
    let mut reasons = draft.lines(&book.part_file(to, "why.md"));
    why::paste(&mut reasons, &entries);
    draft.put_lines(&book.part_file(to, "why.md"), &reasons);
    let mut gates = draft.lines(&book.part_file(from, "checks.md"));
    let rows = check::take(&mut gates, numbers).map_err(shared)?;
    draft.put_lines(&book.part_file(from, "checks.md"), &gates);
    let mut gates = draft.lines(&book.part_file(to, "checks.md"));
    check::paste(&mut gates, &rows).map_err(|reason| invalid(&book.id, &reason))?;
    draft.put_lines(&book.part_file(to, "checks.md"), &gates);
    Ok(())
}

/// Write a new rule into a part of `book`: its bullet, its reason and its
/// gate row. A subgroup's part takes a cluster it does not have yet; the
/// common part's clusters are the ones written by hand.
pub(super) fn enter(draft: &mut Draft, book: &Book, rule: &Entering<'_>) -> Result<(), Error> {
    let file = book.part_file(rule.key, SUBGROUP_RULES);
    let mut lines = draft.lines(&file);
    if let (Some(name), Some(_)) = (rule.cluster, rule.key) {
        standard::ensure_cluster(&mut lines, name);
    }
    let rules = standard::rules(&lines);
    let headings = standard::headings(&lines).unwrap_or_default();
    match rule.cluster {
        Some(name) if !headings.iter().any(|heading| heading == name) => {
            return Err(refused(
                "unknown_cluster",
                format!(
                    "no ### {name} under ## Rules of {} ({}); one of: {}",
                    book.id,
                    rule.key.unwrap_or(COMMON),
                    headings.join("; ")
                ),
            ));
        }
        None if !headings.is_empty() => {
            return Err(refused(
                "cluster_required",
                format!(
                    "the rule needs cluster, one of the ### headings under ## Rules of {} ({}): {}",
                    book.id,
                    rule.key.unwrap_or(COMMON),
                    headings.join("; ")
                ),
            ));
        }
        Some(_) | None => {}
    }
    standard::add(&mut lines, &rules, rule.number, rule.words, rule.cluster)
        .map_err(|reason| invalid(&book.id, &reason))?;
    let mut clusters = standard::clusters(&rules);
    clusters
        .entry(rule.cluster.map(str::to_owned))
        .or_default()
        .insert(rule.number);
    draft.put_lines(&file, &lines);
    let file = book.part_file(rule.key, "why.md");
    let mut lines = draft.lines(&file);
    why::write(
        &mut lines,
        why::Edit::Add,
        rule.number,
        rule.why,
        rule.cluster,
        &clusters,
    );
    draft.put_lines(&file, &lines);
    let file = book.part_file(rule.key, "checks.md");
    let mut lines = draft.lines(&file);
    check::write(
        &mut lines,
        true,
        rule.number,
        rule.gate,
        rule.cluster,
        &clusters,
    )
    .map_err(|reason| invalid(&book.id, &reason))?;
    draft.put_lines(&file, &lines);
    Ok(())
}

/// Retire rule `number` of `book` in place, in the version the book holds:
/// its bullet says `went` and its gate row says `gate`.
pub(super) fn retire_in_place(
    draft: &mut Draft,
    book: &Book,
    (number, key): (u32, Option<&str>),
    went: &str,
    gate: &str,
) -> Result<(), Error> {
    let file = book.part_file(key, SUBGROUP_RULES);
    let mut lines = draft.lines(&file);
    let rules = standard::rules(&lines);
    if let Some(found) = rules.iter().find(|rule| rule.number == number) {
        let body = format!("*Retired in v{}.* {went}", book.to_version);
        standard::replace(&mut lines, found, &body);
    }
    draft.put_lines(&file, &lines);
    let file = book.part_file(key, "checks.md");
    let mut lines = draft.lines(&file);
    let cluster = rules
        .iter()
        .find(|rule| rule.number == number)
        .and_then(|rule| rule.cluster.as_deref());
    check::write(
        &mut lines,
        false,
        number,
        &format!("{gate} in v{}", book.to_version),
        cluster,
        &standard::clusters(&rules),
    )
    .map_err(|reason| invalid(&book.id, &reason))?;
    draft.put_lines(&file, &lines);
    Ok(())
}

/// The entry of rule `number` in `facts`.
fn entry<'facts>(
    facts: &'facts mut Facts,
    book: &Book,
    number: u32,
) -> Result<&'facts mut Entry, Error> {
    facts.rules.get_mut(&number).ok_or_else(|| {
        invalid(
            &book.id,
            &format!("rules.toml has no [R{number}] to record the change in"),
        )
    })
}

/// `place`: move a rule to another part of its standard, or to another
/// cluster of its part.
pub(super) fn place(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Place)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let mut book = draft.book(id, change.expect_version)?;
    let (number, found) = find(&draft, &book, change.rule.as_deref().unwrap_or_default())?;
    let to = match change.subgroup.as_deref() {
        None => found.key.clone(),
        Some(COMMON) => None,
        Some(key) => Some(key.to_owned()),
    };
    part(&draft, &book, to.as_deref())?;
    let cluster = change.cluster.clone().or_else(|| found.cluster.clone());
    let moved = to != found.key;
    if !moved && cluster == found.cluster {
        return Err(refused(
            "no_change",
            format!(
                "R{number} is already in {} under {}; nothing was written",
                to.as_deref().unwrap_or(COMMON),
                cluster.as_deref().unwrap_or("no cluster")
            ),
        ));
    }
    if change.realizes.is_some() && to.is_none() {
        return Err(refused(
            "invalid_input",
            "realizes applies to a subgroup rule; a common rule realizes nothing".to_owned(),
        ));
    }
    relocate(
        &mut draft,
        &book,
        &BTreeSet::from([number]),
        (found.key.as_deref(), to.as_deref()),
        cluster.as_deref(),
    )?;
    let mut facts = draft.facts(&book)?;
    let entry_text = change.changelog_text(&[]);
    if moved {
        draft.bump(&mut book, &entry_text)?;
    } else {
        draft.note(&book, &entry_text);
    }
    let stamp = Dated {
        version: book.to_version,
        date: draft.today.clone(),
    };
    let fact = entry(&mut facts, &book, number)?;
    fact.cluster.clone_from(&cluster);
    if moved {
        let added_now =
            matches!(&fact.added, Stamp::Known(added) if added.version == stamp.version);
        if !added_now {
            fact.changed = Some(stamp);
        }
    }
    let reach = facts.reach.entry(number).or_default();
    reach.subgroup.clone_from(&to);
    if to.is_none() {
        reach.realizes.clear();
    }
    if let Some(realizes) = &change.realizes {
        reach.realizes.clone_from(realizes);
    }
    draft.seal(&book, &facts);
    let files = draft.publish(&[&book], &[])?;
    Ok(draft.amended(
        Op::Place,
        &book,
        vec![format!("R{number}")],
        files,
        Vec::new(),
    ))
}

/// `transfer`: retire a rule in its standard and add it to another.
pub(super) fn transfer(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Transfer)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let mut source = draft.book(id, change.expect_version)?;
    let (number, found) = find(&draft, &source, change.rule.as_deref().unwrap_or_default())?;
    let to = change.to.as_deref().unwrap_or_default();
    let mut target = draft.book(to, None)?;
    let key = change.subgroup.as_deref();
    part(&draft, &target, key)?;
    let mut left = draft.facts(&source)?;
    let mut taken = draft.facts(&target)?;
    let new = next_number(&draft, &target, &taken)?;
    let fact = entry(&mut left, &source, number)?.clone();
    let incomplete = |what: &str, file: &str| {
        refused(
            "rule_incomplete",
            format!(
                "transfer needs {what}: {id}'s {file} has nothing of R{number}'s own to carry over"
            ),
        )
    };
    let reason = match &change.why {
        Some(reason) => reason.clone(),
        None => why::reason(
            &draft.lines(&source.part_file(found.key.as_deref(), "why.md")),
            number,
        )
        .ok_or_else(|| incomplete("why", "why.md"))?,
    };
    let gate = match &change.check {
        Some(gate) => check::cell(gate),
        None => rule::checks_cells(
            &draft
                .text(&source.part_file(found.key.as_deref(), "checks.md"))
                .unwrap_or_default(),
        )
        .get(&number)
        .cloned()
        .ok_or_else(|| incomplete("check", "checks.md"))?,
    };
    let headings = standard::headings(&draft.lines(&target.part_file(key, SUBGROUP_RULES)))
        .unwrap_or_default();
    let cluster = change
        .cluster
        .clone()
        .or_else(|| found.cluster.clone().filter(|name| headings.contains(name)));
    let entry_text = change.changelog_text(&[]);
    draft.bump(&mut source, &entry_text)?;
    draft.bump(&mut target, &entry_text)?;
    let today = draft.today.clone();
    retire_in_place(
        &mut draft,
        &source,
        (number, found.key.as_deref()),
        &format!("Moved to {to} §R{new}."),
        &format!("moved to {to} §R{new}"),
    )?;
    let gone = entry(&mut left, &source, number)?;
    gone.state = State::Retired;
    gone.retired = Some(Dated {
        version: source.to_version,
        date: today.clone(),
    });
    super::edit::clear_retired_provenance(&mut left, number);
    left.reach.entry(number).or_default().moved_to = vec![format!("{to} §R{new}")];
    let words = change.text.clone().unwrap_or(found.words);
    enter(
        &mut draft,
        &target,
        &Entering {
            number: new,
            key,
            cluster: cluster.as_deref(),
            words: &words,
            why: &text::cite(&reason, &fact.refs),
            gate: &gate,
        },
    )?;
    if let Some(script) = &fact.script {
        let from = source.at(script);
        let into = target.at(script);
        match (draft.tree.files.get(&from).cloned(), draft.text(&into)) {
            (Some(file), None) => {
                draft.tree.files.insert(into, file);
            }
            (Some(file), Some(held)) if held.as_bytes() == file.bytes => {}
            (Some(_), Some(_)) => {
                return Err(refused(
                    "script_conflict",
                    format!(
                        "{to} already holds a different {script}; rename one script (op change) before the transfer"
                    ),
                ));
            }
            (None, _) => {}
        }
    }
    taken.rules.insert(
        new,
        Entry {
            state: State::Live,
            cluster,
            added: Stamp::Known(Dated {
                version: target.to_version,
                date: today,
            }),
            changed: None,
            retired: None,
            merged_into: None,
            origin: fact.origin,
            refs: fact.refs.clone(),
            check: fact.check,
            partial: fact.partial,
            script: fact.script.clone(),
            kept: None,
        },
    );
    let reach = taken.reach.entry(new).or_default();
    reach.subgroup = key.map(str::to_owned);
    reach.realizes = change.realizes.clone().unwrap_or_default();
    reach.moved_from = vec![format!("{id} §R{number}")];
    draft.seal(&source, &left);
    draft.seal(&target, &taken);
    let files = draft.publish(&[&source, &target], &[])?;
    let others = vec![target.other(&draft.canon)];
    let mut amended = draft.amended(
        Op::Transfer,
        &source,
        vec![format!("R{number}")],
        files,
        others,
    );
    amended.follow_up.insert(
        0,
        format!(
            "{id} §R{number} is now {to} §R{new}; a citation of the old number still resolves \
             to it."
        ),
    );
    Ok(amended)
}

/// `split`: keep part of a rule under its number and give the rest a new
/// number in the same part.
pub(super) fn split(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Split)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let mut book = draft.book(id, change.expect_version)?;
    let (number, found) = find(&draft, &book, change.rule.as_deref().unwrap_or_default())?;
    let mut facts = draft.facts(&book)?;
    let new = next_number(&draft, &book, &facts)?;
    let Some(off) = change.rules.as_deref().and_then(<[_]>::first) else {
        return Err(refused(
            "invalid_input",
            "split needs rules to hold the rule split off".to_owned(),
        ));
    };
    draft.bump(&mut book, &change.changelog_text(&[]))?;
    let stamp = Dated {
        version: book.to_version,
        date: draft.today.clone(),
    };
    let key = found.key.as_deref();
    let file = book.part_file(key, SUBGROUP_RULES);
    let mut lines = draft.lines(&file);
    if let Some(rule) = standard::rules(&lines)
        .iter()
        .find(|rule| rule.number == number)
    {
        standard::replace(&mut lines, rule, change.text.as_deref().unwrap_or_default());
    }
    draft.put_lines(&file, &lines);
    let original = entry(&mut facts, &book, number)?;
    let added_now =
        matches!(&original.added, Stamp::Known(added) if added.version == stamp.version);
    if !added_now {
        original.changed = Some(stamp.clone());
    }
    let original = original.clone();
    let cluster = off.cluster.clone().or(found.cluster);
    let refs = off.refs.clone().unwrap_or_default();
    enter(
        &mut draft,
        &book,
        &Entering {
            number: new,
            key,
            cluster: cluster.as_deref(),
            words: &off.text,
            why: &text::cite(off.why.as_deref().unwrap_or_default(), &refs),
            gate: &check::cell(off.check.as_deref().unwrap_or_default()),
        },
    )?;
    facts.rules.insert(
        new,
        Entry {
            state: State::Live,
            cluster,
            added: Stamp::Known(stamp),
            changed: None,
            retired: None,
            merged_into: None,
            origin: off.origin.unwrap_or(original.origin),
            refs,
            check: off.kind.unwrap_or(original.check),
            partial: off.partial.unwrap_or(false),
            script: off.script.clone(),
            kept: None,
        },
    );
    let reach = facts.reach.entry(new).or_default();
    reach.subgroup = key.map(str::to_owned);
    reach.split_from = vec![format!("R{number}")];
    draft.seal(&book, &facts);
    let files = draft.publish(&[&book], &[])?;
    Ok(draft.amended(
        Op::Split,
        &book,
        vec![format!("R{number}"), format!("R{new}")],
        files,
        Vec::new(),
    ))
}
