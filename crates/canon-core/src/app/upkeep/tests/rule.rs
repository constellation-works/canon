//! Overlap, rule ids and what a closed pass counts, on fixed inputs.
//!
//! STD-04 R23: pure overlap thresholds, signal ages and counts impractical as history fixtures.

use std::collections::{BTreeMap, BTreeSet};

use crate::app::upkeep::rule::{
    Filed, Held, Item, Overlap, Ruled, Signal, Via, Worded, co_cited, contested, counted, day,
    line, missed, overlapping, recent, reclosed, rule_id, still_kept, unproven, unused, words,
};
use crate::app::upkeep::{Counts, RuleRef};
use crate::format::index::{self, Check, Index, Origin};

/// Noon UTC on 2026-12-05, in seconds since the epoch.
const DEC_5: i64 = 1_796_472_000;

/// One day.
const DAY: i64 = 86_400;

fn worded(standard: &str, number: u32, text: &str) -> Worded {
    Worded {
        standard: standard.to_owned(),
        number,
        text: text.to_owned(),
    }
}

fn indexes(pairs: &[(&str, &str)]) -> BTreeMap<String, Index> {
    pairs
        .iter()
        .map(|(id, text)| ((*id).to_owned(), index::parse(text).unwrap()))
        .collect()
}

#[test]
fn words_drop_keywords_code_citations_and_short_words() {
    let found = words("*Line width.* A line MUST NOT pass `max_width`; see STD-12 §R5 and R13.");
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(found, ["line", "pass", "see", "width"]);
}

#[test]
fn two_rules_overlap_at_a_quarter_of_their_words_and_not_below() {
    let rules = [
        worded(
            "STD-09",
            12,
            "Every relative link, heading anchor and image path in the README MUST resolve, and CI MUST check it.",
        ),
        worded(
            "STD-09",
            17,
            "Every relative link and heading anchor in a document MUST resolve, and CI MUST check it.",
        ),
        worded(
            "STD-03",
            3,
            "Code that holds more than one lock at a time MUST acquire the locks in one documented order.",
        ),
    ];
    let found = overlapping(&rules);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].first, ("STD-09".to_owned(), 12));
    assert_eq!(found[0].second, ("STD-09".to_owned(), 17));
    assert!(found[0].shared * 4 >= found[0].union);
    let quarter = [
        worded(
            "STD-01",
            1,
            "alpha bravo charlie delta juliet kilo lima mike",
        ),
        worded(
            "STD-01",
            2,
            "alpha bravo echo foxtrot golf november oscar papa",
        ),
        worded(
            "STD-01",
            3,
            "alpha bravo charlie delta hotel india quebec romeo",
        ),
        worded("STD-02", 1, "tango uniform"),
        worded("STD-02", 2, "tango uniform victor"),
    ];
    let pairs: Vec<(u32, u32)> = overlapping(&quarter)
        .iter()
        .map(|pair| (pair.first.1, pair.second.1))
        .collect();
    assert_eq!(
        pairs,
        [(1, 3)],
        "2/14 of the words is below a quarter, 4/12 past it, and 2/3 shares too few"
    );
}

#[test]
fn a_rule_is_named_with_or_without_its_section_sign() {
    assert_eq!(rule_id("STD-07 §R4"), Some(("STD-07".to_owned(), 4)));
    assert_eq!(rule_id("std-7 r4"), Some(("STD-07".to_owned(), 4)));
    assert_eq!(rule_id(" STD-12§R13 "), Some(("STD-12".to_owned(), 13)));
    for text in [
        "STD-07",
        "STD-07 §R",
        "STD-07 §R0",
        "STD-07 §4",
        "R4",
        "STD-07 §R4x",
    ] {
        assert_eq!(rule_id(text), None, "{text}");
    }
}

#[test]
fn a_closed_pass_counts_retired_merged_gated_and_kept_since_the_last() {
    let then = indexes(&[(
        "STD-01",
        r#"
[R1]
state = "live"
added = "unknown"
origin = "unrecorded"
check = "review"

[R2]
state = "live"
added = "unknown"
origin = "unrecorded"
check = "review"

[R3]
state = "live"
added = "unknown"
origin = "unrecorded"
check = "review"

[R4]
state = "retired"
added = "unknown"
retired = { version = 1, date = "2026-01-01" }
origin = "unrecorded"
check = "review"
"#,
    )]);
    let now = indexes(&[(
        "STD-01",
        r#"
[R1]
state = "retired"
added = "unknown"
retired = { version = 2, date = "2026-12-05" }
origin = "unrecorded"
check = "review"

[R2]
state = "retired"
added = "unknown"
retired = { version = 2, date = "2026-12-05" }
merged_into = "R3"
origin = "unrecorded"
check = "review"

[R3]
state = "live"
added = "unknown"
origin = "unrecorded"
check = "local"
kept = { date = "2026-12-05", reason = "still argued" }

[R4]
state = "retired"
added = "unknown"
retired = { version = 1, date = "2026-01-01" }
origin = "unrecorded"
check = "review"

[R5]
state = "live"
added = { version = 2, date = "2026-12-05" }
origin = "incident"
check = "portable"
script = "checks/x.sh"
"#,
    )]);
    let counts = counted(&then, &now);
    assert_eq!(
        counts,
        Counts {
            changes: 0,
            retired: 1,
            merged: 1,
            gated: 1,
            kept: 1,
        }
    );
    assert_eq!(counted(&now, &now), Counts::default());
}

