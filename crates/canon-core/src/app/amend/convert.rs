//! `convert` (docs/format.md §9.11): bring one format 1 standard of a
//! format 2 canon into format 2. Its frontmatter takes `status` and
//! `concern`; the rules its own *Applies to* gives to one profile move, as
//! written, into that profile's subgroup. It takes one version, keeps every
//! rule's number and marks no rule `changed`: no rule's words change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::change::{Change, Op};
use super::draft::{Book, Draft};
use super::edit::{invalid, refused};
use super::relocation::relocate;
use super::text::subgroup::{self, Subgroup};
use super::text::template::scalar;
use super::text::{self, check, standard};
use super::{Amended, Error};
use crate::composition::Ctx;
use crate::format::vocabulary::Vocabulary;
use crate::format::{frontmatter, listing};

/// What *Applies to* says of the standard's rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    /// The profiles the whole standard applies to: frontmatter `applies`.
    pub(super) applies: Vec<String>,
    /// The rules each profile alone is given: its subgroup.
    pub(super) subgroups: BTreeMap<String, BTreeSet<u32>>,
}

/// One item of *Applies to*: the key it opens with and the rules it names.
struct Item {
    /// The backticked key the item opens with.
    key: String,
    /// The rules it names, by number, by range or by cluster heading.
    rules: BTreeSet<u32>,
}

/// Read *Applies to* of the standard whose rules file is `lines`. An item
/// is a bullet or a paragraph that opens with a backticked key. A profile
/// named with no rule, or with every rule, applies to the whole standard;
/// a rule that one profile alone is given, and `universal` is not, goes to
/// that profile's subgroup.
pub(super) fn plan(lines: &[String], vocabulary: &Vocabulary) -> Plan {
    let rules = standard::rules(lines);
    let all: BTreeSet<u32> = rules.iter().map(|rule| rule.number).collect();
    let clusters = standard::clusters(&rules);
    let Some((start, end)) = text::section(lines, "Applies to") else {
        return Plan::default();
    };
    let mut items: Vec<Item> = Vec::new();
    let mut open = false;
    for line in lines.get(start..end).unwrap_or_default() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            open = false;
            continue;
        }
        let body = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        let starts_item = trimmed.starts_with("- ") || !open;
        let key = starts_item
            .then(|| body.strip_prefix('`'))
            .flatten()
            .and_then(|rest| rest.split_once('`'));
        match key {
            Some((key, rest)) => {
                items.push(Item {
                    key: key.to_owned(),
                    rules: named(rest, &all, &clusters),
                });
                open = true;
            }
            None if open && !trimmed.starts_with("- ") => {
                if let Some(item) = items.last_mut() {
                    item.rules.extend(named(trimmed, &all, &clusters));
                }
            }
            None => open = false,
        }
    }
    let mut plan = Plan::default();
    let mut given: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    for item in &items {
        let Some(key) = vocabulary.profile_key(&item.key) else {
            // `universal`, or a word that is no profile: its rules stay common.
            for number in &item.rules {
                given.entry(*number).or_default().insert(String::new());
            }
            continue;
        };
        if item.rules.is_empty() || item.rules == all {
            if !plan.applies.iter().any(|held| held == key) {
                plan.applies.push(key.to_owned());
            }
            continue;
        }
        for number in &item.rules {
            given.entry(*number).or_default().insert(key.to_owned());
        }
    }
    for (number, keys) in given {
        if let [key] = keys.iter().collect::<Vec<_>>().as_slice()
            && !key.is_empty()
        {
            plan.subgroups
                .entry((*key).clone())
                .or_default()
                .insert(number);
        }
    }
    plan
}

