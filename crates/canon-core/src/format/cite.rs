//! Citations of rules in free text (docs/format.md §3.2): `STD-nn Rn` and
//! `STD-nn §Rn` in their spellings, a standard id alone, and (format 2) a
//! canon principle `CP-n` or `CP-n@v`. Pure; read by every app that reads
//! what a change or a repository cites.

use std::collections::{BTreeMap, BTreeSet};

/// The most rules one range may name; a wider one is read as malformed.
pub(crate) const MAX_RANGE: u64 = 1000;

/// What a citation names within a standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A rule, `Rn`.
    Rule,
    /// A principle, `Pn`.
    Principle,
}

/// One rule or principle a text cites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cited {
    /// The standard, `STD-nn`.
    pub standard: String,
    /// The version, digits, when the citation gave one (`STD-02@8 R6`).
    pub version: Option<String>,
    /// Whether it is a rule or a principle.
    pub kind: Kind,
    /// The number, digits, leading zeros dropped.
    pub number: String,
}

/// A range that names no rule: backwards, too wide or too large to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed {
    /// The standard, `STD-nn`.
    pub standard: String,
    /// The version, digits, when the citation gave one.
    pub version: Option<String>,
    /// The range as written, `R14 to R11`.
    pub text: String,
}

/// One canon principle a text names, `CP-n` or `CP-n@v`. Whether it is a
/// citation at all is the principles' to say (`principle::Principles::resolve`):
/// `CP-1252` names a code page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonCited {
    /// The number, digits, leading zeros dropped.
    pub number: String,
    /// The principles' version, digits, when the citation gave one.
    pub version: Option<String>,
}

/// Everything a text cites.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    /// Each rule and principle cited, once, in the order first cited.
    pub cited: Vec<Cited>,
    /// Each malformed range, in the order written.
    pub malformed: Vec<Malformed>,
    /// Each `CP-n` and `CP-n@v`, once, in the order first named.
    pub principles: Vec<CanonCited>,
}

/// One thing a citation names.
enum Item {
    One(Kind, String),
    /// A well-formed range, both ends included.
    Range(Kind, u64, u64),
    /// A range as written that names no rule.
    Malformed(String),
}

/// A citation as read at one place.
struct Found {
    standard: String,
    version: Option<String>,
    items: Vec<Item>,
    end: usize,
}

/// The standard id `text` names, `STD-nn`, matched ignoring case, the
/// number read as two digits at least (`std-2` is `STD-02`); `None` when
/// it is not one.
pub fn standard_id(text: &str) -> Option<String> {
    let chars: Vec<char> = text.trim().chars().collect();
    let at = keyword(&chars, 0, "std-")?;
    let (number, end) = digits(&chars, at)?;
    (end == chars.len()).then(|| format!("STD-{number:0>2}"))
}

/// Each `(STD-nn, rule digits)` `text` cites, once, in the order first cited:
/// `STD-01 §R12`, `STD-01 R12`, `STD-07@20 §R4, R39`, `std-1 §r3 and §R5`,
/// `STD-03 §R11 to R14` (any case, the id read as two digits at least, a
/// version ignored, a principle or a malformed range left out).
pub fn citations(text: &str) -> Vec<(String, String)> {
    rules(&read(text))
}

/// The `(STD-nn, rule digits)` pairs of `reading`, once each, in the order
/// first cited; a principle is left out, and so is a malformed range.
pub(crate) fn rules(reading: &Reading) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for cited in &reading.cited {
        if cited.kind == Kind::Rule
            && !found
                .iter()
                .any(|(id, number)| *id == cited.standard && *number == cited.number)
        {
            found.push((cited.standard.clone(), cited.number.clone()));
        }
    }
    found
}

