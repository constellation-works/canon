//! STD-04 R23: the parsers' full value tables; a command reaches only the forms a store holds.

use crate::contract::{Cite, InboxError, ItemId, Pin, RuleRef, State, StateName};

#[test]
fn a_rule_reference_parses_its_three_forms_and_prints_one_spelling() {
    for (text, shown) in [
        ("STD-02@11 §R32", "STD-02@11 §R32"),
        ("STD-02@11 R32", "STD-02@11 §R32"),
        ("STD-02@11 new", "STD-02@11 new"),
        ("new", "new"),
    ] {
        let rule: RuleRef = text.parse().unwrap();
        assert_eq!(rule.to_string(), shown, "{text}");
    }
    for bad in [
        "",
        "STD-2@1 §R1",
        "STD-02 §R1",
        "STD-02@0 §R1",
        "STD-02@01 §R1",
        "STD-02@1 §R0",
        "STD-02@1 x",
    ] {
        assert!(bad.parse::<RuleRef>().is_err(), "{bad:?} parsed");
    }
}

#[test]
fn a_pin_and_a_cite_parse_their_one_form() {
    assert_eq!("STD-08@4".parse::<Pin>().unwrap().to_string(), "STD-08@4");
    assert_eq!(
        "STD-08 R3".parse::<Cite>().unwrap().to_string(),
        "STD-08 §R3"
    );
    assert!("STD-08".parse::<Pin>().is_err());
    assert!("STD-08@4 §R3".parse::<Cite>().is_err());
}

#[test]
fn an_item_id_is_a_positive_decimal_or_a_backends_token() {
    assert_eq!("7".parse::<ItemId>().unwrap().number(), Some(7));
    let past = (i64::MAX.unsigned_abs() + 1).to_string();
    for token in [
        "x",
        "Q-123",
        "friction:42.a_b",
        &"a".repeat(64),
        "0",
        "007",
        &past,
    ] {
        let id: ItemId = token.parse().unwrap();
        assert_eq!((id.number(), id.to_string()), (None, token.to_owned()));
    }
    let long = "a".repeat(65);
    for bad in [
        "-1", "-x", "--help", "-", "1/", "+1", " 1", "", "a b", "é", "x\n", &long,
    ] {
        assert!(bad.parse::<ItemId>().is_err(), "{bad:?} parsed");
    }
    assert!("9".parse::<ItemId>().unwrap() < "10".parse::<ItemId>().unwrap());
}

#[test]
fn a_state_takes_an_outcome_exactly_when_it_is_an_end_state() {
    assert_eq!(
        State::from_parts(StateName::Open, None).unwrap(),
        State::Open
    );
    assert!(matches!(
        State::from_parts(StateName::Drafted, Some(String::from("x"))),
        Err(InboxError::Outcome { present: true, .. })
    ));
    assert!(matches!(
        State::from_parts(StateName::Applied, None),
        Err(InboxError::Outcome { present: false, .. })
    ));
    let covered = State::from_parts(StateName::Covered, Some(String::from("STD-02 §R5"))).unwrap();
    assert_eq!(covered.outcome().as_deref(), Some("STD-02 §R5"));
    assert!(covered.is_end());
}