#[test]
fn a_close_not_yet_committed_is_replaced_and_any_other_change_refused() {
    let closing = "- 2026-12-05 · 1 changes · retired 0 · merged 0 · gated 0 · kept 0";
    let committed =
        "# Upkeep passes\n\n- 2026-11-01 · 2 changes · retired 0 · merged 0 · gated 0 · kept 0\n";
    let closed = format!("{committed}{closing}\n");
    assert_eq!(
        reclosed(Some(committed), Some(committed)),
        Some(Some(committed.to_owned()))
    );
    assert_eq!(reclosed(None, None), Some(None));
    assert_eq!(
        reclosed(Some(committed), Some(&closed)),
        Some(Some(committed.to_owned())),
        "one closing line added: closed again from HEAD's text"
    );
    let fresh = format!("# Upkeep passes\n\n{closing}\n");
    assert_eq!(reclosed(None, Some(&fresh)), Some(None));
    let edited = format!("{committed}a note\n");
    assert_eq!(reclosed(Some(committed), Some(&edited)), None);
    let twice = format!("{closed}{closing}\n");
    assert_eq!(reclosed(Some(committed), Some(&twice)), None);
    assert_eq!(reclosed(Some(committed), Some("# Upkeep passes\n")), None);
    for other in [
        "- the note says 3 changes · retired none · kept all",
        "- 2026-12-05 · 1 changes · retired 0 · merged 0 · gated 0 · kept 0 (checked)",
        "- 2026-12-05 · 01 changes · retired 0 · merged 0 · gated 0 · kept 0",
        "- today · 1 changes · retired 0 · merged 0 · gated 0 · kept 0",
    ] {
        let hand_written = format!("{committed}{other}\n");
        assert_eq!(
            reclosed(Some(committed), Some(&hand_written)),
            None,
            "{other}"
        );
    }
}

#[test]
fn the_closing_line_gives_the_date_and_each_count() {
    let counts = Counts {
        changes: 23,
        retired: 2,
        merged: 1,
        gated: 3,
        kept: 4,
    };
    assert_eq!(
        line("2026-12-05", &counts),
        "- 2026-12-05 · 23 changes · retired 2 · merged 1 · gated 3 · kept 4"
    );
}

fn ruled(number: u32, check: Check, origin: Origin, kept: Option<&str>) -> Ruled {
    Ruled {
        reference: RuleRef {
            standard: "STD-01".to_owned(),
            number,
            check,
            origin,
        },
        kept: kept.map(str::to_owned),
    }
}

fn signal(number: u32, via: Via, time: Option<i64>) -> Signal {
    Signal {
        rule: ("STD-01".to_owned(), number),
        via,
        time,
    }
}

fn item(number: u32, kind: Filed, held: Held, time: i64) -> Item {
    Item {
        rule: ("STD-01".to_owned(), number),
        kind,
        held,
        time,
    }
}

fn numbers(found: &[RuleRef]) -> Vec<u32> {
    found.iter().map(|rule| rule.number).collect()
}

#[test]
fn a_day_is_the_utc_date_of_a_time() {
    assert_eq!(day(0), "1970-01-01");
    assert_eq!(day(DEC_5), "2026-12-05");
    assert_eq!(day(951_782_400), "2000-02-29");
    assert_eq!(day(-1), "1969-12-31");
}

#[test]
fn a_tree_citation_or_deviation_always_counts_and_a_message_only_after_the_pass() {
    let pass = Some(DEC_5);
    assert!(recent(&signal(1, Via::Tree, Some(0)), pass));
    assert!(recent(&signal(1, Via::Deviation, None), pass));
    assert!(recent(&signal(1, Via::Message, Some(DEC_5 + 1)), pass));
    assert!(!recent(&signal(1, Via::Message, Some(DEC_5)), pass));
    assert!(!recent(&signal(1, Via::Inbox, None), pass));
    assert!(recent(&signal(1, Via::Inbox, Some(0)), None));
}

