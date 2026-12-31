//! The pure parts of `check`: the ratchet for `--base`
//! (docs/design/check-script/2_design.md §5, "The ratchet"), and for
//! `--by-rule` (§4) the finding line's grammar, the counts per rule and the
//! bounded list.

use std::collections::{BTreeMap, BTreeSet};

use super::{Finding, Raised, Rule};
use crate::format::adopt::parse_citation;
use crate::format::baseline::{Entry, key};

/// The prefix of the line `check.sh` prints for a script it could not run.
const CANNOT_RUN: &str = "canon check: cannot run";

/// The prefix of the line `check.sh` prints when it refuses the run itself.
const REFUSED: &str = "canon check: FAIL: ";

/// The rows being counted, by standard (in [`order`]) and rule.
type Rows = BTreeMap<((usize, String), u32), Row>;

/// What one rule's findings amount to while they are counted.
#[derive(Default)]
struct Row {
    findings: usize,
    paths: BTreeSet<String>,
}

/// The entries of `current` that are new or higher than in `base`, split
/// into those refused and those admitted because `moved` says the pinned
/// tree of their standard differs from the base's, each in the file's
/// order.
pub(super) fn ratchet(
    current: &[Entry],
    base: &[Entry],
    moved: impl Fn(&str) -> bool,
) -> (Vec<Raised>, Vec<Raised>) {
    let earlier: BTreeMap<(&str, &str), &str> = base
        .iter()
        .map(|entry| {
            (
                (entry.rule.as_str(), entry.path.as_str()),
                entry.count.as_str(),
            )
        })
        .collect();
    let mut refused = Vec::new();
    let mut admitted = Vec::new();
    for entry in current {
        let was = earlier
            .get(&(entry.rule.as_str(), entry.path.as_str()))
            .copied();
        if was.is_some_and(|was| !is_raised(&entry.count, was)) {
            continue;
        }
        let standard = parse_citation(&entry.rule).map_or_else(String::new, |cited| cited.id);
        let raised = Raised {
            rule: entry.rule.clone(),
            path: entry.path.clone(),
            count: entry.count.clone(),
            was: was.map(ToOwned::to_owned),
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

/// Whether the decimal count `now` is higher than `was`, compared exactly
/// however many digits either holds: by length, then digit by digit, after
/// dropping any leading zeros. The counts [`crate::format::baseline`]
/// accepts have none, but a count built by a caller may.
fn is_raised(now: &str, was: &str) -> bool {
    let now = now.trim_start_matches('0');
    let was = was.trim_start_matches('0');
    now.len() > was.len() || (now.len() == was.len() && now > was)
}

/// The finding `line` prints, when it is one: `STD-nn §Rn <path>[:<line>]:
/// <what>` (docs/format.md §5), the grammar the generated `check.sh`
/// counts. Any other line, such as its own `canon check:` notices, is not.
pub(super) fn finding(line: &str) -> Option<Finding> {
    let (standard, after) = line.split_once(" §R")?;
    let digits = after
        .find(|char: char| !char.is_ascii_digit())
        .unwrap_or(after.len());
    let (number, rest) = after.split_at(digits);
    let place = rest.strip_prefix(' ')?;
    let cited = parse_citation(&format!("{standard} §R{number}"))?;
    if cited.version.is_some() {
        return None;
    }
    let (place, message) = place.split_once(": ").unwrap_or((place, ""));
    let (path, at) = match place.rsplit_once(':') {
        Some((path, tail))
            if !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            (path, tail.parse().ok())
        }
        _ => (place, None),
    };
    Some(Finding {
        standard: cited.id,
        rule: cited.rule,
        path: path.to_owned(),
        line: at,
        message: message.to_owned(),
    })
}

/// Every finding in the script's stdout `lines`, by standard, rule, path,
/// line and message. Callers pass stdout only; stderr lines are never
/// findings.
pub(super) fn findings(lines: &[String]) -> Vec<Finding> {
    let mut found: Vec<Finding> = lines.iter().filter_map(|line| finding(line)).collect();
    found.sort_by(|left, right| {
        (
            order(&left.standard),
            left.rule,
            &left.path,
            left.line,
            &left.message,
        )
            .cmp(&(
                order(&right.standard),
                right.rule,
                &right.path,
                right.line,
                &right.message,
            ))
    });
    found
}

/// Why `check.sh` says a script could not run on `line`, if it is a cannot-run
/// marker.
pub(super) fn cannot_run_line(line: &str) -> Option<String> {
    line.strip_prefix(CANNOT_RUN)
        .map(|rest| rest.trim_start_matches(':').trim().to_owned())
}

/// Whether `line` is a `check.sh` refusal (`canon check: FAIL:`).
pub(super) fn is_refused_line(line: &str) -> bool {
    line.starts_with(REFUSED)
}

/// Why `check.sh` says a script could not run, from its first such line:
/// the script's name and the reason, as the line gives them.
pub(super) fn cannot_run(lines: &[String]) -> Option<String> {
    lines.iter().find_map(|line| cannot_run_line(line))
}

/// Whether `check.sh` refused the run before any script ran, as it does for
/// a vendored file changed by hand: each such refusal prints a `FAIL` line.
pub(super) fn refused_run(lines: &[String]) -> bool {
    lines.iter().any(|line| is_refused_line(line))
}

/// A standard id as a sort key: `STD-9` before `STD-10`.
fn order(id: &str) -> (usize, &str) {
    (id.len(), id)
}

/// The counts of each rule of `scripted` (the rules with a script, by
/// standard) and each rule with a finding, with the baseline's total for it.
/// `wanted` narrows the rows to those standards when it is not empty.
pub(super) fn tally(
    found: &[Finding],
    scripted: &[(String, Vec<u32>)],
    baseline: &[Entry],
    wanted: &BTreeSet<String>,
) -> Vec<Rule> {
    let kept = |standard: &str| wanted.is_empty() || wanted.contains(standard);
    let mut rows: Rows = BTreeMap::new();
    for (standard, numbers) in scripted.iter().filter(|(standard, _)| kept(standard)) {
        for number in numbers {
            row(&mut rows, standard, *number);
        }
    }
    for one in found.iter().filter(|one| kept(&one.standard)) {
        let counted = row(&mut rows, &one.standard, one.rule);
        counted.findings += 1;
        counted.paths.insert(one.path.clone());
    }
    let mut totals: BTreeMap<(String, u32), u64> = BTreeMap::new();
    for entry in baseline {
        if let Some(cited) = parse_citation(&entry.rule) {
            let count = entry.count.parse::<u64>().unwrap_or(u64::MAX);
            let total = totals.entry((cited.id, cited.rule)).or_default();
            *total = total.saturating_add(count);
        }
    }
    rows.into_iter()
        .map(|(((_, standard), number), counted)| {
            let baseline = totals
                .get(&(standard.clone(), number))
                .copied()
                .unwrap_or_default();
            Rule {
                standard,
                number,
                findings: counted.findings,
                files: counted.paths.len(),
                baseline,
            }
        })
        .collect()
}

/// The row of `standard`'s rule `number`, added empty when it is new.
fn row<'rows>(rows: &'rows mut Rows, standard: &str, number: u32) -> &'rows mut Row {
    rows.entry(((standard.len(), standard.to_owned()), number))
        .or_default()
}

/// The findings of the standards in `wanted` (all when it is empty), at
/// most `limit` of them, with how many there are and whether the list is
/// cut.
pub(super) fn bounded(
    found: Vec<Finding>,
    wanted: &BTreeSet<String>,
    limit: usize,
) -> (Vec<Finding>, usize, bool) {
    let mut found: Vec<Finding> = found
        .into_iter()
        .filter(|one| wanted.is_empty() || wanted.contains(&one.standard))
        .collect();
    let total = found.len();
    found.truncate(limit);
    (found, total, total > limit)
}
