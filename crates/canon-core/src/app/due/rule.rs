//! The pure part of `due` (docs/design/certification-ledger/2_design.md §3,
//! §4 and §6): whether a row holds, the order of the due files, and the
//! batch that fills the bounds.

use std::collections::BTreeMap;

use super::Reason;
use crate::app::resolve::RuleSet;
use crate::format::glob;
use crate::format::ledger::{Outcome, Row};

/// Where one bound file stands with one standard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// The standard does not bind the path, so it is neither counted nor due.
    Unbound,
    /// Its row holds and is clean.
    Clean,
    /// Its row holds and is open.
    Open,
    /// It is due for `rules`, for `reason`.
    Due {
        /// Why.
        reason: Reason,
        /// The rules to read, by number.
        rules: Vec<u32>,
    },
}

/// Where the file stands, given its ledger `row`, its blob id `blob` in the
/// working tree (`None` when it could not be hashed) and its rule `set`
/// (`None` when the standard does not bind it). The row holds while the
/// blob ids are equal, the standard binds the path, the row's version is
/// not above the pin, and no rule of the set was added or changed after the
/// row's version. When only the last fails the file is due for those rules;
/// otherwise for its whole set. A row never expires by date.
pub(super) fn standing(row: Option<&Row>, blob: Option<&str>, set: Option<&RuleSet>) -> Standing {
    let Some(set) = set else {
        return Standing::Unbound;
    };
    let whole = |reason| Standing::Due {
        reason,
        rules: set.rules.clone(),
    };
    let Some(row) = row else {
        return whole(Reason::NoRow);
    };
    if blob != Some(row.blob.as_str()) {
        return whole(Reason::Content);
    }
    let Some(version) = row
        .version
        .parse::<u32>()
        .ok()
        .filter(|version| *version <= set.version)
    else {
        return whole(Reason::Version);
    };
    let newer: Vec<u32> = set
        .rules
        .iter()
        .copied()
        .filter(|number| {
            set.touched
                .get(number)
                .is_some_and(|touched| *touched > version)
        })
        .collect();
    if !newer.is_empty() {
        return Standing::Due {
            reason: Reason::Rules,
            rules: newer,
        };
    }
    match row.outcome {
        Outcome::Clean => Standing::Clean,
        Outcome::Open(_) => Standing::Open,
    }
}

/// Whether a glob of `skip` matches `path`.
pub(super) fn skipped(path: &str, skip: &[String]) -> bool {
    skip.iter().any(|pattern| glob::matches(pattern, path))
}

/// The due files in reading order: coldest first by the day each last
/// changed (`None` last), ties by path bytes, then grouped so a directory's
/// files come together, the directories in the order of their coldest file.
pub(super) fn order(due: &BTreeMap<String, Option<String>>) -> Vec<String> {
    let mut sorted: Vec<(&String, &Option<String>)> = due.iter().collect();
    sorted.sort_by(|(left, left_day), (right, right_day)| {
        (left_day.is_none(), left_day, left.as_bytes()).cmp(&(
            right_day.is_none(),
            right_day,
            right.as_bytes(),
        ))
    });
    let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
    for (path, _) in sorted {
        let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
        match groups.iter_mut().find(|(known, _)| *known == directory) {
            Some((_, files)) => files.push(path.clone()),
            None => groups.push((directory, vec![path.clone()])),
        }
    }
    groups.into_iter().flat_map(|(_, files)| files).collect()
}

/// The batch from `ordered`: at most `limit` files and `budget` lines, each
/// file taken in turn when it fits what is left and passed over when it does
/// not, or when `lines_of` gives no count (it cannot be read). The first file
/// longer than the whole budget is returned alone.
///
/// # Errors
///
/// The first error `lines_of` gives.
pub(super) fn fill<E>(
    ordered: &[String],
    limit: usize,
    budget: usize,
    mut lines_of: impl FnMut(&str) -> Result<Option<usize>, E>,
) -> Result<Vec<(String, usize)>, E> {
    let mut picked: Vec<(String, usize)> = Vec::new();
    let mut used = 0_usize;
    for path in ordered {
        if picked.len() >= limit || used >= budget {
            break;
        }
        let Some(lines) = lines_of(path)? else {
            continue;
        };
        if picked.is_empty() && lines > budget {
            picked.push((path.clone(), lines));
            break;
        }
        if used.saturating_add(lines) <= budget {
            used += lines;
            picked.push((path.clone(), lines));
        }
    }
    Ok(picked)
}

/// The lines of `bytes`: each line feed ends one, and text after the last
/// line feed is one more.
pub(super) fn line_count(bytes: &[u8]) -> usize {
    let feeds = bytes.iter().filter(|byte| **byte == b'\n').count();
    if bytes.last().is_some_and(|byte| *byte != b'\n') {
        feeds + 1
    } else {
        feeds
    }
}
