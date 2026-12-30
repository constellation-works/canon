//! The ratchet: an entry new or higher than at the base is refused unless
//! the pin of its standard moved. And for `--by-rule`: the finding line's
//! grammar, the counts per rule and the bounded list.
//! STD-04 R23: pure grammar, tally saturation, and ratchet cases impractical via fixtures.

use std::collections::BTreeSet;

use crate::app::check::rule::{
    bounded, cannot_run, finding, findings, ratchet, refused_run, tally,
};
use crate::app::check::{Finding, Raised, Rule};
use crate::format::baseline::Entry;

/// The largest `u64`, as a decimal count.
const MAX: &str = "18446744073709551615";

/// One past the largest `u64`, as a decimal count.
const PAST_MAX: &str = "18446744073709551616";

/// Two past the largest `u64`, as a decimal count.
const PAST_MAX_TWO: &str = "18446744073709551617";

/// A baseline entry.
fn entry(rule: &str, count: &str, path: &str) -> Entry {
    Entry {
        line: 1,
        rule: rule.to_owned(),
        count: count.to_owned(),
        path: path.to_owned(),
    }
}

/// An entry new or higher than at the base.
fn raised(rule: &str, path: &str, count: &str, was: Option<&str>) -> Raised {
    Raised {
        rule: rule.to_owned(),
        path: path.to_owned(),
        count: count.to_owned(),
        was: was.map(ToOwned::to_owned),
    }
}

/// A finding of `STD-12 §R<rule>` in `path`.
fn found(rule: u32, path: &str) -> Finding {
    Finding {
        standard: "STD-12".to_owned(),
        rule,
        path: path.to_owned(),
        line: None,
        message: "long".to_owned(),
    }
}

#[test]
fn an_entry_lowered_kept_or_removed_passes() {
    let base = [
        entry("STD-12 §R1", "2", "a.rs"),
        entry("STD-12 §R1", "1", "b.rs"),
    ];
    let current = [entry("STD-12 §R1", "1", "a.rs")];

    assert_eq!(ratchet(&current, &base, |_| false), (vec![], vec![]));
    assert_eq!(ratchet(&base, &base, |_| false), (vec![], vec![]));
}

#[test]
fn a_new_or_higher_entry_is_refused_while_its_pin_is_unchanged() {
    let base = [entry("STD-12 §R1", "2", "a.rs")];
    let current = [
        entry("STD-12 §R1", "3", "a.rs"),
        entry("STD-02 §R5", "1", "b.rs"),
    ];

    let (refused, admitted) = ratchet(&current, &base, |_| false);

    assert_eq!(
        refused,
        [
            raised("STD-02 §R5", "b.rs", "1", None),
            raised("STD-12 §R1", "a.rs", "3", Some("2")),
        ]
    );
    assert!(admitted.is_empty());
}

#[test]
fn a_moved_pin_admits_only_its_own_standards_entries() {
    let current = [
        entry("STD-12 §R1", "3", "a.rs"),
        entry("STD-02 §R5", "1", "b.rs"),
    ];

    let (refused, admitted) = ratchet(&current, &[], |standard| standard == "STD-12");

    assert_eq!(refused, [raised("STD-02 §R5", "b.rs", "1", None)]);
    assert_eq!(admitted, [raised("STD-12 §R1", "a.rs", "3", None)]);
}

#[test]
fn a_raise_across_the_u64_boundary_is_refused_while_its_pin_is_unchanged() {
    for (was, now) in [(MAX, PAST_MAX), (PAST_MAX, PAST_MAX_TWO)] {
        let base = [entry("STD-12 §R1", was, "a.rs")];
        let current = [entry("STD-12 §R1", now, "a.rs")];
        let (refused, admitted) = ratchet(&current, &base, |_| false);
        assert_eq!(
            refused,
            [raised("STD-12 §R1", "a.rs", now, Some(was))],
            "{was} -> {now}"
        );
        assert!(admitted.is_empty(), "{was} -> {now}");
    }
}

