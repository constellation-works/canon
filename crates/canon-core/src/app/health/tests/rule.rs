//! The health counts on fixed inputs: the corrections window, the rows and
//! waits by rule, the months of rule changes, the pass line and the gates.

use crate::app::health::rule::{by_rule, changes, corrections, gates, last_pass, week};
use crate::format::config::Adopt;
use crate::format::index::{self, Index};
use canon_store::contract::{Item, ItemId, Kind, Line, Pin, State, Text};
use std::collections::BTreeMap;
use time::{Date, Duration, Month, OffsetDateTime};

/// Noon UTC on Saturday 2026-12-05, in seconds since the epoch.
const DEC_5: i64 = 1_796_472_000;

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(seconds).unwrap()
}

fn item(kind: Kind, rule: &str, repo: Option<&str>, state: State, filed: OffsetDateTime) -> Item {
    Item {
        id: ItemId::FIRST,
        canon: Line::new("canon", "c").unwrap(),
        kind,
        rule: rule.parse().unwrap(),
        repo: repo.map(|repo| Line::new("repo", repo).unwrap()),
        at: None,
        text: Text::new("text", String::from("t")).unwrap(),
        said: None,
        draft: None,
        state,
        filed,
        updated: filed,
    }
}

fn applied(pin: &str) -> State {
    State::Applied(pin.parse::<Pin>().unwrap())
}

fn day(year: i32, month: Month, day: u8) -> Date {
    Date::from_calendar_date(year, month, day).unwrap()
}

fn indexes(text: &str) -> BTreeMap<String, Index> {
    BTreeMap::from([(String::from("STD-01"), index::parse(text).unwrap())])
}

#[test]
fn a_week_is_the_iso_week_in_utc() {
    assert_eq!(week(at(DEC_5)), "2026-W49");
    assert_eq!(
        week(at(1_767_225_600)),
        "2026-W01",
        "2026-01-01 is in 2026's first ISO week"
    );
    assert_eq!(week(at(1_767_139_200)), "2026-W01", "so is 2025-12-31");
}

#[test]
fn corrections_count_every_state_by_repo_in_a_twelve_week_window_and_in_all() {
    let now = at(DEC_5);
    let old = now - Duration::weeks(20);
    let items = [
        item(Kind::Correction, "new", Some("b"), State::Open, now),
        item(
            Kind::Correction,
            "new",
            Some("b"),
            State::Rejected(Text::new("r", String::from("no")).unwrap()),
            now - Duration::weeks(11),
        ),
        item(Kind::Correction, "new", Some("b"), State::Open, old),
        item(Kind::Correction, "new", None, State::Drafted, now),
        item(Kind::Gap, "new", Some("b"), State::Open, now),
    ];

    let found = corrections(&items, now);

    assert_eq!(found.weeks.len(), 12);
    assert_eq!(found.weeks.first().unwrap(), "2026-W38");
    assert_eq!(found.weeks.last().unwrap(), "2026-W49");
    let rows: Vec<(Option<&str>, u32, Vec<u32>)> = found
        .repos
        .iter()
        .map(|repo| (repo.repo.as_deref(), repo.total, repo.weeks.clone()))
        .collect();
    let mut bravo = vec![0; 12];
    bravo[0] = 1;
    bravo[11] = 1;
    let mut none = vec![0; 12];
    none[11] = 1;
    assert_eq!(
        rows,
        [(None, 1, none), (Some("b"), 3, bravo)],
        "the old one counts in all only; the gap not at all"
    );
}

