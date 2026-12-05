//! Overlap, rule ids and what a closed pass counts, on fixed inputs.

use crate::app::upkeep::Counts;
use crate::app::upkeep::rule::{Worded, counted, line, overlapping, rule_id, words};
use crate::format::index::{self, Index};
use std::collections::BTreeMap;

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
