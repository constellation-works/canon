//! The pure part of `baseline` (docs/design/check-script/2_design.md §5):
//! the admitted rule, whether a deviation allows it, the current counts by
//! rule and path, and the rewrite that only lowers, but for the admitted
//! rule.

use std::collections::BTreeMap;

use super::{Line, Removed};
use crate::app::check::Finding;
use crate::format::adopt::{live_rule, parse_citation};
use crate::format::baseline::{Entry, key};
use crate::format::config::Adopt;

/// The findings by rule (`STD-nn §Rn`) and path.
pub(super) type Counts = BTreeMap<(String, String), u64>;

/// The file's entries after a rewrite, and those it removed, each in the
/// file's order.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Rewritten {
    /// The entries kept, lowered or recorded.
    pub(super) lines: Vec<Line>,
    /// The entries at zero.
    pub(super) removed: Vec<Removed>,
}

/// `given` as the rule an entry names, `STD-nn §Rn`; `None` when it is not
/// a citation with no version.
pub(super) fn admitted(given: &str) -> Option<String> {
    parse_citation(given.trim())
        .filter(|cited| cited.version.is_none())
        .map(|cited| format!("{} §R{}", cited.id, cited.rule))
}

/// Whether an `[[adopt.deviation]]` of `adopt` covers `rule`, `STD-nn §Rn`.
///
/// A versioned citation covers that unversioned rule, except when `until`
/// (a format 2 lock's `[renumbering].until`) lists the standard and the
/// citation's version is at or below it: that citation names the retired
/// holder (docs/format.md §9.6). An unversioned citation covers the live
/// rule.
pub(super) fn deviated(adopt: &Adopt, rule: &str, until: &BTreeMap<String, u32>) -> bool {
    adopt
        .deviation
        .iter()
        .filter_map(|deviation| parse_citation(&deviation.rule))
        .filter_map(|cited| live_rule(&cited, until))
        .any(|live| live == rule)
}

/// How many findings each rule has in each path.
pub(super) fn counts(findings: &[Finding]) -> Counts {
    let mut counts = Counts::new();
    for finding in findings {
        let rule = format!("{} §R{}", finding.standard, finding.rule);
        *counts.entry((rule, finding.path.clone())).or_default() += 1;
    }
    counts
}

/// The entries of `earlier` rewritten against `counts`: each becomes the
/// lower of its count and the current one, and one at zero is removed. The
/// entries of `admit` instead become its current counts, a path with
/// findings and no entry included.
pub(super) fn rewrite(earlier: &[Entry], counts: &Counts, admit: Option<&str>) -> Rewritten {
    let mut rewritten = Rewritten::default();
    for entry in earlier {
        let was = entry.count.parse::<u64>().unwrap_or(u64::MAX);
        let now = counts
            .get(&(entry.rule.clone(), entry.path.clone()))
            .copied()
            .unwrap_or_default();
        let count = if admit == Some(entry.rule.as_str()) {
            now
        } else {
            was.min(now)
        };
        if count == 0 {
            rewritten.removed.push(Removed {
                rule: entry.rule.clone(),
                path: entry.path.clone(),
                was,
            });
        } else {
            rewritten.lines.push(Line {
                rule: entry.rule.clone(),
                path: entry.path.clone(),
                count,
                was: Some(was),
            });
        }
    }
    if let Some(admit) = admit {
        for ((rule, path), count) in counts {
            let listed = earlier
                .iter()
                .any(|entry| entry.rule == *rule && entry.path == *path);
            if rule == admit && !listed {
                rewritten.lines.push(Line {
                    rule: rule.clone(),
                    path: path.clone(),
                    count: *count,
                    was: None,
                });
            }
        }
    }
    rewritten
        .lines
        .sort_by(|left, right| key(&left.rule, &left.path).cmp(&key(&right.rule, &right.path)));
    rewritten
        .removed
        .sort_by(|left, right| key(&left.rule, &left.path).cmp(&key(&right.rule, &right.path)));
    rewritten
}

/// The entries `lines` hold, as the file's text renders them.
pub(super) fn entries(lines: &[Line]) -> Vec<Entry> {
    lines
        .iter()
        .map(|line| Entry {
            line: 0,
            rule: line.rule.clone(),
            count: line.count.to_string(),
            path: line.path.clone(),
        })
        .collect()
}
