//! The ratchet: an entry new or higher than at the base is refused unless
//! the pin of its standard moved.

use crate::app::check::Raised;
use crate::app::check::rule::ratchet;
use crate::format::baseline::Entry;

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
fn raised(rule: &str, path: &str, count: u64, was: Option<u64>) -> Raised {
    Raised {
        rule: rule.to_owned(),
        path: path.to_owned(),
        count,
        was,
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
            raised("STD-02 §R5", "b.rs", 1, None),
            raised("STD-12 §R1", "a.rs", 3, Some(2)),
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

    assert_eq!(refused, [raised("STD-02 §R5", "b.rs", 1, None)]);
    assert_eq!(admitted, [raised("STD-12 §R1", "a.rs", 3, None)]);
}