#[test]
fn a_kept_rule_stays_skipped_while_every_signal_is_older_than_its_day() {
    let old = signal(1, Via::Tree, Some(DEC_5 - DAY));
    let undated = signal(1, Via::Deviation, None);
    let same_day = signal(1, Via::Message, Some(DEC_5));
    let new = signal(1, Via::Message, Some(DEC_5 + DAY));
    assert!(still_kept("2026-12-05", &[&old, &undated]));
    assert!(
        !still_kept("2026-12-05", &[&old, &same_day]),
        "older than, not on"
    );
    assert!(!still_kept("2026-12-05", &[&old, &new]));
}

#[test]
fn unused_is_a_review_rule_with_no_signal_since_the_pass_and_never_a_gated_one() {
    let rules = [
        ruled(1, Check::Review, Origin::Direction, None),
        ruled(2, Check::Review, Origin::Direction, None),
        ruled(3, Check::Portable, Origin::Direction, None),
        ruled(4, Check::Local, Origin::Direction, None),
        ruled(5, Check::Review, Origin::Direction, Some("2026-12-05")),
        ruled(6, Check::Review, Origin::Direction, Some("2026-12-05")),
        ruled(7, Check::Review, Origin::Direction, None),
    ];
    let signals = [
        signal(2, Via::Tree, Some(0)),
        signal(6, Via::Message, Some(0)),
        signal(6, Via::Inbox, Some(DEC_5 + DAY)),
        signal(7, Via::Message, Some(DEC_5 - DAY)),
    ];
    let found = unused(&rules, &signals, Some(DEC_5));
    assert_eq!(
        numbers(&found),
        [1, 7],
        "5 is kept; 6 has a new signal; 7's is old"
    );
    assert_eq!(numbers(&unused(&rules, &signals, None)), [1]);
}

#[test]
fn unproven_is_a_seeded_or_unrecorded_rule_with_no_signal_ever() {
    let rules = [
        ruled(1, Check::Review, Origin::Seeded, None),
        ruled(2, Check::Portable, Origin::Unrecorded, None),
        ruled(3, Check::Review, Origin::Seeded, None),
        ruled(4, Check::Review, Origin::Incident, None),
    ];
    let signals = [signal(3, Via::Message, Some(0))];
    assert_eq!(numbers(&unproven(&rules, &signals)), [1, 2]);
}

#[test]
fn contested_is_two_deviating_adopters_or_two_open_gaps() {
    let rules = [
        ruled(1, Check::Review, Origin::Direction, None),
        ruled(2, Check::Review, Origin::Direction, None),
        ruled(3, Check::Review, Origin::Direction, None),
        ruled(4, Check::Review, Origin::Direction, None),
    ];
    let mut deviations = BTreeMap::new();
    let adopters = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    deviations.insert(("STD-01".to_owned(), 1), adopters(&["orbit", "scribe"]));
    deviations.insert(("STD-01".to_owned(), 2), adopters(&["orbit"]));
    let items = [
        item(3, Filed::Gap, Held::Open, 0),
        item(3, Filed::Gap, Held::Open, 0),
        item(4, Filed::Gap, Held::Open, 0),
        item(4, Filed::Gap, Held::Closed, 0),
        item(4, Filed::Miss, Held::Open, 0),
    ];
    assert_eq!(
        numbers(&contested(&rules, &deviations, &items, &[])),
        [1, 3]
    );
}

#[test]
fn missed_is_a_review_rule_with_a_miss_since_the_pass_not_rejected() {
    let rules = [
        ruled(1, Check::Review, Origin::Direction, None),
        ruled(2, Check::Review, Origin::Direction, None),
        ruled(3, Check::Local, Origin::Direction, None),
        ruled(4, Check::Review, Origin::Direction, None),
    ];
    let items = [
        item(1, Filed::Miss, Held::Closed, DEC_5 + 1),
        item(2, Filed::Miss, Held::Rejected, DEC_5 + 1),
        item(3, Filed::Miss, Held::Open, DEC_5 + 1),
        item(4, Filed::Miss, Held::Open, DEC_5 - 1),
    ];
    assert_eq!(numbers(&missed(&rules, &items, &[], Some(DEC_5))), [1]);
    assert_eq!(numbers(&missed(&rules, &items, &[], None)), [1, 4]);
}

#[test]
fn rules_cited_together_in_half_the_messages_and_three_at_least_are_co_cited() {
    let rule = |number: u32| ("STD-01".to_owned(), number);
    let messages = vec![
        vec![rule(1), rule(2)],
        vec![rule(1), rule(2)],
        vec![rule(1), rule(2), rule(3)],
        vec![rule(1)],
        vec![rule(3), rule(4)],
        vec![rule(3), rule(4)],
    ];
    let found = co_cited(&messages);
    assert_eq!(
        found,
        [Overlap {
            first: rule(1),
            second: rule(2),
            shared: 3,
            union: 4
        }],
        "3 and 4 share two messages only"
    );
}