/// Everything `text` cites: rules and principles, with the version kept,
/// each range read as every rule in it, and each malformed range reported.
pub fn read(text: &str) -> Reading {
    let chars: Vec<char> = text.chars().collect();
    let mut reading = Reading::default();
    let mut index = 0;
    while index < chars.len() {
        let Some(found) = citation_at(&chars, index) else {
            if let Some((cited, end)) = canon_at(&chars, index) {
                if !reading.principles.contains(&cited) {
                    reading.principles.push(cited);
                }
                index = end;
            } else {
                index += 1;
            }
            continue;
        };
        for item in found.items {
            match item {
                Item::One(kind, number) => {
                    add(
                        &mut reading.cited,
                        &found.standard,
                        &found.version,
                        kind,
                        number,
                    );
                }
                Item::Range(kind, from, to) => {
                    for number in from..=to {
                        add(
                            &mut reading.cited,
                            &found.standard,
                            &found.version,
                            kind,
                            number.to_string(),
                        );
                    }
                }
                Item::Malformed(text) => reading.malformed.push(Malformed {
                    standard: found.standard.clone(),
                    version: found.version.clone(),
                    text,
                }),
            }
        }
        index = found.end;
    }
    reading
}

/// `text` with each citation that names no version and whose standard is a
/// key of `map` rewritten to cite the id it maps to. A citation with a
/// version is kept as written: it names the standard as it was. Every id is
/// replaced in one pass, so two standards may trade numbers.
#[must_use]
pub fn renumbered(text: &str, map: &BTreeMap<String, String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let moved = citation_at(&chars, index)
            .filter(|found| found.version.is_none())
            .and_then(|found| Some((map.get(&found.standard)?, found.end)));
        let Some((target, end)) = moved else {
            out.push(chars[index]);
            index += 1;
            continue;
        };
        let id_end = keyword(&chars, index, "std-").map_or(index, |at| digits_end(&chars, at));
        out.push_str(target);
        out.extend(&chars[id_end..end]);
        index = end;
    }
    out
}

/// Each standard in `ids` that `text` cites without a version, once, in
/// the order first cited.
#[must_use]
pub fn unversioned(text: &str, ids: &BTreeSet<String>) -> Vec<String> {
    let mut found = Vec::new();
    for cited in read(text).cited {
        if cited.version.is_none()
            && ids.contains(&cited.standard)
            && !found.contains(&cited.standard)
        {
            found.push(cited.standard);
        }
    }
    found
}

/// Adds the citation to `cited` unless it is there.
fn add(
    cited: &mut Vec<Cited>,
    standard: &str,
    version: &Option<String>,
    kind: Kind,
    number: String,
) {
    let entry = Cited {
        standard: standard.to_owned(),
        version: version.clone(),
        kind,
        number,
    };
    if !cited.contains(&entry) {
        cited.push(entry);
    }
}

/// The citation starting at `start`: `STD-nn`, a version, then a rule or a
/// principle, with or without `§`, and the list that follows.
fn citation_at(chars: &[char], start: usize) -> Option<Found> {
    if start > 0 && is_word(chars[start - 1]) {
        return None;
    }
    let mut at = keyword(chars, start, "std-")?;
    let after = digits_end(chars, at);
    // `STD-020` is not an id: ids carry no leading zeros past two digits.
    if after - at > 2 && chars[at] == '0' {
        return None;
    }
    let (number, after) = digits(chars, at)?;
    at = after;
    let mut version = None;
    if chars.get(at) == Some(&'@') {
        let (given, after) = digits(chars, at + 1)?;
        version = Some(given);
        at = after;
    }
    let spaced = spaces(chars, at);
    if chars.get(spaced) == Some(&'§') {
        at = spaces(chars, spaced + 1);
    } else if spaced == at {
        return None;
    } else {
        at = spaced;
    }
    let (first, after) = item(chars, at)?;
    let mut items = vec![first];
    at = after;
    loop {
        let separated = spaces(chars, at);
        let Some(after) = separator(chars, separated) else {
            break;
        };
        let mut next = spaces(chars, after);
        if chars.get(next) == Some(&'§') {
            next = spaces(chars, next + 1);
        }
        let Some((more, after)) = item(chars, next) else {
            break;
        };
        items.push(more);
        at = after;
    }
    Some(Found {
        standard: format!("STD-{number:0>2}"),
        version,
        items,
        end: at,
    })
}

