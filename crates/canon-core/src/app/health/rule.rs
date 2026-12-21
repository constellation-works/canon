//! Pure counts of the `health` readings (design §10) from what `read.rs`
//! read: no I/O, so each is checked on fixed inputs.

use canon_store::contract::{Item, Kind, RuleRef, State as Stored};
use std::collections::{BTreeMap, BTreeSet};
use time::{Date, Duration, OffsetDateTime, UtcOffset};

use super::{
    Answered, ByRule, Changes, Checks, Corrections, Count, Filed, Foresight, Gates, Month, Pass,
    Repo,
};
use crate::format::adopt::parse_citation;
use crate::format::config::{Adopt, Budget};
use crate::format::date::is_date;
use crate::format::foresight::Answers;
use crate::format::index::{Check, Index, Origin, Stamp, State};

/// The weeks the corrections reading covers, the current one included.
pub(crate) const WEEKS: i64 = 12;

/// Every origin, in the format's order.
const ORIGINS: [Origin; 5] = [
    Origin::Incident,
    Origin::Direction,
    Origin::Foresight,
    Origin::Seeded,
    Origin::Unrecorded,
];

/// The months `rule_changes` zero-fills, the current one included: older
/// and later months are listed only when they hold an event, so a date
/// far from today keeps its count without a run of empty months.
pub(crate) const FILLED: u32 = 120;

/// A rule's normative change: `(STD-nn, n, version)`.
pub(crate) type Change = (String, u32, u32);

/// The waits of one kind's applied items, as they are counted.
#[derive(Debug, Default)]
struct Waits {
    /// Days from filing to the version's date, each zero or more.
    days: Vec<i64>,
    /// Items whose version has no date.
    undated: u32,
    /// Items whose version is dated before they were filed.
    early: u32,
}

/// Each standard's live and retired rules against its budget line.
pub(crate) fn counts(
    facts: &BTreeMap<String, Index>,
    budget: &BTreeMap<String, Budget>,
) -> Vec<Count> {
    facts
        .iter()
        .map(|(id, index)| Count {
            id: id.clone(),
            live: tally(index, |entry| entry.state == State::Live),
            retired: tally(index, |entry| entry.state == State::Retired),
            budget: budget.get(id).map(|line| line.rules),
        })
        .collect()
}

/// What enforces each standard's live rules.
pub(crate) fn checks(facts: &BTreeMap<String, Index>) -> Vec<Checks> {
    facts
        .iter()
        .map(|(id, index)| {
            let mut found = Checks {
                id: id.clone(),
                ..Checks::default()
            };
            for entry in index.values().filter(|entry| entry.state == State::Live) {
                match (entry.check, entry.partial) {
                    (Check::Portable, _) => found.portable += 1,
                    (Check::Local, false) => found.local += 1,
                    (Check::Local, true) => found.partial += 1,
                    (Check::Review, _) => found.review += 1,
                }
            }
            found
        })
        .collect()
}

/// The live rules of every standard by origin, in the format's order.
pub(crate) fn origins(facts: &BTreeMap<String, Index>) -> Vec<(&'static str, u32)> {
    ORIGINS
        .into_iter()
        .map(|origin| {
            let count = facts
                .values()
                .map(|index| {
                    tally(index, |entry| {
                        entry.state == State::Live && entry.origin == origin
                    })
                })
                .sum();
            (origin.name(), count)
        })
        .collect()
}

/// What enforces the live rules of the standards `adopt` adopts, by its
/// own gates; a gate key naming no live rule of the canon is stale.
pub(crate) fn gates(facts: &BTreeMap<String, Index>, adopt: &Adopt) -> Gates {
    let keyed: BTreeSet<(String, u32)> = adopt
        .gates
        .keys()
        .filter_map(|key| parse_citation(key.trim()))
        .map(|cited| (cited.id, cited.rule))
        .collect();
    let mut found = Gates::default();
    for id in &adopt.standards {
        let Some(index) = facts.get(id) else {
            continue;
        };
        for (number, entry) in index.iter().filter(|(_, entry)| entry.state == State::Live) {
            let gated = keyed.contains(&(id.clone(), *number));
            match (entry.check, gated, entry.partial) {
                (Check::Portable, _, _) => found.portable += 1,
                (Check::Review, _, _) => found.review += 1,
                (Check::Local, false, _) => found.ungated += 1,
                (Check::Local, true, false) => found.gated += 1,
                (Check::Local, true, true) => found.partial += 1,
            }
        }
    }
    found.stale = adopt
        .gates
        .keys()
        .filter(|key| {
            !parse_citation(key.trim()).is_some_and(|cited| {
                facts
                    .get(&cited.id)
                    .and_then(|index| index.get(&cited.rule))
                    .is_some_and(|entry| entry.state == State::Live)
            })
        })
        .cloned()
        .collect();
    found
}

