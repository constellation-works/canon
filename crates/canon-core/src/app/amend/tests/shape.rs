//! The fields each format 2 op needs and takes.

use crate::app::amend::Error;
use crate::app::amend::change::{Change, Op};
use crate::app::amend::shape;
use crate::format::index::Check;

/// A change of the fields every op on one standard shares.
fn base() -> Change {
    Change {
        standard: Some("STD-02".to_owned()),
        expect_version: Some(2),
        changelog: Some("x.".to_owned()),
        ..Change::default()
    }
}

/// The code `change` is refused with; `None` when its shape is accepted.
fn code(change: &Change, op: Op) -> Option<&'static str> {
    match shape::of(change, op) {
        Ok(()) => None,
        Err(Error::Refused { code, .. }) => Some(code),
        Err(other) => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn an_op_needs_its_fields_and_takes_no_other() {
    let convert = Change {
        concern: Some("Can a reader act?".to_owned()),
        ..base()
    };
    assert_eq!(code(&convert, Op::Convert), None);
    assert_eq!(code(&base(), Op::Convert), Some("invalid_input"));
    let extra = Change {
        rule: Some("R1".to_owned()),
        ..convert.clone()
    };
    assert_eq!(code(&extra, Op::Convert), Some("invalid_input"));
    let deprecated = Change {
        status: Some("deprecated".to_owned()),
        ..convert
    };
    assert_eq!(code(&deprecated, Op::Convert), Some("invalid_input"));
}

#[test]
fn editorial_kind_and_script_changes_need_a_versioned_amend() {
    let changes = [
        Change {
            kind: Some(Check::Local),
            ..base()
        },
        Change {
            script: Some("check.sh".to_owned()),
            ..base()
        },
    ];

    for change in changes {
        match shape::of(&change, Op::Editorial) {
            Err(Error::Refused { code, message }) => {
                assert_eq!(code, "invalid_input");
                assert!(message.contains("op change"), "{message}");
                assert!(message.contains("versioned amend"), "{message}");
            }
            other => panic!("expected an editorial refusal, got {other:?}"),
        }
    }
}

#[test]
fn place_needs_somewhere_to_go_and_transfer_another_standard() {
    let rule = Change {
        rule: Some("R2".to_owned()),
        ..base()
    };
    assert_eq!(code(&rule, Op::Place), Some("invalid_input"));
    let common = Change {
        subgroup: Some("common".to_owned()),
        ..rule.clone()
    };
    assert_eq!(code(&common, Op::Place), None);
    let transfer = |to: &str| Change {
        to: Some(to.to_owned()),
        ..rule.clone()
    };
    assert_eq!(code(&transfer("STD-01"), Op::Transfer), None);
    assert_eq!(
        code(&transfer("STD-02"), Op::Transfer),
        Some("invalid_input")
    );
    assert_eq!(code(&transfer("CP-1"), Op::Transfer), Some("invalid_input"));
    let into_common = Change {
        subgroup: Some("common".to_owned()),
        ..transfer("STD-01")
    };
    assert_eq!(code(&into_common, Op::Transfer), Some("invalid_input"));
}

#[test]
fn a_status_moves_to_active_or_deprecated_and_a_successor_replaces_a_deprecated_one() {
    let status = |status: &str, successor: Option<&str>| Change {
        status: Some(status.to_owned()),
        successor: successor.map(str::to_owned),
        ..base()
    };
    assert_eq!(code(&status("active", None), Op::Status), None);
    assert_eq!(
        code(&status("deprecated", Some("STD-01")), Op::Status),
        None
    );
    assert_eq!(
        code(&status("draft", None), Op::Status),
        Some("invalid_input")
    );
    assert_eq!(
        code(&status("active", Some("STD-01")), Op::Status),
        Some("invalid_input")
    );
}

#[test]
fn a_principle_change_names_what_its_action_needs() {
    let principle = |action: &str| Change {
        expect_version: Some(2),
        changelog: Some("x.".to_owned()),
        action: Some(action.to_owned()),
        ..Change::default()
    };
    assert_eq!(
        code(&principle("add"), Op::Principle),
        Some("invalid_input")
    );
    let add = Change {
        text: Some("A change says why.".to_owned()),
        title: Some("Say why".to_owned()),
        ..principle("add")
    };
    assert_eq!(code(&add, Op::Principle), None);
    assert_eq!(
        code(&principle("retire"), Op::Principle),
        Some("invalid_input")
    );
    let retire = Change {
        principle: Some("CP-2".to_owned()),
        replaced_by: Some(vec!["CP-1".to_owned()]),
        ..principle("retire")
    };
    assert_eq!(code(&retire, Op::Principle), None);
    let named_badly = Change {
        principle: Some("P2".to_owned()),
        ..principle("retire")
    };
    assert_eq!(code(&named_badly, Op::Principle), Some("invalid_input"));
    assert_eq!(
        code(&principle("drop"), Op::Principle),
        Some("invalid_input")
    );
}

#[test]
fn a_renumbering_moves_each_standard_to_a_number_of_its_own() {
    let renumber = |pairs: &[(&str, &str)]| Change {
        changelog: Some("x.".to_owned()),
        map: Some(
            pairs
                .iter()
                .map(|(old, new)| ((*old).to_owned(), (*new).to_owned()))
                .collect(),
        ),
        ..Change::default()
    };
    assert_eq!(code(&renumber(&[("STD-11", "STD-08")]), Op::Renumber), None);
    assert_eq!(code(&renumber(&[]), Op::Renumber), Some("invalid_input"));
    assert_eq!(
        code(&renumber(&[("STD-11", "STD-11")]), Op::Renumber),
        Some("invalid_input")
    );
    assert_eq!(
        code(
            &renumber(&[("STD-11", "STD-08"), ("STD-12", "STD-08")]),
            Op::Renumber
        ),
        Some("invalid_input")
    );
    assert_eq!(
        code(&renumber(&[("eleven", "STD-08")]), Op::Renumber),
        Some("invalid_input")
    );
}

#[test]
fn a_standards_own_principle_is_written_by_add_change_and_retire_only() {
    let own = Change {
        text: Some("A commit is one change.".to_owned()),
        principle: Some("next".to_owned()),
        ..base()
    };
    assert_eq!(code(&own, Op::Add), None);
    assert_eq!(code(&own, Op::Change), Some("invalid_input"));
    let named = Change {
        principle: Some("P2".to_owned()),
        ..own.clone()
    };
    assert_eq!(code(&named, Op::Change), None);
    assert_eq!(code(&named, Op::Merge), Some("invalid_input"));
}
