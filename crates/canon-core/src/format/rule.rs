//! The parts of a standard's prose files the tool reads (docs/format.md
//! §3.2 to §3.4): the rule bullets and their clusters, the rule numbers
//! `why.md` and `checks.md` name, and the versions `CHANGELOG.md` has, with
//! each version entry's text.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// The longest summary, in characters, its ellipsis included.
const SUMMARY_LIMIT: usize = 120;

/// What ends a cut summary.
const ELLIPSIS: char = '…';

/// Words whose trailing `.` does not end a sentence.
const ABBREVIATIONS: [&str; 5] = ["e.g", "i.e", "etc", "vs", "cf"];

/// One rule bullet of a standard's `## Rules` section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bullet {
    /// The rule number, `n` of `Rn`.
    pub number: u32,
    /// The `###` heading above the bullet, if any.
    pub cluster: Option<String>,
    /// Whether the bullet reads `*Retired in vN.*`.
    pub retired: bool,
    /// The bullet's text after its `**Rn.**` marker: its first line plus its
    /// indented continuation lines (its nested list items).
    pub text: String,
}

/// One version entry of `CHANGELOG.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// The version it is for.
    pub version: u32,
    /// The first `YYYY-MM-DD` in it, if any.
    pub date: Option<String>,
    /// Its text: the bullet line and the indented lines under it.
    pub text: String,
}

/// The normative keyword of a rule, the strongest its text uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// MAY.
    May,
    /// SHOULD or SHOULD NOT.
    Should,
    /// MUST or MUST NOT.
    Must,
}

impl Level {
    /// The keyword.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::May => "MAY",
            Self::Should => "SHOULD",
            Self::Must => "MUST",
        }
    }
}

/// The rule bullets of `text`'s `## Rules` section, in order.
#[must_use]
pub fn bullets(text: &str) -> Vec<Bullet> {
    section_bullets(text, "Rules", 'R')
}

/// The principle bullets of `text`'s `## Principles` section, in order
/// (format 2): each starts `- **Pn.`.
#[must_use]
pub fn principle_bullets(text: &str) -> Vec<Bullet> {
    section_bullets(text, "Principles", 'P')
}

/// A bullet's one-line summary from its first line after the `**Rn.**`
/// marker: its first sentence, after the italic name it may open with
/// (`*Declared layer order.* Code ...` gives `Declared layer order. Code
/// ...`), emphasis marks dropped and code kept whole, cut to 120
/// characters. Later lines of a rule (its nested list items) never change
/// the summary, so an index written before they were read stays current.
#[must_use]
pub fn summary(text: &str) -> String {
    let first = text.lines().next().unwrap_or_default();
    let (name, body) = label(first.trim_start());
    let body = strip_emphasis(body);
    let sentence = first_sentence(body.trim());
    let name = name.map(|name| name.trim().trim_end_matches('.'));
    let whole = match name {
        Some(name) if !sentence.is_empty() => format!("{name}. {sentence}"),
        Some(name) => format!("{name}."),
        None => sentence.to_owned(),
    };
    let whole = whole.trim();
    if whole.chars().count() <= SUMMARY_LIMIT {
        return whole.to_owned();
    }
    let cut: String = whole.chars().take(SUMMARY_LIMIT - 1).collect();
    format!("{}{ELLIPSIS}", cut.trim_end())
}

/// The strongest normative keyword (docs/format.md §1) in a bullet's text,
/// outside code spans; `None` when it uses none.
#[must_use]
pub fn level(text: &str) -> Option<Level> {
    let mut at = 0;
    let mut strongest = None;
    let spans = code_spans(text);
    let ends = spans.iter().map(|span| (span.start, span.end));
    for (start, next) in ends.chain([(text.len(), text.len())]) {
        for word in text[at..start].split(|ch: char| !ch.is_alphanumeric() && ch != '_') {
            strongest = strongest.max(match word {
                "MUST" => Some(Level::Must),
                "SHOULD" => Some(Level::Should),
                "MAY" => Some(Level::May),
                _ => None,
            });
        }
        at = next;
    }
    strongest
}

/// The body with Markdown emphasis marks (`*`) dropped outside code spans.
fn strip_emphasis(body: &str) -> String {
    remove_outside_code(body, "*")
}

/// `text` with every `mark` dropped outside code spans, whose bytes are kept
/// whole, `mark` included. See [`code_spans`] for what is a span.
pub(super) fn remove_outside_code(text: &str, mark: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut at = 0;
    for span in code_spans(text) {
        clean.push_str(&text[at..span.start].replace(mark, ""));
        clean.push_str(&text[span.clone()]);
        at = span.end;
    }
    clean.push_str(&text[at..].replace(mark, ""));
    clean
}

/// The byte ranges of the Markdown code spans in `text`. A span runs from
/// an opening backtick run to the next run of the same length, both runs
/// included. An unmatched run is literal text, and so is a backtick a
/// backslash escapes; a backslash inside a span is literal.
fn code_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        match bytes[pos] {
            b'\\' if matches!(bytes.get(pos + 1), Some(b'`' | b'\\')) => pos += 2,
            b'`' => {
                let run = bytes[pos..]
                    .iter()
                    .take_while(|byte| **byte == b'`')
                    .count();
                if let Some(end) = find_close(&text[pos..], run) {
                    spans.push(pos..pos + end);
                    pos += end;
                } else {
                    pos += run;
                }
            }
            _ => pos += 1,
        }
    }
    spans
}