/// The ISO week `time` falls in, in UTC: `2026-W49`.
pub(crate) fn week(time: OffsetDateTime) -> String {
    let (year, week, _) = time.to_offset(UtcOffset::UTC).to_iso_week_date();
    format!("{year}-W{week:02}")
}

/// The corrections among `items`, per repository: every one in `total`,
/// and those filed in each of the [`WEEKS`] weeks through `now`.
pub(crate) fn corrections(items: &[Item], now: OffsetDateTime) -> Corrections {
    let weeks: Vec<String> = (0..WEEKS)
        .rev()
        .map(|back| week(now - Duration::weeks(back)))
        .collect();
    let mut repos: BTreeMap<Option<String>, Repo> = BTreeMap::new();
    for item in items.iter().filter(|item| item.kind == Kind::Correction) {
        let repo = item.repo.as_ref().map(ToString::to_string);
        let row = repos.entry(repo.clone()).or_insert_with(|| Repo {
            repo,
            total: 0,
            weeks: vec![0; weeks.len()],
        });
        row.total += 1;
        let filed = week(item.filed);
        if let Some(at) = weeks.iter().position(|label| *label == filed) {
            row.weeks[at] += 1;
        }
    }
    Corrections {
        weeks,
        repos: repos.into_values().collect(),
    }
}

/// The rule an item names, as a row label: `STD-nn §Rn`, `STD-nn new` or
/// `new`.
fn label(rule: &RuleRef) -> String {
    match rule {
        RuleRef::Rule { pin, rule } => format!("{} §R{rule}", pin.id),
        RuleRef::NewIn(pin) => format!("{} new", pin.id),
        RuleRef::New => "new".to_owned(),
    }
}

