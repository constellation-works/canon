//! The pure part of `check --base` (docs/design/check-script/2_design.md §5,
//! "The ratchet"): which baseline entries are new or higher than at the base
//! commit, and which of those a moved pin admits.

use super::Raised;
use crate::format::adopt::parse_citation;
use crate::format::baseline::{Entry, key};
use std::collections::BTreeMap;

/// The entries of `current` that are new or higher than in `base`, split
/// into those refused and those admitted because `moved` says the pinned
/// tree of their standard differs from the base's, each in the file's
/// order.
pub(super) fn ratchet(
    current: &[Entry],
    base: &[Entry],
    moved: impl Fn(&str) -> bool,
) -> (Vec<Raised>, Vec<Raised>) {
    let earlier: BTreeMap<(&str, &str), u64> = base
        .iter()
        .map(|entry| ((entry.rule.as_str(), entry.path.as_str()), count(entry)))
        .collect();
    let mut refused = Vec::new();
    let mut admitted = Vec::new();
    for entry in current {
        let now = count(entry);
        let was = earlier
            .get(&(entry.rule.as_str(), entry.path.as_str()))
            .copied();
        if was.is_some_and(|was| now <= was) {
            continue;
        }
        let standard = parse_citation(&entry.rule).map_or_else(String::new, |cited| cited.id);
        let raised = Raised {
            rule: entry.rule.clone(),
            path: entry.path.clone(),
            count: now,
            was,
        };
        if moved(&standard) {
            admitted.push(raised);
        } else {
            refused.push(raised);
        }
    }
    for list in [&mut refused, &mut admitted] {
        list.sort_by(|left, right| key(&left.rule, &left.path).cmp(&key(&right.rule, &right.path)));
    }
    (refused, admitted)
}

/// An entry's count; one past `u64` reads as the largest.
fn count(entry: &Entry) -> u64 {
    entry.count.parse().unwrap_or(u64::MAX)
}