/// The byte length through the closing backtick run of the code span `text`
/// opens with (`run` backticks), or `None` when no run of that length
/// follows. A longer or shorter run is span content, not the close.
fn find_close(text: &str, run: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut pos = run;
    while pos < bytes.len() {
        if bytes[pos] == b'`' {
            let mut len = 0;
            while pos + len < bytes.len() && bytes[pos + len] == b'`' {
                len += 1;
            }
            if len == run {
                return Some(pos + run);
            }
            pos += len;
        } else {
            pos += 1;
        }
    }
    None
}

/// The italic name `*...*` a text opens with, and the text after it.
fn label(text: &str) -> (Option<&str>, &str) {
    let Some(inner) = text.strip_prefix('*') else {
        return (None, text);
    };
    match inner.find('*') {
        Some(end) if end > 0 => (Some(&inner[..end]), inner[end + 1..].trim_start()),
        _ => (None, text),
    }
}

/// The text up to its first `.`, `!` or `?` followed by a space or the
/// end, outside code spans and not after an abbreviation.
fn first_sentence(text: &str) -> &str {
    let spans = code_spans(text);
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        let ends = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        let in_code = spans.iter().any(|span| span.contains(&index));
        if matches!(ch, '.' | '!' | '?') && !in_code && ends {
            let before = &text[..index];
            let abbreviation = ABBREVIATIONS.iter().any(|word| {
                let Some(start) = before.len().checked_sub(word.len()) else {
                    return false;
                };
                let Some(prefix) = before.get(..start) else {
                    return false;
                };
                let Some(suffix) = before.get(start..) else {
                    return false;
                };
                suffix.eq_ignore_ascii_case(word)
                    && prefix
                        .chars()
                        .next_back()
                        .is_none_or(|character| !character.is_alphanumeric())
            });
            if ch == '.' && abbreviation {
                continue;
            }
            return &text[..index + ch.len_utf8()];
        }
    }
    text
}

/// The bullets marked `letter` (`R` or `P`) in `text`'s `## <heading>`
/// section, in order, each with the `###` cluster above it. A bullet's
/// text is its first line after the marker plus its indented continuation
/// lines (the nested list items and their paragraphs), each without the
/// block's two-space indent; a blank line belongs to the bullet when an
/// indented line follows it.
fn section_bullets(text: &str, heading: &str, letter: char) -> Vec<Bullet> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    let mut inside = false;
    let mut cluster: Option<String> = None;
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if let Some(title) = line.strip_prefix("## ") {
            inside = title.trim() == heading;
            cluster = None;
            at += 1;
        } else if !inside {
            at += 1;
        } else if let Some(title) = line.strip_prefix("### ") {
            cluster = Some(title.trim().to_owned());
            at += 1;
        } else if let Some((number, rest)) = marker(line, letter) {
            let mut parts = vec![rest.trim().to_owned()];
            let mut next = at + 1;
            while next < lines.len() {
                let following = lines[next];
                if following.trim().is_empty() {
                    let mut after = next + 1;
                    while after < lines.len() && lines[after].trim().is_empty() {
                        after += 1;
                    }
                    let continues = after < lines.len() && lines[after].starts_with([' ', '\t']);
                    if !continues {
                        break;
                    }
                    while next < after {
                        parts.push(String::new());
                        next += 1;
                    }
                    continue;
                }
                if !following.starts_with([' ', '\t']) {
                    break;
                }
                parts.push(following.strip_prefix("  ").unwrap_or(following).to_owned());
                next += 1;
            }
            let joined = parts.join("\n");
            found.push(Bullet {
                number,
                cluster: cluster.clone(),
                retired: joined.starts_with("*Retired in v"),
                text: joined,
            });
            at = next;
        } else {
            at += 1;
        }
    }
    found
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
    checks_cells(text).into_keys().collect()
}

/// Each rule number `checks.md` has a row for, with the text of its other
/// cells; a later row naming the same number adds to it.
#[must_use]
pub fn checks_cells(text: &str) -> BTreeMap<u32, String> {
    let mut cells: BTreeMap<u32, String> = BTreeMap::new();
    for line in text.lines().filter(|line| line.starts_with('|')) {
        let first = line.split('|').nth(1).unwrap_or_default().trim();
        let names_rule = first
            .strip_prefix('R')
            .is_some_and(|rest| rest.starts_with(|character: char| character.is_ascii_digit()));
        if !names_rule {
            continue;
        }
        let rest = line
            .trim()
            .trim_matches('|')
            .split('|')
            .skip(1)
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" | ");
        for number in numbers(first) {
            let cell = cells.entry(number).or_default();
            if !cell.is_empty() {
                cell.push_str(" | ");
            }
            cell.push_str(&rest);
        }
    }
    cells
}