/// The gaps and misses among `items` by rule and state, and for each kind
/// the days from filing to the date of the version that answered an
/// applied item, from `dated`, each standard's versions by `(STD-nn, v)`.
pub(crate) fn by_rule(items: &[Item], dated: &BTreeMap<(String, u32), Date>) -> ByRule {
    let mut rows: BTreeMap<(String, &'static str), Filed> = BTreeMap::new();
    let mut waits: BTreeMap<&'static str, Waits> = BTreeMap::new();
    for item in items {
        let kind = match item.kind {
            Kind::Gap => "gap",
            Kind::Miss => "miss",
            Kind::Correction => continue,
        };
        let rule = label(&item.rule);
        let row = rows.entry((rule.clone(), kind)).or_insert_with(|| Filed {
            rule,
            kind,
            ..Filed::default()
        });
        match &item.state {
            Stored::Open => row.open += 1,
            Stored::Drafted => row.drafted += 1,
            Stored::Applied(pin) => {
                row.applied += 1;
                let wait = waits.entry(kind).or_default();
                match dated.get(&(pin.id.to_string(), pin.version)) {
                    Some(date) => {
                        let filed = item.filed.to_offset(UtcOffset::UTC).date();
                        let days = (*date - filed).whole_days();
                        if days < 0 {
                            wait.early += 1;
                        } else {
                            wait.days.push(days);
                        }
                    }
                    None => wait.undated += 1,
                }
            }
            Stored::Rejected(_) => row.rejected += 1,
            Stored::Covered(_) => row.covered += 1,
        }
    }
    let answered = ["gap", "miss"]
        .into_iter()
        .map(|kind| {
            let Waits {
                mut days,
                undated,
                early,
            } = waits.remove(kind).unwrap_or_default();
            days.sort_unstable();
            Answered {
                kind,
                answered: u32::try_from(days.len()).unwrap_or(u32::MAX),
                undated,
                early,
                median_days: median(&days),
                max_days: days.last().copied(),
            }
        })
        .collect();
    ByRule {
        rules: rows.into_values().collect(),
        answered,
    }
}

/// The median of sorted `days`: the lower middle of an even count.
fn median(days: &[i64]) -> Option<i64> {
    if days.is_empty() {
        return None;
    }
    days.get((days.len() - 1) / 2).copied()
}

/// The rule changes per month through `today`: added, merged and retired
/// from the rules at the commit, `now`, and each normative change once
/// from `changed`, every `(rule, version)` the history recorded with its
/// date. Every month holding an event is listed, and the months from the
/// earliest event, or [`FILLED`] months back if that is later, through
/// `today` are zero-filled. A date that
/// is not a calendar `YYYY-MM-DD` counts in `undated`, never in a month:
/// the history is not linted, so any text can stand there.
pub(crate) fn changes(
    now: &BTreeMap<String, Index>,
    changed: &BTreeMap<Change, String>,
    today: Date,
) -> Changes {
    let mut months: BTreeMap<(i32, u8), Month> = BTreeMap::new();
    let mut unknown_added = 0;
    let mut undated = 0;
    let mut bump = |date: &str, field: fn(&mut Month) -> &mut u32| match day(date) {
        Some(date) => {
            let key = (date.year(), u8::from(date.month()));
            *field(months.entry(key).or_default()) += 1;
        }
        None => undated += 1,
    };
    for index in now.values() {
        for entry in index.values() {
            match &entry.added {
                Stamp::Known(dated) => bump(&dated.date, |month| &mut month.added),
                Stamp::Unknown(_) => unknown_added += 1,
            }
            if let Some(retired) = &entry.retired {
                if entry.merged_into.is_some() {
                    bump(&retired.date, |month| &mut month.merged);
                } else {
                    bump(&retired.date, |month| &mut month.retired);
                }
            }
        }
    }
    for date in changed.values() {
        bump(date, |month| &mut month.changed);
    }
    let current = (today.year(), u8::from(today.month()));
    let Some(earliest) = months.keys().next().copied() else {
        return Changes {
            months: Vec::new(),
            unknown_added,
            undated,
        };
    };
    let start = earliest.max(back(current, FILLED - 1));
    let mut key = start;
    while key <= current {
        months.entry(key).or_default();
        key = if key.1 >= 12 {
            (key.0 + 1, 1)
        } else {
            (key.0, key.1 + 1)
        };
    }
    let filled = months
        .into_iter()
        .map(|((year, month), found)| Month {
            month: format!("{year:04}-{month:02}"),
            ..found
        })
        .collect();
    Changes {
        months: filled,
        unknown_added,
        undated,
    }
}

/// The month `count` months before `month`, `(year, month)`.
fn back(month: (i32, u8), count: u32) -> (i32, u8) {
    let index = i64::from(month.0) * 12 + i64::from(month.1) - 1 - i64::from(count);
    let year = i32::try_from(index.div_euclid(12)).unwrap_or(i32::MIN);
    let number = u8::try_from(index.rem_euclid(12) + 1).unwrap_or(1);
    (year, number)
}

/// `text` as a calendar date, `YYYY-MM-DD`; `None` for anything else.
pub(crate) fn day(text: &str) -> Option<Date> {
    if !is_date(text) {
        return None;
    }
    let year = text.get(..4)?.parse().ok()?;
    let month = time::Month::try_from(text.get(5..7)?.parse::<u8>().ok()?).ok()?;
    let date = text.get(8..)?.parse().ok()?;
    Date::from_calendar_date(year, month, date).ok()
}

/// The last closed pass in `UPKEEP.md`'s `text`: its last line
/// `- <date> · <n> changes · retired <n> · merged <n> · gated <n> · kept <n>`.
pub(crate) fn last_pass(text: &str) -> Option<Pass> {
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    let rest = line.trim().strip_prefix("- ")?;
    let mut parts = rest.split(" · ");
    let date = parts.next()?.to_owned();
    let changes = parts.next()?.strip_suffix(" changes")?.parse().ok()?;
    let mut field = |name: &str| -> Option<u32> {
        parts
            .next()?
            .strip_prefix(name)?
            .strip_prefix(' ')?
            .parse()
            .ok()
    };
    let pass = Pass {
        date,
        changes,
        retired: field("retired")?,
        merged: field("merged")?,
        gated: field("gated")?,
        kept: field("kept")?,
    };
    parts.next().is_none().then_some(pass)
}

/// The shipped questions in `listed` order against `answers`.
pub(crate) fn foresight(listed: &[String], answers: &Answers) -> Foresight {
    let unanswered: Vec<String> = listed
        .iter()
        .filter(|id| !answers.contains_key(*id))
        .cloned()
        .collect();
    let questions = u32::try_from(listed.len()).unwrap_or(u32::MAX);
    let open = u32::try_from(unanswered.len()).unwrap_or(u32::MAX);
    Foresight {
        questions,
        answered: questions - open,
        unanswered,
    }
}

/// The entries of `index` that `keep` selects.
fn tally(index: &Index, keep: impl Fn(&crate::format::index::Entry) -> bool) -> u32 {
    u32::try_from(index.values().filter(|entry| keep(entry)).count()).unwrap_or(u32::MAX)
}
