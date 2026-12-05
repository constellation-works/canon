//! Citations and standard ids, on fixed texts.

use crate::format::cite::{citations, standard_id};

#[test]
fn a_standard_id_is_read_ignoring_case_as_two_digits_at_least() {
    assert_eq!(standard_id("std-2"), Some("STD-02".to_owned()));
    assert_eq!(standard_id("STD-007"), Some("STD-07".to_owned()));
    assert_eq!(standard_id("STD-123"), Some("STD-123".to_owned()));
    assert_eq!(standard_id("STD-"), None);
    assert_eq!(standard_id("STD-2x"), None);
    assert_eq!(standard_id("ui"), None);
}

#[test]
fn every_form_of_citation_is_read_once_in_order() {
    let text = "STD-07 §R1, R3 and STD-1 §R2 / R3, STD-07@1 §R1 again; see STD-07 §P3 and \
                STD-99 §R1. std-02 §r4 & §R5; XSTD-03 §R1; STD-04@ §R1";
    let cited = citations(text);
    let found: Vec<(&str, &str)> = cited
        .iter()
        .map(|(id, rule)| (id.as_str(), rule.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("STD-07", "1"),
            ("STD-07", "3"),
            ("STD-01", "2"),
            ("STD-01", "3"),
            ("STD-99", "1"),
            ("STD-02", "4"),
            ("STD-02", "5"),
        ]
    );
}

#[test]
fn a_rule_number_too_large_for_an_integer_is_read_whole() {
    let cited = citations("STD-01 §R99999999999999999999, R007 and STD-0 §R1");
    let found: Vec<(&str, &str)> = cited
        .iter()
        .map(|(id, rule)| (id.as_str(), rule.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("STD-01", "99999999999999999999"),
            ("STD-01", "7"),
            ("STD-00", "1")
        ]
    );
}
