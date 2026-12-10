//! The pure part of `resolve` (docs/design/0-canon/2_design.md §6.1): what a
//! path selector names, whether a bind glob matches it, a rule's one-line
//! summary, and rule numbers as ranges. Citations are `format::cite`'s;
//! the glob grammar and the summary are `format`'s, shared with its index.

pub(super) use crate::format::rule::summary;

use super::Problem;
use crate::format::cite::{Cited, Reading};
use crate::format::glob;
use crate::format::vendor::lock::Renumbered;

/// The rules one response lists across every standard's index before each
/// index collapses to its cluster headings.
pub(super) const INDEX_RULE_LIMIT: usize = 60;

/// A path a change touches, as `--paths` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Selector {
    /// The path relative to the root; empty for the root itself.
    pub(super) path: String,
    /// Whether it names a directory, so a glob matching a file under it
    /// binds.
    pub(super) under: bool,
}

/// The path `text` names, relative to the root: `file:a/b.rs`, `dir:a/b`,
/// `symbol:a/b.rs#name` (a symbol counts as its file), or a bare path, read
/// as a directory when it ends in `/` and as a file otherwise. `.`
/// segments are dropped and `dir:.` is the root. An absolute path is made
/// relative to the root by `relative`, which says `None` when it is not
/// beneath it.
///
/// # Errors
///
/// One line saying why, when the path is absolute and not beneath the
/// root, holds a `..` segment, or names nothing (an empty `file:` or
/// `dir:`).
pub(super) fn selector(
    text: &str,
    relative: impl Fn(&str) -> Option<String>,
) -> Result<Selector, String> {
    let (kind, rest) = match text.split_once(':') {
        Some((kind @ ("file" | "dir" | "symbol"), rest)) => (kind, rest),
        _ if text.trim_end().ends_with('/') => ("dir", text),
        _ => ("file", text),
    };
    let rest = if kind == "symbol" {
        rest.split_once('#').map_or(rest, |(path, _)| path)
    } else {
        rest
    };
    let rest = rest.trim();
    let outside = || format!("{text:?} is outside the repository's root");
    let relative = if rest.starts_with('/') {
        if rest.split('/').any(|part| part == "..") {
            return Err(outside());
        }
        let found = relative(rest).ok_or_else(outside)?;
        if found.is_empty() {
            ".".to_owned()
        } else {
            found
        }
    } else {
        rest.to_owned()
    };
    if relative.is_empty() {
        return Err(format!("{text:?} names no path"));
    }
    let mut parts = Vec::new();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(format!("{text:?} leaves its directory with \"..\"")),
            part => parts.push(part),
        }
    }
    if kind != "dir" && parts.is_empty() {
        return Err(format!("{text:?} names no file"));
    }
    Ok(Selector {
        path: parts.join("/"),
        under: kind == "dir",
    })
}

/// Whether `glob` matches the file `selector` names, or, for a directory,
/// could match a file under it. Both are anchored at the root. `*` and `?`
/// stay inside one segment and `[...]` is a class (`[!...]` negated); a
/// whole segment `**` spans any number of segments, none included, except
/// as the last, where at least one must remain.
pub(super) fn glob_matches(glob: &str, selector: &Selector) -> bool {
    let glob: Vec<&str> = glob.trim_matches('/').split('/').collect();
    let path: Vec<&str> = selector
        .path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    glob::segments(&glob, &path, selector.under)
}

/// `[1, 2, 3, 7]` as `R1–R3, R7`.
pub(super) fn ranges(numbers: &[u32]) -> String {
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable();
    let mut parts: Vec<String> = Vec::new();
    let mut run: Option<(u32, u32)> = None;
    for number in sorted {
        run = match run {
            Some((first, last)) if number == last + 1 => Some((first, number)),
            Some((first, last)) => {
                parts.push(range(first, last));
                Some((number, number))
            }
            None => Some((number, number)),
        };
    }
    if let Some((first, last)) = run {
        parts.push(range(first, last));
    }
    parts.join(", ")
}

/// One run of rule numbers.
fn range(first: u32, last: u32) -> String {
    if first == last {
        format!("R{first}")
    } else {
        format!("R{first}–R{last}")
    }
}

/// Read each citation in `reading` as the canon's renumbering says it was
/// written (docs/format.md §9.6), on `as_of` or, with none, today:
///
/// - a number given out again names the retired standard that held it, as
///   `STD-nn@<until>`, when the citation's version is at or below `until`,
///   or it names no version and `as_of` is before the renumbering;
/// - a number a standard moved away from names that standard under its
///   new number when the citation carries a version or `as_of` is before
///   the renumbering; read today without a version it names nothing, and
///   is a `standard_renumbered` problem.
pub(super) fn as_written(
    reading: &mut Reading,
    renumbering: &Renumbered,
    as_of: Option<&str>,
) -> Vec<Problem> {
    let before = as_of.is_some_and(|date| date < renumbering.date.as_str());
    let mut problems = Vec::new();
    let mut read: Vec<Cited> = Vec::with_capacity(reading.cited.len());
    for mut cited in std::mem::take(&mut reading.cited) {
        if let Some(moved) = renumbering.map.get(&cited.standard) {
            if before || cited.version.is_some() {
                cited.standard.clone_from(moved);
                cited.version = None;
            } else {
                problems.push(Problem {
                    code: "standard_renumbered",
                    standard: Some(cited.standard.clone()),
                    rule: Some(cited.number.clone()),
                    pin: None,
                    message: format!(
                        "{old} was renumbered to {moved} on {date}; cite {moved}, or pass --as-of with the date the citation was written",
                        old = cited.standard,
                        date = renumbering.date
                    ),
                });
                continue;
            }
        } else if let Some(until) = renumbering.until.get(&cited.standard) {
            let held = match &cited.version {
                Some(version) => version
                    .parse::<u32>()
                    .is_ok_and(|version| version <= *until),
                None => before,
            };
            if held {
                cited.standard = format!("{}@{until}", cited.standard);
            }
        }
        if !read.contains(&cited) {
            read.push(cited);
        }
    }
    reading.cited = read;
    problems
}

/// Whether `path` is the directory `directory` or beneath it.
pub(super) fn inside(path: &str, directory: &str) -> bool {
    let directory = directory.trim_matches('/');
    path == directory
        || path
            .strip_prefix(directory)
            .is_some_and(|rest| rest.starts_with('/'))
}