#[test]
fn an_equal_or_lowered_count_across_the_u64_boundary_passes() {
    for (was, now) in [
        (MAX, MAX),
        (PAST_MAX, PAST_MAX),
        (PAST_MAX_TWO, PAST_MAX),
        (PAST_MAX, MAX),
    ] {
        let base = [entry("STD-12 §R1", was, "a.rs")];
        let current = [entry("STD-12 §R1", now, "a.rs")];
        assert_eq!(
            ratchet(&current, &base, |_| false),
            (vec![], vec![]),
            "{was} -> {now}"
        );
    }
}

#[test]
fn a_moved_pin_admits_a_raise_across_the_u64_boundary() {
    let base = [entry("STD-12 §R1", MAX, "a.rs")];
    let current = [entry("STD-12 §R1", PAST_MAX, "a.rs")];
    let (refused, admitted) = ratchet(&current, &base, |_| true);
    assert!(refused.is_empty());
    assert_eq!(
        admitted,
        [raised("STD-12 §R1", "a.rs", PAST_MAX, Some(MAX))]
    );
}

#[test]
fn a_finding_line_has_a_rule_a_path_an_optional_line_and_a_message() {
    assert_eq!(
        finding("STD-12 §R13 crates/a/src/b.rs:42: name is too long"),
        Some(Finding {
            standard: "STD-12".to_owned(),
            rule: 13,
            path: "crates/a/src/b.rs".to_owned(),
            line: Some(42),
            message: "name is too long".to_owned(),
        })
    );
    let bare = finding("STD-11 §R4 AGENTS.md: missing").expect("a finding without a line");
    assert_eq!((bare.path.as_str(), bare.line), ("AGENTS.md", None));
    let silent = finding("STD-11 §R4 AGENTS.md").expect("a finding without a reason");
    assert_eq!(
        (silent.path.as_str(), silent.message.as_str()),
        ("AGENTS.md", "")
    );
}

#[test]
fn a_path_with_a_colon_keeps_it_unless_digits_follow() {
    let kept = finding("STD-12 §R1 a:b/c.rs: x").expect("a finding");
    assert_eq!((kept.path.as_str(), kept.line), ("a:b/c.rs", None));
    let split = finding("STD-12 §R1 a:b/c.rs:7: x").expect("a finding");
    assert_eq!((split.path.as_str(), split.line), ("a:b/c.rs", Some(7)));
}

#[test]
fn a_script_check_sh_could_not_run_is_read_beside_its_findings() {
    let beside = [
        "STD-12 §R13 a.rs: long".to_owned(),
        "canon check: cannot run scripts/b.sh (exit 2)".to_owned(),
    ];
    assert_eq!(
        cannot_run(&beside),
        Some("scripts/b.sh (exit 2)".to_owned())
    );
    assert_eq!(cannot_run(&beside[..1]), None);
    assert!(!refused_run(&beside));
    assert_eq!(
        cannot_run(&["canon check: cannot run: canon.baseline is not a regular file".to_owned()]),
        Some("canon.baseline is not a regular file".to_owned())
    );
    assert!(refused_run(&[
        "canon check: FAIL: vendored files do not match".to_owned()
    ]));
}

#[test]
fn a_line_that_is_not_a_finding_is_not_read_as_one() {
    for line in [
        "",
        "canon check: FAIL: STD-12 §R13 a.rs: 2 findings, canon.baseline allows 1",
        "canon check: OK (docs/standards intact, block present, checks clean)",
        "STD-12 §R0 a.rs: x",
        "STD-12 §R01 a.rs: x",
        "STD-1 §R1 a.rs: x",
        "STD-12@3 §R1 a.rs: x",
        "STD-12 §Rx a.rs: x",
        "STD-12 §R13",
        " STD-12 §R13 a.rs: x",
    ] {
        assert_eq!(finding(line), None, "{line:?}");
    }
}

