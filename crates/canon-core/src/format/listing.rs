//! `INDEX.md` (docs/format.md §9.5): the generated listing of a
//! standard's live rules and principles, by part and cluster, ending with
//! every retired number and where it went. The tool writes it; `lint`
//! regenerates it and reports a copy that differs (`index_stale`).

use super::index::Facts;
use super::part::Part;
use super::rule::{self, Bullet};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The file in a standard's directory.
pub const FILE: &str = "INDEX.md";

/// The number of this generator, recorded on the first line. A copy written
/// by another generator is not compared.
pub const GENERATOR: u32 = 1;

/// What the first line opens with, before the generator's number.
const HEAD: &str = "<!-- canon index generator ";

/// One subgroup rule listed under the common rule it realizes.
struct Nested<'parts> {
    /// The subgroup's key.
    key: &'parts str,
    /// The rule's bullet.
    bullet: &'parts Bullet,
}

/// The generator that wrote `text`, from its first line; `None` when the
/// line is not one this tool writes.
#[must_use]
pub fn generator(text: &str) -> Option<u32> {
    let first = text.lines().next()?;
    let rest = first.strip_prefix(HEAD)?;
    let (digits, _) = rest.split_once(':')?;
    super::frontmatter::positive(digits)
}

/// The text of `INDEX.md` for the standard `id` with `parts` (the common
/// part first) and the facts of its `rules.toml`. A draft part appears
/// nowhere. A subgroup rule that realizes a live common rule is listed once,
/// under the first such rule; a part left with nothing to list has no
/// section.
#[must_use]
pub fn render(id: &str, parts: &[Part], facts: &Facts) -> String {
    let rules_file = parts.first().map_or("", |part| part.file.as_str());
    let mut out = format!(
        "{HEAD}{GENERATOR}: written by canon from {rules_file}, its subgroups and rules.toml; do not edit -->\n\n# {id} index\n"
    );
    let live_parts: Vec<&Part> = parts.iter().filter(|part| !part.is_draft()).collect();
    let common_live: Vec<u32> = live_parts
        .iter()
        .filter(|part| part.key.is_none())
        .flat_map(|part| part.rules.iter())
        .filter(|bullet| !bullet.retired)
        .map(|bullet| bullet.number)
        .collect();
    let mut nested: BTreeMap<u32, Vec<Nested<'_>>> = BTreeMap::new();
    let mut placed: Vec<u32> = Vec::new();
    for part in live_parts.iter().filter(|part| part.key.is_some()) {
        for bullet in part.rules.iter().filter(|bullet| !bullet.retired) {
            let parent = facts.reach.get(&bullet.number).and_then(|reach| {
                reach
                    .realizes
                    .iter()
                    .filter_map(|target| rule::parse_rule_number(target))
                    .filter(|target| common_live.contains(target))
                    .min()
            });
            if let Some(parent) = parent {
                nested.entry(parent).or_default().push(Nested {
                    key: part.name(),
                    bullet,
                });
                placed.push(bullet.number);
            }
        }
    }
    for part in &live_parts {
        let mut blocks: Vec<String> = Vec::new();
        let principles: String = part
            .principles
            .iter()
            .filter(|bullet| !bullet.retired)
            .map(|bullet| {
                format!(
                    "- P{} · {}\n",
                    bullet.number,
                    principle_summary(&bullet.text)
                )
            })
            .collect();
        if !principles.is_empty() {
            blocks.push(principles);
        }
        let live: Vec<&Bullet> = part
            .rules
            .iter()
            .filter(|bullet| !bullet.retired && !placed.contains(&bullet.number))
            .collect();
        let mut clusters: Vec<Option<&str>> = Vec::new();
        for bullet in &live {
            let cluster = bullet.cluster.as_deref();
            if !clusters.contains(&cluster) {
                clusters.push(cluster);
            }
        }
        clusters.sort_by_key(Option::is_some);
        for cluster in clusters {
            let mut block = cluster.map_or_else(String::new, |name| format!("### {name}\n\n"));
            for bullet in live
                .iter()
                .filter(|bullet| bullet.cluster.as_deref() == cluster)
            {
                let _ = writeln!(
                    block,
                    "- R{} · {} · {}",
                    bullet.number,
                    check(facts, bullet.number),
                    rule::summary(&bullet.text)
                );
                for child in nested.get(&bullet.number).into_iter().flatten() {
                    let _ = writeln!(
                        block,
                        "  - R{} · {} · {} · {}",
                        child.bullet.number,
                        child.key,
                        check(facts, child.bullet.number),
                        rule::summary(&child.bullet.text)
                    );
                }
            }
            blocks.push(block);
        }
        if !blocks.is_empty() {
            let _ = write!(out, "\n## {}\n\n{}", part.name(), blocks.join("\n"));
        }
    }
    let retired = retired_lines(&live_parts, facts);
    if !retired.is_empty() {
        out.push_str("\n## Retired\n\n");
        for line in retired {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// The check kind `rules.toml` gives rule `number`, or `unknown`.
fn check(facts: &Facts, number: u32) -> &'static str {
    facts
        .rules
        .get(&number)
        .map_or("unknown", |entry| entry.check.name())
}

/// A principle bullet's summary: its title and first sentence, the marker's
/// full stop and the bold marks dropped.
fn principle_summary(text: &str) -> String {
    let cleaned = text.trim_start().trim_start_matches('.').replace("**", "");
    rule::summary(&cleaned)
}

/// One line per retired principle, then per retired rule, of the parts
/// listed, each with where it went.
fn retired_lines(parts: &[&Part], facts: &Facts) -> Vec<String> {
    let mut principles: Vec<u32> = Vec::new();
    let mut rules: Vec<u32> = Vec::new();
    for part in parts {
        principles.extend(
            part.principles
                .iter()
                .filter(|bullet| bullet.retired)
                .map(|bullet| bullet.number),
        );
        rules.extend(
            part.rules
                .iter()
                .filter(|bullet| bullet.retired)
                .map(|bullet| bullet.number),
        );
    }
    principles.sort_unstable();
    rules.sort_unstable();
    let mut lines: Vec<String> = principles
        .into_iter()
        .map(|number| format!("- P{number} · retired"))
        .collect();
    for number in rules {
        let mut went: Vec<String> = Vec::new();
        if let Some(target) = facts
            .rules
            .get(&number)
            .and_then(|entry| entry.merged_into.as_ref())
        {
            went.push(format!("merged into {target}"));
        }
        if let Some(reach) = facts.reach.get(&number) {
            for target in &reach.moved_to {
                if target.starts_with("CP-") {
                    went.push(format!("gave way to {target}"));
                } else {
                    went.push(format!("moved to {target}"));
                }
            }
            if let Some(relocated) = &reach.relocated {
                went.push(format!("relocated: {relocated}"));
            }
        }
        if went.is_empty() {
            went.push("retired".to_owned());
        }
        lines.push(format!("- R{number} · {}", went.join("; ")));
    }
    lines
}
