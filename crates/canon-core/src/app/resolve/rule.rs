//! The pure part of `resolve` (docs/design/canon/2_design.md §6.1): what a
//! path selector names, whether a bind glob matches it, a rule's one-line
//! summary, and rule numbers as ranges. Citations are `format::cite`'s;
//! the glob grammar and the summary are `format`'s, shared with its index.

pub(super) use crate::format::rule::summary;

use crate::format::glob;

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