#[test]
fn findings_come_back_in_rule_path_and_line_order() {
    let lines: Vec<String> = [
        "STD-12 §R13 b.rs:2: x",
        "STD-12 §R13 a.rs:9: x",
        "STD-12 §R13 a.rs:10: x",
        "STD-02 §R5 z.rs: x",
        "STD-100 §R1 z.rs: x",
        "note",
    ]
    .map(ToOwned::to_owned)
    .into();
    let order: Vec<(String, u32, String, Option<u32>)> = findings(&lines)
        .into_iter()
        .map(|one| (one.standard, one.rule, one.path, one.line))
        .collect();
    assert_eq!(
        order,
        [
            ("STD-02".to_owned(), 5, "z.rs".to_owned(), None),
            ("STD-12".to_owned(), 13, "a.rs".to_owned(), Some(9)),
            ("STD-12".to_owned(), 13, "a.rs".to_owned(), Some(10)),
            ("STD-12".to_owned(), 13, "b.rs".to_owned(), Some(2)),
            ("STD-100".to_owned(), 1, "z.rs".to_owned(), None),
        ]
    );
}

#[test]
fn a_rule_with_a_script_and_no_finding_is_a_row_of_zero() {
    let scripted = [("STD-12".to_owned(), vec![1, 13])];
    let rows = tally(&[found(13, "a.rs")], &scripted, &[], &BTreeSet::new());
    assert_eq!(
        rows,
        [
            Rule {
                standard: "STD-12".to_owned(),
                number: 1,
                findings: 0,
                files: 0,
                baseline: 0
            },
            Rule {
                standard: "STD-12".to_owned(),
                number: 13,
                findings: 1,
                files: 1,
                baseline: 0
            },
        ]
    );
}

#[test]
fn findings_and_files_count_apart_and_the_baseline_sums_over_paths() {
    let baseline = [
        entry("STD-12 §R13", "4", "a.rs"),
        entry("STD-12 §R13", "2", "b.rs"),
        entry("STD-12 §R1", "9", "c.rs"),
    ];
    let found = [found(13, "a.rs"), found(13, "a.rs"), found(13, "b.rs")];
    let rows = tally(&found, &[], &baseline, &BTreeSet::new());
    assert_eq!(
        rows,
        [Rule {
            standard: "STD-12".to_owned(),
            number: 13,
            findings: 3,
            files: 2,
            baseline: 6
        }]
    );
}

#[test]
fn a_rule_without_a_script_or_a_finding_is_not_a_row_even_with_a_baseline() {
    let baseline = [entry("STD-12 §R1", "9", "c.rs")];
    assert_eq!(tally(&[], &[], &baseline, &BTreeSet::new()), []);
}

#[test]
fn a_baseline_count_past_the_integers_saturates() {
    let baseline = [
        entry("STD-12 §R13", "99999999999999999999999", "a.rs"),
        entry("STD-12 §R13", "5", "b.rs"),
    ];
    let scripted = [("STD-12".to_owned(), vec![13])];
    let rows = tally(&[], &scripted, &baseline, &BTreeSet::new());
    assert_eq!(rows.first().map(|row| row.baseline), Some(u64::MAX));
}

#[test]
fn standards_narrow_the_rows() {
    let mut other = found(5, "a.rs");
    other.standard = "STD-02".to_owned();
    let scripted = [
        ("STD-02".to_owned(), vec![5]),
        ("STD-12".to_owned(), vec![13]),
    ];
    let wanted = BTreeSet::from(["STD-02".to_owned()]);
    let rows = tally(&[found(13, "a.rs"), other], &scripted, &[], &wanted);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows.first().map(|row| row.standard.as_str()),
        Some("STD-02")
    );
}

#[test]
fn the_list_is_cut_at_the_bound_and_says_so() {
    let all: Vec<Finding> = (1..=5).map(|rule| found(rule, "a.rs")).collect();
    let (listed, total, cut) = bounded(all.clone(), &BTreeSet::new(), 3);
    assert_eq!((listed.len(), total, cut), (3, 5, true));
    let (listed, total, cut) = bounded(all, &BTreeSet::new(), 5);
    assert_eq!((listed.len(), total, cut), (5, 5, false));
}

#[test]
fn the_list_holds_only_the_standards_asked_for() {
    let mut other = found(5, "a.rs");
    other.standard = "STD-02".to_owned();
    let wanted = BTreeSet::from(["STD-02".to_owned()]);
    let (listed, total, cut) = bounded(vec![found(13, "a.rs"), other], &wanted, 10);
    assert_eq!((listed.len(), total, cut), (1, 1, false));
}
