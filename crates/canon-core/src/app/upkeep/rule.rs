//! What `upkeep` decides from what it read (design §8.2): which pairs of
//! live rules overlap in wording or are cited together, which signals count
//! since the last pass and which keep a rule skipped, which rule a command
//! names, and what a closed pass counts and the line it writes. Pure.

use std::collections::{BTreeMap, BTreeSet};

use super::{Counts, RuleRef};
use crate::format::index::{Check, Index, Origin, State};
use crate::format::{cite, date};

/// The first line of a new `UPKEEP.md`.
pub(crate) const HEADING: &str = "# Upkeep passes";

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

/// A rule's key, `(STD-nn, n)`.
pub(crate) type Key = (String, u32);

/// Two rules whose wording overlaps, or that commit messages cite together.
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

/// Evidence that a rule was used (design §8.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Signal {
    /// `(STD-nn, n)`.
    pub(crate) rule: (String, u32),
    /// Where it came from.
    pub(crate) via: Via,
    /// When it was made, in seconds since the epoch: a message's or an
    /// item's own time, a tree citation's file's last change, a
    /// deviation's first commit. `None` when it cannot be dated.
    pub(crate) time: Option<i64>,
}

/// Where a signal came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    /// A citation in an adopter's tree at its ref: current use, counted
    /// whenever present.
    Tree,
    /// A citation in a commit message: counted when made after the last
    /// pass.
    Message,
    /// An inbox item naming the rule: counted when filed after the last
    /// pass.
    Inbox,
    /// A declared deviation: counted while declared.
    Deviation,
}

/// The kind of an inbox item, as upkeep's kinds read it; a correction
/// counts only as a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filed {
    /// No rule covers a case, or a rule proved wrong.
    Gap,
    /// A rule was violated unpointed.
    Miss,
    /// The owner said something about the rule.
    Correction,
}

/// Where an inbox item stands, as the kinds read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// `open` or `drafted`.
    Open,
    /// `applied` or `covered`.
    Closed,
    /// `rejected`.
    Rejected,
}

/// An inbox item naming a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    /// `(STD-nn, n)`.
    pub(crate) rule: (String, u32),
    /// Its kind.
    pub(crate) kind: Filed,
    /// Where it stands.
    pub(crate) held: Held,
    /// When it was filed, in seconds since the epoch.
    pub(crate) time: i64,
}

/// A live rule as the kinds read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ruled {
    /// The rule.
    pub(crate) reference: RuleRef,
    /// The day it was last kept, `YYYY-MM-DD`.
    pub(crate) kept: Option<String>,
}

impl Ruled {
    /// `(STD-nn, n)`.
    pub(crate) fn key(&self) -> (String, u32) {
        (self.reference.standard.clone(), self.reference.number)
    }