/// The canon principle `CP-n` or `CP-n@v` starting at `start`, matched
/// ignoring case, not inside a word, and where it ends.
fn canon_at(chars: &[char], start: usize) -> Option<(CanonCited, usize)> {
    if start > 0 && is_word(chars[start - 1]) {
        return None;
    }
    let at = keyword(chars, start, "cp-")?;
    let (number, mut end) = digits(chars, at)?;
    let mut version = None;
    if chars.get(end) == Some(&'@') {
        let (given, after) = digits(chars, end + 1)?;
        version = Some(given);
        end = after;
    }
    if chars.get(end).is_some_and(|ch| is_word(*ch)) {
        return None;
    }
    Some((CanonCited { number, version }, end))
}

/// The rule, principle or range at `at`, and where it ends.
fn item(chars: &[char], at: usize) -> Option<(Item, usize)> {
    let (kind, first, end) = numbered(chars, at)?;
    let joined = spaces(chars, end);
    if let Some(after) = joiner(chars, joined) {
        let mut next = spaces(chars, after);
        if chars.get(next) == Some(&'§') {
            next = spaces(chars, next + 1);
        }
        if let Some((other, last, after)) = numbered(chars, next)
            && other == kind
        {
            let text: String = chars[at..after].iter().collect();
            let range = match (first.parse::<u64>(), last.parse::<u64>()) {
                (Ok(from), Ok(to)) if from <= to && to - from < MAX_RANGE => {
                    Item::Range(kind, from, to)
                }
                _ => Item::Malformed(text),
            };
            return Some((range, after));
        }
    }
    Some((Item::One(kind, first), end))
}

/// The kind, number and end of `R12` or `P3` at `at`, not followed by a
/// word character.
fn numbered(chars: &[char], at: usize) -> Option<(Kind, String, usize)> {
    let kind = match chars.get(at)? {
        'R' | 'r' => Kind::Rule,
        'P' | 'p' => Kind::Principle,
        _ => return None,
    };
    let (number, end) = digits(chars, at + 1)?;
    if chars.get(end).is_some_and(|ch| is_word(*ch)) {
        return None;
    }
    Some((kind, number, end))
}

/// After `to`, `-`, `–` or `—` at `at`.
fn joiner(chars: &[char], at: usize) -> Option<usize> {
    match chars.get(at) {
        Some('-' | '–' | '—') => Some(at + 1),
        _ => keyword(chars, at, "to"),
    }
}

/// After `,`, `and`, `&` or `/` at `at`.
fn separator(chars: &[char], at: usize) -> Option<usize> {
    match chars.get(at) {
        Some(',' | '&' | '/') => Some(at + 1),
        _ => keyword(chars, at, "and"),
    }
}

/// After `word` at `at`, matched ignoring ASCII case.
fn keyword(chars: &[char], at: usize, word: &str) -> Option<usize> {
    let mut end = at;
    for expected in word.chars() {
        if !chars.get(end)?.eq_ignore_ascii_case(&expected) {
            return None;
        }
        end += 1;
    }
    Some(end)
}

/// The ASCII digits at `at`, leading zeros dropped (`0` for all zeros),
/// and the index after them. Kept as text, so a number too large for any
/// integer is still read whole.
fn digits(chars: &[char], at: usize) -> Option<(String, usize)> {
    let end = digits_end(chars, at);
    if end == at {
        return None;
    }
    let text: String = chars[at..end].iter().collect();
    let trimmed = text.trim_start_matches('0');
    let number = if trimmed.is_empty() { "0" } else { trimmed };
    Some((number.to_owned(), end))
}

/// The index after the ASCII digits at `at`; `at` when there are none.
fn digits_end(chars: &[char], at: usize) -> usize {
    chars[at.min(chars.len())..]
        .iter()
        .position(|ch| !ch.is_ascii_digit())
        .map_or(chars.len(), |offset| at + offset)
}

/// The index after the whitespace at `at`.
fn spaces(chars: &[char], at: usize) -> usize {
    chars[at.min(chars.len())..]
        .iter()
        .position(|ch| !ch.is_whitespace())
        .map_or(chars.len(), |offset| at + offset)
}

/// Whether `ch` is a word character, as a regex `\w` reads it.
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}
