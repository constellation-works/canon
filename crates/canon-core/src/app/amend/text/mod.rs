//! The prose writers of `amend`: pure edits of a standard's Markdown files,
//! each over the file's lines, following the form the file already uses.
//!
//! A file is held as its lines split on `\n`, so joining them gives the
//! bytes back. Each writer edits in place and reads nothing else: the rule
//! bullets and frontmatter of `STD-nn.md` ([`standard`]), the reasons in
//! `why.md` ([`why`]), the gate rows of `checks.md` ([`check`]), the
//! pointers of `exemplars.md` ([`exemplar`]) and the entries of
//! `CHANGELOG.md` ([`changelog`]). [`template`] renders a new standard from
//! the canon's `_template/`, and [`subgroup`] a new subgroup's files.

pub(super) mod changelog;

pub(super) mod check;

pub(super) mod exemplar;

pub(super) mod standard;

pub(super) mod subgroup;

pub(super) mod template;

pub(super) mod why;

use crate::format::rule;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// The rule numbers of each cluster, `None` for rules under no `###`.
pub(super) type Clusters = BTreeMap<Option<String>, BTreeSet<u32>>;

/// `text` as lines split on `\n`; [`join`] gives the text back.
pub(super) fn lines(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_owned).collect()
}

/// The text of `lines`.
pub(super) fn join(lines: &[String]) -> String {
    lines.join("\n")
}

/// Replace a range of lines while keeping the line endings used by its
/// neighbors. A trailing `\r` is the line-ending marker retained by
/// [`lines`] for CRLF files.
pub(super) fn splice(lines: &mut Vec<String>, range: Range<usize>, mut replacement: Vec<String>) {
    let (first_crlf, last_crlf) = if range.is_empty() {
        let crlf = inserted_line_ending(lines, range.start);
        (crlf, crlf)
    } else {
        (
            lines
                .get(range.start)
                .is_some_and(|line| line.ends_with('\r')),
            lines
                .get(range.end - 1)
                .is_some_and(|line| line.ends_with('\r')),
        )
    };
    let replacement_len = replacement.len();
    for (index, line) in replacement.iter_mut().enumerate() {
        let crlf = if index + 1 == replacement_len {
            last_crlf
        } else {
            first_crlf
        };
        if crlf && !line.ends_with('\r') {
            line.push('\r');
        }
    }
    lines.splice(range, replacement);
}

/// Whether an insertion at `at` takes CRLF: the line it follows does, or
/// else the line it precedes. The line before goes first, since at the end
/// of the text the piece after a final newline is empty and has no `\r`.
fn inserted_line_ending(lines: &[String], at: usize) -> bool {
    at.checked_sub(1)
        .and_then(|previous| lines.get(previous))
        .or_else(|| lines.get(at))
        .is_some_and(|line| line.ends_with('\r'))
}

/// Whether a line continues the block above it: it is indented.
fn indented(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

/// The end, exclusive, of the bullet or paragraph that starts at `start`:
/// indented lines continue it, as does a blank line followed by an indented
/// one.
pub(super) fn block_end(lines: &[String], start: usize) -> usize {
    let mut at = start + 1;
    while let Some(line) = lines.get(at) {
        if line.trim().is_empty() {
            let mut next = at;
            while lines.get(next).is_some_and(|line| line.trim().is_empty()) {
                next += 1;
            }
            if lines.get(next).is_some_and(|line| indented(line)) {
                at = next;
                continue;
            }
            break;
        }
        if !indented(line) {
            break;
        }
        at += 1;
    }
    at
}

/// The body of the `## title` section, `(start, end)` with `end`
/// exclusive, or `None` when there is no such section.
pub(super) fn section(lines: &[String], title: &str) -> Option<(usize, usize)> {
    let mut start = None;
    for (at, line) in lines.iter().enumerate() {
        if let Some(heading) = line.strip_prefix("## ") {
            if let Some(begin) = start {
                return Some((begin, at));
            }
            if heading.trim() == title {
                start = Some(at + 1);
            }
        }
    }
    start.map(|begin| (begin, lines.len()))
}

/// `at`, moved back over the blank lines above it.
pub(super) fn trim_back(lines: &[String], at: usize) -> usize {
    let mut at = at;
    while at > 0 && lines.get(at - 1).is_some_and(|line| line.trim().is_empty()) {
        at -= 1;
    }
    at
}

/// The lines of a block whose first line is `text`'s first line: each
/// later line is indented by two spaces unless it already is.
pub(super) fn continued(text: &str) -> Vec<String> {
    let mut parts = text.split('\n');
    let mut out = vec![parts.next().unwrap_or_default().to_owned()];
    out.extend(parts.map(|line| {
        if indented(line) {
            line.to_owned()
        } else {
            format!("  {line}")
        }
    }));
    out
}

/// `text` with the `ids` it does not name yet appended in parentheses,
/// before a closing full stop when it ends with one.
pub(super) fn cite(text: &str, ids: &[String]) -> String {
    let missing: Vec<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|id| !text.contains(id))
        .collect();
    if missing.is_empty() {
        return text.to_owned();
    }
    let note = missing.join(", ");
    match text.strip_suffix('.') {
        Some(stem) => format!("{stem} ({note})."),
        None => format!("{text} ({note})"),
    }
}

/// Where a new entry for rule `number` goes among `items`, each the rule
/// numbers an entry names and the line after it, in file order. A file kept
/// in rule order takes it after the last entry numbered below it; a file
/// grouped by cluster, after the last entry of a rule in `peers`; otherwise
/// after the last entry. `default` when there are no entries, or none below.
pub(super) fn insertion_point(
    items: &[(BTreeSet<u32>, usize)],
    number: u32,
    peers: &BTreeSet<u32>,
    default: usize,
) -> usize {
    let Some((_, last)) = items.last() else {
        return default;
    };
    let firsts: Vec<u32> = items
        .iter()
        .map(|(numbers, _)| numbers.first().copied().unwrap_or(0))
        .collect();
    if firsts.windows(2).all(|pair| pair[0] < pair[1]) {
        return items
            .iter()
            .filter(|(numbers, _)| numbers.first().is_some_and(|first| *first < number))
            .map(|(_, end)| *end)
            .next_back()
            .unwrap_or(default);
    }
    items
        .iter()
        .filter(|(numbers, _)| !numbers.is_disjoint(peers))
        .map(|(_, end)| *end)
        .next_back()
        .unwrap_or(*last)
}

/// Every rule number a lead such as `R3`, `R3–R5` or `R1, R4` names.
pub(super) fn numbers(span: &str) -> BTreeSet<u32> {
    rule::numbers(span).into_iter().collect()
}

#[cfg(test)]
mod tests;