    /// Whether a pass skips it: kept, with no signal naming it made since.
    pub(crate) fn skipped(&self, signals: &[Signal]) -> bool {
        let key = self.key();
        let naming: Vec<&Signal> = signals.iter().filter(|signal| signal.rule == key).collect();
        self.kept
            .as_deref()
            .is_some_and(|kept| still_kept(kept, &naming))
    }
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

/// The `UPKEEP.md` text a close appends to, given the file at `HEAD` and
/// in the working tree: the working text when the two agree, the
/// committed text when the working one only adds one line that is, whole,
/// in the form [`line`] writes (a close not yet committed, which a new
/// close replaces), else `None`.
pub(crate) fn reclosed(committed: Option<&str>, working: Option<&str>) -> Option<Option<String>> {
    if committed == working {
        return Some(working.map(str::to_owned));
    }
    let working = working?;
    let added = match committed {
        None => working.strip_prefix(HEADING)?.strip_prefix("\n\n")?,
        Some(text) if text.is_empty() || text.ends_with('\n') => working.strip_prefix(text)?,
        Some(text) => working.strip_prefix(text)?.strip_prefix('\n')?,
    };
    closing(added.strip_suffix('\n')?).then(|| committed.map(str::to_owned))
}

/// Whether `text` is exactly a line [`line`] writes: its date and counts,
/// read back and written again, give `text`.
fn closing(text: &str) -> bool {
    let read = || {
        let mut parts = text.strip_prefix("- ")?.split(" · ");
        let date = parts.next().filter(|date| date::is_date(date))?;
        let changes = parts.next()?.strip_suffix(" changes")?.parse().ok()?;
        let mut count = |name: &str| parts.next()?.strip_prefix(name)?.parse().ok();
        let counts = Counts {
            changes,
            retired: count("retired ")?,
            merged: count("merged ")?,
            gated: count("gated ")?,
            kept: count("kept ")?,
        };
        Some((date, counts))
    };
    read().is_some_and(|(date, counts)| line(date, &counts) == text)
}

/// The `UPKEEP.md` line of a pass closed on `date`:
/// `- 2026-12-05 · 23 changes · retired 2 · merged 1 · gated 3 · kept 4`.
pub(crate) fn line(date: &str, counts: &Counts) -> String {
    format!(
        "- {date} · {} changes · retired {} · merged {} · gated {} · kept {}",
        counts.changes, counts.retired, counts.merged, counts.gated, counts.kept
    )
}

/// Whether `signal` counts as use since the last pass, made at `since`
/// (`None`: no pass yet, so everything counts).
pub(crate) fn recent(signal: &Signal, since: Option<i64>) -> bool {
    match signal.via {
        Via::Tree | Via::Deviation => true,
        Via::Message | Via::Inbox => match (since, signal.time) {
            (None, _) => true,
            (Some(pass), Some(time)) => time > pass,
            (Some(_), None) => false,
        },
    }
}

/// Whether a rule kept on `kept` (`YYYY-MM-DD`) is still skipped: every
/// signal naming it is older than that day, or cannot be dated.
pub(crate) fn still_kept(kept: &str, signals: &[&Signal]) -> bool {
    signals
        .iter()
        .all(|signal| signal.time.is_none_or(|time| day(time).as_str() < kept))
}

/// The UTC day `time` (seconds since the epoch) falls on, `YYYY-MM-DD`.
pub(crate) fn day(time: i64) -> String {
    let days = time.div_euclid(86_400);
    // Civil from days (Hinnant): the proleptic Gregorian calendar.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let date = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{date:02}")
}

/// The pairs of rules cited together in at least half the commit messages
/// citing either, with at least [`SHARED_LEAST`] such messages: each
/// message given as the rules it cites, each pair's `shared` the messages
/// citing both and its `union` those citing either.
pub(crate) fn co_cited(messages: &[Vec<Key>]) -> Vec<Overlap> {
    let mut alone: BTreeMap<Key, u32> = BTreeMap::new();
    let mut together: BTreeMap<(Key, Key), u32> = BTreeMap::new();
    for cited in messages {
        let rules: BTreeSet<&Key> = cited.iter().collect();
        for rule in &rules {
            *alone.entry((*rule).clone()).or_default() += 1;
        }
        for (index, first) in rules.iter().enumerate() {
            for second in rules.iter().skip(index + 1) {
                *together
                    .entry(((*first).clone(), (*second).clone()))
                    .or_default() += 1;
            }
        }
    }
    together
        .into_iter()
        .filter_map(|((first, second), both)| {
            let either = alone.get(&first)? + alone.get(&second)? - both;
            (both >= SHARED_LEAST && both * 2 >= either).then_some(Overlap {
                first,
                second,
                shared: both,
                union: either,
            })
        })
        .collect()
}

/// `review` rules with no signal since the last pass, made at `since`.
pub(crate) fn unused(rules: &[Ruled], signals: &[Signal], since: Option<i64>) -> Vec<RuleRef> {
    rules
        .iter()
        .filter(|rule| rule.reference.check == Check::Review)
        .filter(|rule| {
            let key = rule.key();
            !signals
                .iter()
                .any(|signal| signal.rule == key && recent(signal, since))
        })
        .filter(|rule| !rule.skipped(signals))
        .map(|rule| rule.reference.clone())
        .collect()
}

/// `seeded` or `unrecorded` rules with no signal ever.
pub(crate) fn unproven(rules: &[Ruled], signals: &[Signal]) -> Vec<RuleRef> {
    rules
        .iter()
        .filter(|rule| matches!(rule.reference.origin, Origin::Seeded | Origin::Unrecorded))
        .filter(|rule| {
            let key = rule.key();
            !signals.iter().any(|signal| signal.rule == key)
        })
        .filter(|rule| !rule.skipped(signals))
        .map(|rule| rule.reference.clone())
        .collect()
}

/// Rules with deviations in two or more adopters, at any version, or two
/// or more gaps that are `open` or `drafted`; `deviations` gives each
/// rule's adopters.
pub(crate) fn contested(
    rules: &[Ruled],
    deviations: &BTreeMap<(String, u32), BTreeSet<String>>,
    items: &[Item],
    signals: &[Signal],
) -> Vec<RuleRef> {
    rules
        .iter()
        .filter(|rule| {
            let key = rule.key();
            let adopters = deviations.get(&key).map_or(0, BTreeSet::len);
            let gaps = items
                .iter()
                .filter(|item| {
                    item.rule == key && item.kind == Filed::Gap && item.held == Held::Open
                })
                .count();
            adopters >= 2 || gaps >= 2
        })
        .filter(|rule| !rule.skipped(signals))
        .map(|rule| rule.reference.clone())
        .collect()
}

/// `review` rules with one or more misses filed since the last pass, made
/// at `since`, in any state but `rejected`.
pub(crate) fn missed(
    rules: &[Ruled],
    items: &[Item],
    signals: &[Signal],
    since: Option<i64>,
) -> Vec<RuleRef> {
    rules
        .iter()
        .filter(|rule| rule.reference.check == Check::Review)
        .filter(|rule| {
            let key = rule.key();
            items.iter().any(|item| {
                item.rule == key
                    && item.kind == Filed::Miss
                    && item.held != Held::Rejected
                    && since.is_none_or(|pass| item.time > pass)
            })
        })
        .filter(|rule| !rule.skipped(signals))
        .map(|rule| rule.reference.clone())
        .collect()
}
