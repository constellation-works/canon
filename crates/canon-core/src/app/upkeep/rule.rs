//! What `upkeep` decides from what it read (design §8.2): which pairs of
//! live rules overlap in wording, which rule a command names, and what a
//! closed pass counts and the line it writes. Pure.

use super::Counts;
use crate::format::cite;
use crate::format::index::{Check, Index, State};
use std::collections::{BTreeMap, BTreeSet};

/// The share of words two rules hold in common, out of every word either
/// holds, at which they overlap: `25 / 100`, set from a run over the
/// constellation canon, whose pairs at or past it each read as one
/// principle stated twice.
pub(crate) const OVERLAP: (u32, u32) = (25, 100);

/// The fewest words two rules must share to overlap: two short rules that
/// share a word or two pass [`OVERLAP`] on noise.
pub(crate) const SHARED_LEAST: u32 = 3;

/// Words that carry no subject: the requirement keywords and the commonest
/// function words. Without them, `MUST`, `the` and `and` decide the measure.
const STOP: &[&str] = &[
    "all", "also", "and", "any", "are", "been", "being", "but", "can", "does", "done", "each",
    "every", "for", "from", "has", "have", "here", "how", "into", "its", "may", "must", "nor",
    "not", "only", "onto", "other", "out", "over", "own", "per", "required", "shall", "should",
    "such", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this",
    "those", "under", "upon", "via", "was", "were", "what", "when", "where", "which", "who",
    "with",
];

/// One live rule, as the overlap measure reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Worded {
    /// `STD-nn`.
    pub(crate) standard: String,
    /// The rule number.
    pub(crate) number: u32,
    /// The bullet's text.
    pub(crate) text: String,
}

/// Two rules whose wording overlaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Overlap {
    /// The first rule, `(STD-nn, n)`, in canon order.
    pub(crate) first: (String, u32),
    /// The second rule.
    pub(crate) second: (String, u32),
    /// Words both hold.
    pub(crate) shared: u32,
    /// Words either holds.
    pub(crate) union: u32,
}

/// The words of a rule's text the measure compares: lower-cased, with code
/// spans, citations and markup dropped, and words of two letters or fewer
/// and [`STOP`] words left out.
pub(crate) fn words(text: &str) -> BTreeSet<String> {
    let mut plain = String::with_capacity(text.len());
    let mut in_code = false;
    for character in text.chars() {
        if character == '`' {
            in_code = !in_code;
            plain.push(' ');
        } else if in_code {
            continue;
        } else if character.is_ascii_alphanumeric() || character == '\'' || character == '-' {
            plain.push(character.to_ascii_lowercase());
        } else {
            plain.push(' ');
        }
    }
    plain
        .split_whitespace()
        .map(|word| word.trim_matches(|edge: char| edge == '\'' || edge == '-'))
        .filter(|word| word.chars().count() > 2)
        .filter(|word| !STOP.contains(word))
        .filter(|word| !cites(word))
        .map(str::to_owned)
        .collect()
}

/// Every pair of `rules` that shares [`SHARED_LEAST`] words at least, and
/// whose shared words reach [`OVERLAP`] of the words either holds, most
/// overlapping first, then in canon order.
pub(crate) fn overlapping(rules: &[Worded]) -> Vec<Overlap> {
    let worded: Vec<BTreeSet<String>> = rules.iter().map(|rule| words(&rule.text)).collect();
    let (part, whole) = OVERLAP;
    let mut found = Vec::new();
    for (index, first) in worded.iter().enumerate() {
        for (offset, second) in worded.iter().enumerate().skip(index + 1) {
            let union = first.union(second).count();
            if union == 0 {
                continue;
            }
            let shared = first.intersection(second).count();
            let shared = u32::try_from(shared).unwrap_or(u32::MAX);
            let union = u32::try_from(union).unwrap_or(u32::MAX);
            let past = u64::from(shared) * u64::from(whole) >= u64::from(union) * u64::from(part);
            if shared >= SHARED_LEAST && past {
                found.push(Overlap {
                    first: (rules[index].standard.clone(), rules[index].number),
                    second: (rules[offset].standard.clone(), rules[offset].number),
                    shared,
                    union,
                });
            }
        }
    }
    found.sort_by(|left, right| {
        let left_score = u64::from(left.shared) * u64::from(right.union);
        let right_score = u64::from(right.shared) * u64::from(left.union);
        right_score.cmp(&left_score)
    });
    found
}

/// Whether `word` is what is left of a citation once markup is dropped:
/// `std-07`, `r12`.
fn cites(word: &str) -> bool {
    let digits = |rest: &str| !rest.is_empty() && rest.chars().all(|digit| digit.is_ascii_digit());
    word.strip_prefix("std-").is_some_and(digits) || word.strip_prefix('r').is_some_and(digits)
}

/// The rule `text` names, `STD-nn §Rn`, read ignoring case, the `§`
/// optional and the id read as two digits at least: `std-7 r4` is
/// `(STD-07, 4)`. `None` when it names no rule.
pub(crate) fn rule_id(text: &str) -> Option<(String, u32)> {
    let text = text.trim();
    let split = text.find(|mark: char| mark.is_whitespace() || mark == '§')?;
    let (id, rest) = text.split_at(split);
    let id = cite::standard_id(id)?;
    let rest = rest.trim_start().trim_start_matches('§').trim_start();
    let digits = rest.strip_prefix(['R', 'r'])?;
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    (number > 0).then_some((id, number))
}

/// What changed in the rules between `then`, each standard's index at the
/// last pass, and `now`, leaving `changes` to the caller. A rule retired
/// since counts as `merged` when it records `merged_into` and as `retired`
/// otherwise; a rule absent then, added and retired since, counts too. A
/// `review` rule then that is `portable` or `local` now is `gated`; a rule
/// added since with a gate is not, since no pass gated it. A rule whose
/// `kept` differs from then is `kept`.
pub(crate) fn counted(then: &BTreeMap<String, Index>, now: &BTreeMap<String, Index>) -> Counts {
    let mut counts = Counts::default();
    for (id, rules) in now {
        let before = then.get(id);
        for (number, entry) in rules {
            let was = before.and_then(|rules| rules.get(number));
            let live_then = was.is_none_or(|was| was.state == State::Live);
            if entry.state == State::Retired && live_then {
                if entry.merged_into.is_some() {
                    counts.merged += 1;
                } else {
                    counts.retired += 1;
                }
            }
            let gated_now = matches!(entry.check, Check::Portable | Check::Local);
            if gated_now && was.is_some_and(|was| was.check == Check::Review) {
                counts.gated += 1;
            }
            if entry.kept.is_some() && was.and_then(|was| was.kept.as_ref()) != entry.kept.as_ref()
            {
                counts.kept += 1;
            }
        }
    }
    counts
}

/// The `UPKEEP.md` line of a pass closed on `date`:
/// `- 2026-12-05 · 23 changes · retired 2 · merged 1 · gated 3 · kept 4`.
pub(crate) fn line(date: &str, counts: &Counts) -> String {
    format!(
        "- {date} · {} changes · retired {} · merged {} · gated {} · kept {}",
        counts.changes, counts.retired, counts.merged, counts.gated, counts.kept
    )
}