/// The version entries of `CHANGELOG.md`, in file order. An entry runs from
/// its top-level bullet to the next line that is not indented.
#[must_use]
pub fn releases(text: &str) -> Vec<Release> {
    let mut found: Vec<Release> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        if let Some(version) = version_entry(line) {
            found.push(Release {
                version,
                date: None,
                text: line.to_owned(),
            });
            open = true;
        } else if open && line.starts_with([' ', '\t']) {
            if let Some(release) = found.last_mut() {
                release.text.push('\n');
                release.text.push_str(line);
            }
        } else {
            open = false;
        }
    }
    for release in &mut found {
        release.date = first_date(&release.text);
    }
    found
}

/// The versions `CHANGELOG.md` has an entry for.
#[must_use]
pub fn changelog_versions(text: &str) -> BTreeSet<u32> {
    text.lines().filter_map(version_entry).collect()
}

/// `(n, rest)` for a line that starts a rule: `- **Rn.**`, `* **Rn`, or a
/// bare `**Rn`, with a word boundary after the number; `letter` is `R`, or
/// `P` for a principle.
fn marker(line: &str, letter: char) -> Option<(u32, &str)> {
    let rest = line
        .strip_prefix(['-', '*'])
        .filter(|after| after.starts_with(char::is_whitespace))
        .map_or(line, str::trim_start);
    let digits_and_rest = rest.strip_prefix("**")?.strip_prefix(letter)?;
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
/// A range that runs backwards or names more than `cite::MAX_RANGE` rules,
/// counted inclusively (`R1–R1000` names 1,000), or has an endpoint above
/// `u32::MAX`, is ignored.
#[must_use]
pub fn numbers(span: &str) -> Vec<u32> {
    let mut found = Vec::new();
    let mut rest = span;
    while let Some(start) = rest.find('R') {
        rest = &rest[start + 1..];
        let Some((first, after)) = leading_rule_number(rest) else {
            // A first number that names no rule (an overflowing or
            // leading-zero digit run) still heads its range when one
            // follows, so consume the digits and any range after them:
            // the second endpoint must not be reread as a single rule.
            let digit_end = rest
                .find(|character: char| !character.is_ascii_digit())
                .unwrap_or(rest.len());
            if digit_end > 0 {
                let after_digits = &rest[digit_end..];
                rest = match range_end(after_digits) {
                    Some((_, after_range)) => after_range,
                    None => after_digits,
                };
            }
            continue;
        };
        rest = after;
        match range_end(after) {
            Some((Some(last), after_range)) => {
                rest = after_range;
                if let Some(width) = last.checked_sub(first)
                    && u64::from(width) < super::cite::MAX_RANGE
                {
                    found.extend(first..=last);
                }
            }
            Some((None, after_range)) => rest = after_range,
            None => found.push(first),
        }
    }
    found
}

/// The end of a range after its first number: `–R5`, `-5`, `— R5`, ` to R5`.
/// A decimal endpoint that overflows `u32` is consumed and returned without
/// a value, so its valid start cannot be mistaken for a single rule.
fn range_end(after: &str) -> Option<(Option<u32>, &str)> {
    let trimmed = after.trim_start();
    let joined = ["–", "-", "—", "to"]
        .iter()
        .find_map(|separator| trimmed.strip_prefix(separator))?
        .trim_start();
    let endpoint = joined.strip_prefix('R').unwrap_or(joined);
    let digit_end = endpoint
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(endpoint.len());
    let digits = &endpoint[..digit_end];
    if digits.is_empty() {
        return None;
    }
    if let Some((last, after_range)) = leading_rule_number(endpoint) {
        return Some((Some(last), after_range));
    }
    let significant_digits = digits.trim_start_matches('0');
    (!significant_digits.is_empty() && significant_digits.parse::<u32>().is_err())
        .then_some((None, &endpoint[digit_end..]))
}

/// The rule `text` names in full: `R` and a rule number, as `R12`.
#[must_use]
pub fn parse_rule_number(text: &str) -> Option<u32> {
    let (number, after) = leading_rule_number(text.strip_prefix('R')?)?;
    after.is_empty().then_some(number)
}

/// The principle `text` names in full: `P` and a number, as `P3`.
#[must_use]
pub fn parse_principle_number(text: &str) -> Option<u32> {
    let (number, after) = leading_rule_number(text.strip_prefix('P')?)?;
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

/// The first `YYYY-MM-DD` in `text`.
fn first_date(text: &str) -> Option<String> {
    text.char_indices()
        .filter_map(|(start, _)| text.get(start..start + 10))
        .find(|candidate| super::date::is_date(candidate))
        .map(str::to_owned)
}

/// The version a changelog line's entry is for: `- v3`, `- 3`, `- **v3`.
#[must_use]
pub fn version_entry(line: &str) -> Option<u32> {
    let rest = line.strip_prefix("- ")?;
    let rest = rest.strip_prefix("**").unwrap_or(rest);
    let rest = rest.strip_prefix('v').unwrap_or(rest);
    let (number, after) = leading_number(rest)?;
    let bounded =
        !after.starts_with(|character: char| character.is_alphanumeric() || character == '_');
    bounded.then_some(number)
}
