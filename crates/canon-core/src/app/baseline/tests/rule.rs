//! The admitted rule, the deviation it needs, the counts and the rewrite
//! that only lowers but for the admitted rule.
//! STD-04 R23: pure rewrite and counting rules tested without spawning check.sh.

use std::collections::BTreeMap;

use crate::app::baseline::rule::{Counts, admitted, counts, deviated, rewrite};
use crate::app::baseline::{Line, Removed};
use crate::app::check::Finding;
use crate::format::baseline::Entry;
use crate::format::config::{self, Adopt};

/// A baseline entry.
fn entry(rule: &str, count: &str, path: &str) -> Entry {
    Entry {
        line: 1,
        rule: rule.to_owned(),
        count: count.to_owned(),
        path: path.to_owned(),
    }
}

/// The current counts, from `(rule, path, count)`.
fn current(rows: &[(&str, &str, u64)]) -> Counts {
    rows.iter()
        .map(|(rule, path, count)| (((*rule).to_owned(), (*path).to_owned()), *count))
        .collect()
}

/// The `[adopt]` table of the declaration `text`.
fn adopt(text: &str) -> Adopt {
    config::read(text).unwrap().adopt.unwrap()
}

/// An entry after the rewrite.
fn line(rule: &str, path: &str, count: u64, was: Option<u64>) -> Line {
    Line {
        rule: rule.to_owned(),
        path: path.to_owned(),
        count,
        was,
    }
}

#[test]
fn an_admitted_rule_is_a_citation_with_no_version() {
    assert_eq!(admitted(" STD-12 §R13 "), Some("STD-12 §R13".to_owned()));
    assert_eq!(admitted("STD-12@3 §R13"), None);
    assert_eq!(admitted("STD-12 R13"), None);
    assert_eq!(admitted("R13"), None);
}

#[test]
fn a_deviation_at_any_version_allows_its_rule_and_no_other() {
    let declared = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-12\"]\n";
    let deviating = format!(
        "{declared}[[adopt.deviation]]\nrule = \"STD-12@9 §R13\"\ndecision = \"docs/d.md\"\n"
    );

    let none = BTreeMap::new();
    assert!(deviated(&adopt(&deviating), "STD-12 §R13", &none));
    assert!(!deviated(&adopt(&deviating), "STD-12 §R1", &none));
    assert!(!deviated(&adopt(declared), "STD-12 §R13", &none));
}

#[test]
fn a_deviation_at_or_below_until_does_not_cover_the_reissued_rule() {
    let until = BTreeMap::from([("STD-08".to_owned(), 4)]);
    let citing = |rule: &str| {
        adopt(&format!(
            "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-08\"]\n\
             [[adopt.deviation]]\nrule = \"{rule}\"\ndecision = \"docs/d.md\"\n"
        ))
    };

    assert!(!deviated(&citing("STD-08@4 §R1"), "STD-08 §R1", &until));
    assert!(!deviated(&citing("STD-08@2 §R1"), "STD-08 §R1", &until));
    assert!(deviated(&citing("STD-08@5 §R1"), "STD-08 §R1", &until));
    assert!(deviated(&citing("STD-08 §R1"), "STD-08 §R1", &until));
    assert!(deviated(&citing("STD-01@1 §R1"), "STD-01 §R1", &until));
    assert!(deviated(
        &citing("STD-08@4 §R1"),
        "STD-08 §R1",
        &BTreeMap::new()
    ));
}

#[test]
fn findings_are_counted_by_rule_and_path() {
    let found = |rule: u32, path: &str| Finding {
        standard: "STD-12".to_owned(),
        rule,
        path: path.to_owned(),
        line: Some(1),
        message: String::new(),
    };

    let counted = counts(&[found(1, "a.rs"), found(1, "a.rs"), found(2, "a.rs")]);

    assert_eq!(
        counted,
        current(&[("STD-12 §R1", "a.rs", 2), ("STD-12 §R2", "a.rs", 1)])
    );
}

#[test]
fn a_plain_rewrite_lowers_removes_at_zero_and_never_adds_or_raises() {
    let earlier = [
        entry("STD-12 §R1", "3", "a.rs"),
        entry("STD-12 §R1", "2", "b.rs"),
        entry("STD-12 §R13", "4", "c.rs"),
    ];
    let now = current(&[
        ("STD-12 §R1", "a.rs", 1),
        ("STD-12 §R1", "b.rs", 5),
        ("STD-12 §R1", "new.rs", 7),
    ]);

    let rewritten = rewrite(&earlier, &now, None);

    assert_eq!(
        rewritten.lines,
        [
            line("STD-12 §R1", "a.rs", 1, Some(3)),
            line("STD-12 §R1", "b.rs", 2, Some(2)),
        ]
    );
    assert_eq!(
        rewritten.removed,
        [Removed {
            rule: "STD-12 §R13".to_owned(),
            path: "c.rs".to_owned(),
            was: 4,
        }]
    );
}

#[test]
fn an_admitted_rule_takes_its_current_counts_and_the_others_only_lower() {
    let earlier = [
        entry("STD-12 §R13", "2", "a.rs"),
        entry("STD-12 §R13", "1", "gone.rs"),
        entry("STD-12 §R1", "1", "a.rs"),
    ];
    let now = current(&[
        ("STD-12 §R13", "a.rs", 5),
        ("STD-12 §R13", "new.rs", 3),
        ("STD-12 §R1", "a.rs", 4),
        ("STD-12 §R2", "a.rs", 9),
    ]);

    let rewritten = rewrite(&earlier, &now, Some("STD-12 §R13"));

    assert_eq!(
        rewritten.lines,
        [
            line("STD-12 §R1", "a.rs", 1, Some(1)),
            line("STD-12 §R13", "a.rs", 5, Some(2)),
            line("STD-12 §R13", "new.rs", 3, None),
        ]
    );
    assert_eq!(rewritten.removed.len(), 1);
    assert_eq!(rewritten.removed[0].path, "gone.rs");
}
