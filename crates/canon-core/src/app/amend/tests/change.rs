//! The shape checks a change passes before anything is read.

use crate::app::amend::Error;
use crate::app::amend::change::{Change, Op, canonical_id};

/// The code a refused change carries.
fn code(change: &Change, op: Op) -> &'static str {
    match change.check_shape(op) {
        Err(Error::Refused { code, .. }) => code,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn a_ref_or_a_binds_tag_must_be_one_clean_word_or_line() {
    let change = Change {
        standard: Some("STD-01".to_owned()),
        expect_version: Some(1),
        rule: Some("R1".to_owned()),
        text: Some("Words.".to_owned()),
        refs: Some(vec!["task-a\ntask-b".to_owned()]),
        changelog: Some("x.".to_owned()),
        ..Change::default()
    };
    assert_eq!(code(&change, Op::Change), "invalid_input");
    let retire = Change {
        refs: Some(vec!["task-a".to_owned()]),
        ..change.clone()
    };
    assert_eq!(code(&retire, Op::Retire), "invalid_input");
    let retire_script = Change {
        script: Some("checks/todo-item.sh".to_owned()),
        refs: None,
        ..change.clone()
    };
    assert_eq!(code(&retire_script, Op::Retire), "invalid_input");
    let retire_partial = Change {
        partial: Some(false),
        refs: None,
        ..change.clone()
    };
    assert_eq!(code(&retire_partial, Op::Retire), "invalid_input");
    let bad_rule = Change {
        rule: Some("R01".to_owned()),
        refs: None,
        ..change
    };
    assert_eq!(code(&bad_rule, Op::Change), "invalid_input");
}

#[test]
fn a_standard_id_is_canonical_only_with_two_digits_or_more_and_no_padding() {
    assert_eq!(canonical_id("STD-07"), Some(7));
    assert_eq!(canonical_id("STD-130"), Some(130));
    assert_eq!(canonical_id("STD-7"), None);
    assert_eq!(canonical_id("STD-007"), None);
    assert_eq!(canonical_id("STD-00"), None);
}
