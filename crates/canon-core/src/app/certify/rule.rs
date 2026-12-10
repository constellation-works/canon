//! The pure part of `certify` (docs/design/certification-ledger/2_design.md
//! §5): what a reader's label, an `--open` list and a path must be, the
//! result a row records, and which earlier rows a write keeps.

use crate::format::is_plain_segment;
use crate::format::ledger::{Outcome, Row};
use std::collections::BTreeSet;

/// Whether `reader` is a label a row can hold: not empty or blank, and no
/// control character, which would break the row's line.
pub(super) fn reader_valid(reader: &str) -> bool {
    !reader.trim().is_empty() && !reader.chars().any(char::is_control)
}

/// The rule numbers `open` names, each `Rn` (`n` a positive integer with no
/// leading zero), in number order and once each.
///
/// # Errors
///
/// The first entry that is not `Rn`.
pub(super) fn open_rules(open: &[String]) -> Result<Vec<u32>, String> {
    let mut numbers = BTreeSet::new();
    for given in open {
        let number = given
            .trim()
            .strip_prefix('R')
            .filter(|digits| {
                !digits.is_empty()
                    && !digits.starts_with('0')
                    && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
            .and_then(|digits| digits.parse::<u32>().ok())
            .ok_or_else(|| given.clone())?;
        numbers.insert(number);
    }
    Ok(numbers.into_iter().collect())
}

/// The result a row records for `open`: `clean` when it names no rule.
pub(super) fn outcome(open: &[u32]) -> Outcome {
    if open.is_empty() {
        Outcome::Clean
    } else {
        Outcome::Open(open.iter().map(|number| format!("R{number}")).collect())
    }
}

/// `path` as a ledger row's path, relative to the root: a leading `./` is
/// dropped; `None` when what is left is not `/`-separated plain segments or
/// holds a backslash or a control character.
pub(super) fn row_path(path: &str) -> Option<String> {
    let mut rest = path;
    while let Some(stripped) = rest.strip_prefix("./") {
        rest = stripped;
    }
    let plain = !rest.is_empty()
        && rest.split('/').all(is_plain_segment)
        && !rest.contains('\\')
        && !rest.chars().any(char::is_control);
    plain.then(|| rest.to_owned())
}

/// Whether `path` is the vendored directory `vendored` or beneath it.
pub(super) fn inside(path: &str, vendored: &str) -> bool {
    let vendored = vendored.trim_matches('/');
    path == vendored
        || path
            .strip_prefix(vendored)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The ledger's rows after a write: each row of `written`, and each row of
/// `earlier` for a path not written that `holds` keeps; with the paths of
/// the earlier rows it drops, in path order.
pub(super) fn merge(
    earlier: Vec<Row>,
    written: Vec<Row>,
    mut holds: impl FnMut(&str) -> bool,
) -> (Vec<Row>, Vec<String>) {
    let paths: BTreeSet<String> = written.iter().map(|row| row.path.clone()).collect();
    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    for row in earlier {
        if paths.contains(&row.path) {
            continue;
        }
        if holds(&row.path) {
            kept.push(row);
        } else {
            dropped.push(row.path);
        }
    }
    kept.extend(written);
    dropped.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    (kept, dropped)
}
