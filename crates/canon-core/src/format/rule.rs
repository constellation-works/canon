//! The parts of a standard's prose files the tool reads (docs/format.md
//! §3.2 to §3.4): the rule bullets and their clusters, the rule numbers
//! `why.md` and `checks.md` name, and the versions `CHANGELOG.md` has.

use std::collections::{BTreeMap, BTreeSet};

/// One rule bullet of a standard's `## Rules` section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bullet {
    /// The rule number, `n` of `Rn`.
    pub number: u32,
    /// The `###` heading above the bullet, if any.
    pub cluster: Option<String>,
    /// Whether the bullet reads `*Retired in vN.*`.
    pub retired: bool,
    /// The bullet's text after its `**Rn.**` marker.
    pub text: String,
}

/// The rule bullets of `text`'s `## Rules` section, in order.
#[must_use]
pub fn bullets(text: &str) -> Vec<Bullet> {
    let mut found = Vec::new();
    let mut inside = false;
    let mut cluster: Option<String> = None;
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            inside = heading.trim() == "Rules";
            cluster = None;
        } else if !inside {
        } else if let Some(heading) = line.strip_prefix("### ") {
            cluster = Some(heading.trim().to_owned());
        } else if let Some((number, rest)) = rule_marker(line) {
            let text = rest.trim().to_owned();
            found.push(Bullet {
                number,
                cluster: cluster.clone(),
                retired: text.starts_with("*Retired in v"),
                text,
            });
        }
    }
    found
}

/// The rule numbers `why.md` gives a reason for: every bold lead that
/// starts with a rule number or a range of them.
#[must_use]
pub fn in_why(text: &str) -> BTreeSet<u32> {
    why_entries(text).into_keys().collect()
}

/// Each rule number `why.md` names, with the text of the entries naming it.
#[must_use]
pub fn why_entries(text: &str) -> BTreeMap<u32, String> {
    let mut entries: BTreeMap<u32, String> = BTreeMap::new();
    for line in text.lines() {
        let Some(lead) = bold_lead(line) else {
            continue;
        };
        if !lead.trim_start().starts_with('R') {
            continue;
        }
        for number in numbers(lead) {
            let entry = entries.entry(number).or_default();
            entry.push_str(line);
            entry.push('\n');
        }
    }
    entries
}

/// The rule numbers `checks.md` has a row for: every table row whose first
/// cell starts with a rule number.
#[must_use]
pub fn in_checks(text: &str) -> BTreeSet<u32> {
    let mut covered = BTreeSet::new();
    for line in text.lines().filter(|line| line.starts_with('|')) {
        let cell = line.split('|').nth(1).unwrap_or_default().trim();
        if cell
            .strip_prefix('R')
            .is_some_and(|rest| rest.starts_with(|character: char| character.is_ascii_digit()))
        {
            covered.extend(numbers(cell));
        }
    }
    covered
}

/// The versions `CHANGELOG.md` has an entry for.
#[must_use]
pub fn changelog_versions(text: &str) -> BTreeSet<u32> {
    text.lines().filter_map(version_entry).collect()
}

/// `(n, rest)` for a line that starts a rule: `- **Rn.**`, `* **Rn`, or a
/// bare `**Rn`, with a word boundary after the number.
fn rule_marker(line: &str) -> Option<(u32, &str)> {
    let rest = line
        .strip_prefix(['-', '*'])
        .filter(|after| after.starts_with(char::is_whitespace))
        .map_or(line, str::trim_start);
    let digits_and_rest = rest.strip_prefix("**R")?;
    let (number, after) = leading_rule_number(digits_and_rest)?;
    if after.starts_with(|character: char| character.is_alphanumeric() || character == '_') {
        return None;
    }
    let after = after
        .strip_prefix(".**")
        .or_else(|| after.strip_prefix("**"))
        .unwrap_or(after);
    Some((number, after))
}

/// The text between a line's leading `**` pair, after an optional bullet.
fn bold_lead(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix(['-', '*'])
        .filter(|after| after.starts_with(char::is_whitespace))
        .map_or(line, str::trim_start);
    let inner = rest.strip_prefix("**")?;
    let end = inner.find('*')?;
    (end > 0 && inner[end..].starts_with("**")).then(|| &inner[..end])
}

/// Every number a span such as `R3`, `R3–R5`, `R3 to R5` or `R1, R4` names.
fn numbers(span: &str) -> Vec<u32> {
    let mut found = Vec::new();
    let mut rest = span;
    while let Some(start) = rest.find('R') {
        rest = &rest[start + 1..];
        let Some((first, after)) = leading_rule_number(rest) else {
            continue;
        };
        rest = after;
        let last = range_end(after).map_or(first, |(last, after_range)| {
            rest = after_range;
            last
        });
        found.extend(first..=last.max(first));
    }
    found
}

/// The end of a range after its first number: `–R5`, `-5`, `— R5`, ` to R5`.
fn range_end(after: &str) -> Option<(u32, &str)> {
    let trimmed = after.trim_start();
    let joined = ["–", "-", "—", "to"]
        .iter()
        .find_map(|separator| trimmed.strip_prefix(separator))?
        .trim_start();
    leading_rule_number(joined.strip_prefix('R').unwrap_or(joined))
}

/// The rule `text` names in full: `R` and a rule number, as `R12`.
#[must_use]
pub fn parse_rule_number(text: &str) -> Option<u32> {
    let (number, after) = leading_rule_number(text.strip_prefix('R')?)?;
    after.is_empty().then_some(number)
}

/// The rule number a text starts with, and the text after it. A rule number
/// is a positive integer with no leading zero (docs/format.md §3.2), so `R0`
/// and `R02` name no rule.
fn leading_rule_number(text: &str) -> Option<(u32, &str)> {
    let (number, after) = leading_number(text)?;
    let digits = &text[..text.len() - after.len()];
    (!digits.starts_with('0')).then_some((number, after))
}

/// The decimal number a text starts with, and the text after it.
fn leading_number(text: &str) -> Option<(u32, &str)> {
    let end = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let number = text[..end].parse().ok()?;
    Some((number, &text[end..]))
}

/// The version a changelog line's entry is for: `- v3`, `- 3`, `- **v3`.
fn version_entry(line: &str) -> Option<u32> {
    let rest = line.strip_prefix("- ")?;
    let rest = rest.strip_prefix("**").unwrap_or(rest);
    let rest = rest.strip_prefix('v').unwrap_or(rest);
    let (number, after) = leading_number(rest)?;
    let bounded =
        !after.starts_with(|character: char| character.is_alphanumeric() || character == '_');
    bounded.then_some(number)
}
