//! The four conditions under which a row holds
//! (docs/design/certification-ledger/2_design.md §3), the order of the due
//! files and the batch that fills the bounds.
//!
//! STD-04 R23: pure standing, order and batch-bound cases impractical as repository fixtures.

use std::collections::BTreeMap;

use crate::app::due::Reason;
use crate::app::due::rule::{Standing, fill, line_count, order, skipped, standing};
use crate::app::resolve::RuleSet;
use crate::format::ledger::{Outcome, Row};

const BLOB: &str = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";

/// A row for `src/a.rs` read at `version` with `outcome`.
fn row(version: &str, outcome: Outcome) -> Row {
    Row {
        line: 2,
        path: "src/a.rs".to_owned(),
        blob: BLOB.to_owned(),
        version: version.to_owned(),
        outcome,
        date: "2026-12-01".to_owned(),
        reader: "a-reader".to_owned(),
    }
}

/// A rule set at `version` of R2 (added at 1) and R5 (changed at `r5`).
fn set(version: u32, r5: u32) -> RuleSet {
    RuleSet {
        version,
        rules: vec![2, 5],
        lines: Vec::new(),
        touched: BTreeMap::from([(2, 1), (5, r5)]),
    }
}

#[test]
fn a_row_that_meets_all_four_conditions_holds() {
    let clean = row("3", Outcome::Clean);
    let open = row("3", Outcome::Open(vec!["R5".to_owned()]));

    assert_eq!(
        standing(Some(&clean), Some(BLOB), Some(&set(3, 3))),
        Standing::Clean
    );
    assert_eq!(
        standing(Some(&open), Some(BLOB), Some(&set(4, 2))),
        Standing::Open
    );
}

#[test]
fn a_changed_blob_makes_the_file_due_for_its_whole_rule_set() {
    let other = "0123456789abcdef0123456789abcdef01234567";

    for blob in [Some(other), None] {
        assert_eq!(
            standing(Some(&row("3", Outcome::Clean)), blob, Some(&set(3, 2))),
            Standing::Due {
                reason: Reason::Content,
                rules: vec![2, 5],
            }
        );
    }
}

#[test]
fn a_path_the_standard_no_longer_binds_has_no_standing() {
    assert_eq!(
        standing(Some(&row("3", Outcome::Clean)), Some(BLOB), None),
        Standing::Unbound
    );
}

#[test]
fn a_row_above_the_pin_makes_the_file_due_for_its_whole_rule_set() {
    for version in ["4", "99999999999"] {
        assert_eq!(
            standing(
                Some(&row(version, Outcome::Clean)),
                Some(BLOB),
                Some(&set(3, 2))
            ),
            Standing::Due {
                reason: Reason::Version,
                rules: vec![2, 5],
            }
        );
    }
}

#[test]
fn a_rule_added_or_changed_after_the_row_is_due_alone() {
    assert_eq!(
        standing(
            Some(&row("3", Outcome::Clean)),
            Some(BLOB),
            Some(&set(5, 4))
        ),
        Standing::Due {
            reason: Reason::Rules,
            rules: vec![5],
        }
    );
}

#[test]
fn a_rule_whose_added_is_unknown_never_makes_a_file_due() {
    // `RuleSet::touched` reads an unknown `added` as 0.
    assert_eq!(
        standing(
            Some(&row("1", Outcome::Clean)),
            Some(BLOB),
            Some(&set(5, 0))
        ),
        Standing::Clean
    );
}

#[test]
fn a_file_with_no_row_is_due_for_its_whole_rule_set() {
    assert_eq!(
        standing(None, None, Some(&set(3, 2))),
        Standing::Due {
            reason: Reason::NoRow,
            rules: vec![2, 5],
        }
    );
}

#[test]
fn the_coldest_file_leads_and_its_directory_follows_it() {
    let due = BTreeMap::from([
        ("b/new.rs".to_owned(), Some("2026-12-09".to_owned())),
        ("a/hot.rs".to_owned(), Some("2026-12-08".to_owned())),
        ("b/cold.rs".to_owned(), Some("2026-01-01".to_owned())),
        ("a/cold.rs".to_owned(), Some("2026-06-01".to_owned())),
        ("a/also.rs".to_owned(), Some("2026-06-01".to_owned())),
        ("uncommitted.rs".to_owned(), None),
    ]);

    assert_eq!(
        order(&due),
        [
            "b/cold.rs",
            "b/new.rs",
            "a/also.rs",
            "a/cold.rs",
            "a/hot.rs",
            "uncommitted.rs"
        ]
    );
}

#[test]
fn without_dates_the_order_is_by_path_with_a_directory_together() {
    let due = BTreeMap::from([
        ("z.rs".to_owned(), None),
        ("a/b.rs".to_owned(), None),
        ("a.rs".to_owned(), None),
    ]);

    assert_eq!(order(&due), ["a.rs", "z.rs", "a/b.rs"]);
}

#[test]
fn the_batch_keeps_to_both_bounds_and_passes_over_what_does_not_fit() {
    let ordered: Vec<String> = ["a", "b", "c", "d", "e"].map(str::to_owned).to_vec();
    let lines = BTreeMap::from([("a", 40), ("b", 80), ("c", 50), ("d", 5), ("e", 1)]);
    let count = |path: &str| Ok::<_, ()>(lines.get(path).copied());

    let by_lines = fill(&ordered, 6, 100, count).unwrap();
    let by_files = fill(&ordered, 2, 1000, count).unwrap();

    assert_eq!(
        by_lines,
        [
            ("a".to_owned(), 40),
            ("c".to_owned(), 50),
            ("d".to_owned(), 5),
            ("e".to_owned(), 1)
        ]
    );
    assert_eq!(by_files, [("a".to_owned(), 40), ("b".to_owned(), 80)]);
}

#[test]
fn a_file_longer_than_the_budget_is_returned_alone() {
    let ordered: Vec<String> = ["long", "short"].map(str::to_owned).to_vec();
    let lines = BTreeMap::from([("long", 2000), ("short", 10)]);

    let batch = fill(&ordered, 6, 1500, |path| {
        Ok::<_, ()>(lines.get(path).copied())
    })
    .unwrap();

    assert_eq!(batch, [("long".to_owned(), 2000)]);
}

#[test]
fn a_file_that_cannot_be_read_is_passed_over() {
    let ordered: Vec<String> = ["gone", "here"].map(str::to_owned).to_vec();

    let batch = fill(&ordered, 6, 1500, |path| {
        Ok::<_, ()>((path == "here").then_some(3))
    })
    .unwrap();

    assert_eq!(batch, [("here".to_owned(), 3)]);
}

#[test]
fn lines_are_counted_by_line_feeds_and_a_last_unended_line() {
    assert_eq!(line_count(b""), 0);
    assert_eq!(line_count(b"one\n"), 1);
    assert_eq!(line_count(b"one\ntwo"), 2);
}

#[test]
fn a_skip_glob_matches_by_the_format_grammar() {
    let skip = vec!["crates/store/**".to_owned()];

    assert!(skipped("crates/store/src/lib.rs", &skip));
    assert!(!skipped("crates/app/src/lib.rs", &skip));
}
