//! How amend tells a principle-number gap from a rule-number gap.
//!
//! STD-04 R23: the amend CLI cannot vary a gap sentence apart from its series.

use crate::app::amend::draft::Hold;
use crate::format::lint::{GapSeries, Problem, Severity};

/// A lint problem whose sentence need not agree with `series`.
fn gap(series: Option<GapSeries>, code: &'static str, message: &str) -> Problem {
    Problem {
        standard: "STD-01".to_owned(),
        code,
        severity: Severity::Error,
        message: message.to_owned(),
        series,
    }
}

#[test]
fn publication_classifies_number_gaps_from_the_lint_series() {
    // The sentence does not start with the principle marker.
    let principle = gap(
        Some(GapSeries::Principle),
        "rule_gap",
        "principle numbers 1 to 4 are not defined",
    );
    // A rule-number gap whose sentence uses the principle marker.
    let rule = gap(
        Some(GapSeries::Rule),
        "rule_gap",
        "STD-01: P1 is not defined; a number is retired in place, never removed",
    );
    // Another code, even with a principle series and a principle sentence.
    let other = gap(
        Some(GapSeries::Principle),
        "rule_reused",
        "STD-01: P1 is defined more than once",
    );

    assert!(principle.principle_number_gap());
    assert!(!rule.principle_number_gap());
    assert!(!other.principle_number_gap());
    assert_eq!(principle.code, "rule_gap");
    assert_eq!(rule.code, "rule_gap");

    // An existing principle gap at the limit is not held.
    assert!(
        !Hold {
            existed: true,
            affected: true,
            standing: principle.principle_number_gap(),
        }
        .blocks()
    );
    // An existing rule gap is held, even when its sentence names P.
    assert!(
        Hold {
            existed: true,
            affected: true,
            standing: rule.principle_number_gap(),
        }
        .blocks()
    );
    // A principle gap the edit introduces is held even though its series would be exempt.
    assert!(
        Hold {
            existed: false,
            affected: true,
            standing: principle.principle_number_gap(),
        }
        .blocks()
    );
    // Below the limit the caller does not exempt, so an existing principle gap is held.
    assert!(
        Hold {
            existed: true,
            affected: true,
            standing: false,
        }
        .blocks()
    );
    // A gap outside the standards this change edits is not held when it already existed.
    assert!(
        !Hold {
            existed: true,
            affected: false,
            standing: false,
        }
        .blocks()
    );
}