/// The rules `text` names: each `Rn`, each range `Rn–Rm`, and every rule
/// of a cluster whose heading it gives between backticks.
fn named(
    text: &str,
    all: &BTreeSet<u32>,
    clusters: &BTreeMap<Option<String>, BTreeSet<u32>>,
) -> BTreeSet<u32> {
    let mut found = BTreeSet::new();
    for (at, span) in text.split('`').enumerate() {
        if at % 2 == 1
            && let Some(rules) = clusters.get(&Some(span.trim().to_owned()))
        {
            found.extend(rules.iter().copied());
        }
    }
    let mut last: Option<(u32, usize)> = None;
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let boundary = at == 0
            || !bytes
                .get(at - 1)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
        let digits = bytes
            .get(at + 1..)
            .unwrap_or_default()
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if bytes.get(at) != Some(&b'R') || !boundary || digits == 0 {
            at += 1;
            continue;
        }
        let end = at + 1 + digits;
        let Some(number) = text
            .get(at + 1..end)
            .and_then(|raw| raw.parse::<u32>().ok())
        else {
            at = end;
            continue;
        };
        let between = last.and_then(|(_, stop)| text.get(stop..at));
        match (last, between) {
            (Some((first, _)), Some("–" | "-" | "—" | "..")) if first <= number => {
                found.extend(all.range(first..=number).copied());
            }
            _ => {
                if all.contains(&number) {
                    found.insert(number);
                }
            }
        }
        last = Some((number, end));
        at = end;
    }
    found
}

/// The standard's short title: its `#` heading.
fn heading(lines: &[String], book: &Book) -> String {
    lines
        .iter()
        .find_map(|line| line.strip_prefix("# "))
        .map_or_else(|| book.id.clone(), |title| title.trim().to_owned())
}

/// `convert`: write `change` into the canon in `dir`.
pub(super) fn convert(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Convert)?;
    let id = change.standard.as_deref().unwrap_or_default();
    let mut book = draft.book(id, change.expect_version)?;
    let main = book.main_path();
    let mut lines = draft.lines(&main);
    let fields = frontmatter::fields(&text::join(&lines));
    let has = |key: &str| fields.get(key).is_some_and(|value| !value.is_empty());
    if has("status") || draft.text(&book.at(listing::FILE)).is_some() {
        return Err(refused(
            "already_converted",
            format!(
                "{id} is a format 2 standard already (it has a status or an INDEX.md); a conversion happens once"
            ),
        ));
    }
    let vocabulary = draft.vocabulary();
    let plan = plan(&lines, &vocabulary);
    let status = change.status.as_deref().unwrap_or("active");
    let concern = change.concern.as_deref().unwrap_or_default();
    let set = |lines: &mut Vec<String>, key: &str, value: &str, after: &str| {
        standard::set_field(lines, key, value, after).map_err(|reason| invalid(id, &reason))
    };
    set(&mut lines, "status", status, "version")?;
    set(&mut lines, "concern", &standard::quoted(concern), "status")?;
    if !plan.applies.is_empty() {
        let keys: Vec<String> = plan.applies.iter().map(|key| scalar(key)).collect();
        set(
            &mut lines,
            "applies",
            &format!("[{}]", keys.join(", ")),
            "concern",
        )?;
    }
    draft.put_lines(&main, &lines);
    let mut facts = draft.facts(&book)?;
    let title = heading(&lines, &book);
    let table = check::head(&draft.lines(&book.at("checks.md"))).unwrap_or_default();
    let mut moved = Vec::new();
    for (key, numbers) in &plan.subgroups {
        let Some(profile) = vocabulary.profile.get(key) else {
            continue;
        };
        if draft.text(&book.at(&format!("{key}/rules.md"))).is_none() {
            let files = subgroup::render(&Subgroup {
                key,
                title: &profile.title,
                status,
                tags: std::slice::from_ref(key),
                bind_tags: &[],
                globs: &profile.detect,
                standard: &title,
                table: &table,
            });
            for (name, content) in files {
                draft.put(&book.at(&name), &content);
            }
        }
        relocate(&mut draft, &book, numbers, (None, Some(key)), None)?;
        for number in numbers {
            facts.reach.entry(*number).or_default().subgroup = Some(key.clone());
            moved.push(format!("R{number}"));
        }
    }
    draft.bump(&mut book, &change.changelog_text(&[]))?;
    draft.seal(&book, &facts);
    let files = draft.publish(&[&book], &[])?;
    Ok(draft.amended(Op::Convert, &book, moved, files, Vec::new()))
}