#[test]
fn by_rule_splits_states_and_times_applied_items_to_their_versions_date() {
    let filed = at(DEC_5);
    let items = [
        item(Kind::Gap, "STD-01@1 §R3", None, applied("STD-01@2"), filed),
        item(Kind::Gap, "STD-01@1 §R3", None, applied("STD-01@3"), filed),
        item(Kind::Gap, "STD-01@1 §R3", None, applied("STD-01@4"), filed),
        item(Kind::Gap, "STD-01@1 §R3", None, applied("STD-01@9"), filed),
        item(Kind::Gap, "STD-01@1 new", None, State::Open, filed),
        item(Kind::Miss, "new", None, State::Drafted, filed),
        item(Kind::Correction, "STD-01@1 §R3", None, State::Open, filed),
    ];
    let dated = BTreeMap::from([
        ((String::from("STD-01"), 2), day(2026, Month::December, 7)),
        ((String::from("STD-01"), 3), day(2026, Month::December, 15)),
        ((String::from("STD-01"), 4), day(2026, Month::December, 25)),
    ]);

    let found = by_rule(&items, &dated);

    let rows: Vec<(&str, &str, u32, u32, u32)> = found
        .rules
        .iter()
        .map(|row| {
            (
                row.rule.as_str(),
                row.kind,
                row.open,
                row.drafted,
                row.applied,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("STD-01 new", "gap", 1, 0, 0),
            ("STD-01 §R3", "gap", 0, 0, 4),
            ("new", "miss", 0, 1, 0),
        ],
        "corrections are not by rule"
    );
    let gap = &found.answered[0];
    assert_eq!(
        (
            gap.kind,
            gap.answered,
            gap.undated,
            gap.median_days,
            gap.max_days
        ),
        ("gap", 3, 1, Some(10), Some(20)),
        "2, 10 and 20 days; v9 has no date"
    );
    let miss = &found.answered[1];
    assert_eq!((miss.answered, miss.median_days), (0, None));
}

#[test]
fn the_median_of_an_even_count_is_the_lower_middle() {
    let filed = at(DEC_5);
    let items = [
        item(Kind::Miss, "new", None, applied("STD-01@2"), filed),
        item(Kind::Miss, "new", None, applied("STD-01@3"), filed),
    ];
    let dated = BTreeMap::from([
        ((String::from("STD-01"), 2), day(2026, Month::December, 6)),
        ((String::from("STD-01"), 3), day(2026, Month::December, 9)),
    ]);
    let miss = &by_rule(&items, &dated).answered[1];
    assert_eq!((miss.median_days, miss.max_days), (Some(1), Some(4)));
}

#[test]
fn changes_count_each_version_once_and_fill_the_months_through_today() {
    let facts = indexes(concat!(
        "[R1]\nstate = \"live\"\nadded = { version = 1, date = \"2025-11-02\" }\n",
        "origin = \"seeded\"\ncheck = \"review\"\n",
        "[R2]\nstate = \"retired\"\nadded = \"unknown\"\n",
        "retired = { version = 2, date = \"2026-01-20\" }\nmerged_into = \"R1\"\n",
        "origin = \"seeded\"\ncheck = \"review\"\n",
        "[R3]\nstate = \"retired\"\nadded = { version = 1, date = \"2025-11-02\" }\n",
        "retired = { version = 2, date = \"2026-01-20\" }\norigin = \"seeded\"\ncheck = \"review\"\n",
    ));
    let changed = BTreeMap::from([
        ((String::from("STD-01"), 1, 2), String::from("2025-12-01")),
        ((String::from("STD-01"), 1, 3), String::from("2025-12-30")),
    ]);

    let found = changes(&facts, &changed, day(2026, Month::February, 3));

    let months: Vec<(&str, u32, u32, u32, u32)> = found
        .months
        .iter()
        .map(|month| {
            (
                month.month.as_str(),
                month.added,
                month.changed,
                month.merged,
                month.retired,
            )
        })
        .collect();
    assert_eq!(
        months,
        [
            ("2025-11", 2, 0, 0, 0),
            ("2025-12", 0, 2, 0, 0),
            ("2026-01", 0, 0, 1, 1),
            ("2026-02", 0, 0, 0, 0),
        ]
    );
    assert_eq!(found.unknown_added, 1);
}

#[test]
fn the_last_pass_line_parses_and_anything_else_does_not() {
    let pass = last_pass(
        "# Upkeep passes\n\n- 2026-11-01 · 3 changes · retired 1 · merged 0 · gated 0 · kept 2\n\
         - 2026-12-01 · 4 changes · retired 1 · merged 2 · gated 3 · kept 0\n\n",
    )
    .unwrap();
    assert_eq!(
        (
            pass.date.as_str(),
            pass.changes,
            pass.retired,
            pass.merged,
            pass.gated,
            pass.kept
        ),
        ("2026-12-01", 4, 1, 2, 3, 0)
    );
    for bad in [
        "# Upkeep passes\n",
        "- 2026-12-01 · 4 changes · retired 1 · merged 2 · gated 3",
        "- 2026-12-01 · 4 changes · retired 1 · merged 2 · gated 3 · kept 0 · more 1",
        "- 2026-12-01 · x changes · retired 1 · merged 2 · gated 3 · kept 0",
    ] {
        assert!(last_pass(bad).is_none(), "{bad}");
    }
}

#[test]
fn an_adopters_gates_cover_its_local_rules_and_a_key_naming_no_live_rule_is_stale() {
    let facts = indexes(concat!(
        "[R1]\nstate = \"live\"\nadded = \"unknown\"\norigin = \"seeded\"\ncheck = \"local\"\n",
        "[R2]\nstate = \"live\"\nadded = \"unknown\"\norigin = \"seeded\"\ncheck = \"local\"\n",
        "partial = true\n",
        "[R3]\nstate = \"live\"\nadded = \"unknown\"\norigin = \"seeded\"\ncheck = \"local\"\n",
        "[R4]\nstate = \"retired\"\nadded = \"unknown\"\n",
        "retired = { version = 2, date = \"2026-01-20\" }\norigin = \"seeded\"\ncheck = \"local\"\n",
    ));
    let adopt: Adopt = toml::from_str(concat!(
        "canon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
        "[gates]\n\"STD-01 §R1\" = \"make a\"\n\"STD-01 §R2\" = \"make b\"\n",
        "\"STD-01 §R4\" = \"make c\"\n\"STD-02 §R1\" = \"make d\"\n",
    ))
    .unwrap();

    let found = gates(&facts, &adopt);

    assert_eq!((found.gated, found.partial, found.ungated), (1, 1, 1));
    assert_eq!(found.stale, ["STD-01 §R4", "STD-02 §R1"]);
}
