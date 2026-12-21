//! Citations and standard ids, on fixed texts.
//!
//! STD-04 R23: pure citation grammar edge cases, ranges and renumbering as text tables.

use std::collections::{BTreeMap, BTreeSet};

use crate::format::cite::{Kind, citations, read, renumbered, standard_id, unversioned};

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

/// What `text` cites as `(STD-nn, version, kind, number)`.
fn read_all(text: &str) -> Vec<(String, Option<String>, Kind, String)> {
    read(text)
        .cited
        .into_iter()
        .map(|cited| (cited.standard, cited.version, cited.kind, cited.number))
        .collect()
}

fn rule(id: &str, version: Option<&str>, number: &str) -> (String, Option<String>, Kind, String) {
    (
        id.to_owned(),
        version.map(str::to_owned),
        Kind::Rule,
        number.to_owned(),
    )
}

#[test]
fn every_spelling_of_one_rule_reads_the_same_with_the_version_kept() {
    for (text, version) in [
        ("STD-02 R6", None),
        ("STD-02 §R6", None),
        ("STD-02@8 R6", Some("8")),
        ("STD-02@8 §R6", Some("8")),
        ("STD-02§R6", None),
        ("STD-02 § R6", None),
        ("std-2 r6", None),
    ] {
        assert_eq!(read_all(text), [rule("STD-02", version, "6")], "{text}");
        assert_eq!(citations(text), [("STD-02".to_owned(), "6".to_owned())]);
    }
}

#[test]
fn an_id_with_a_word_character_around_it_or_padded_past_two_digits_is_not_a_citation() {
    for text in [
        "STD-020 R6",
        "STD-020 §R6",
        "XSTD-02 R6",
        "_STD-02 R6",
        "STD-02R6",
        "STD-02x R6",
        "STD-02 R6x",
        "STD-02 R2D2",
        "STD-02 Rate",
        "STD-02 Retire",
        "STD-02@ R6",
    ] {
        assert_eq!(read_all(text), [], "{text}");
    }
    assert_eq!(read_all("(STD-02 R6)"), [rule("STD-02", None, "6")]);
    assert_eq!(read_all("STD-123 R6"), [rule("STD-123", None, "6")]);
}

#[test]
fn a_range_is_read_as_each_rule_in_it() {
    let expected: Vec<_> = ["11", "12", "13", "14"]
        .into_iter()
        .map(|number| rule("STD-03", None, number))
        .collect();
    for text in [
        "STD-03 §R11 to R14",
        "STD-03 §R11–R14",
        "STD-03 R11 to R14",
        "STD-03 §R11 - §R14",
        "STD-03 §R11—R14",
        "STD-03 §R11 TO r14",
    ] {
        assert_eq!(read_all(text), expected, "{text}");
    }
    assert_eq!(
        read_all("STD-03@4 §R1 to R2, R7"),
        [
            rule("STD-03", Some("4"), "1"),
            rule("STD-03", Some("4"), "2"),
            rule("STD-03", Some("4"), "7"),
        ]
    );
    assert_eq!(read_all("STD-03 §R5 to R5"), [rule("STD-03", None, "5")]);
}

#[test]
fn a_backwards_or_oversized_range_is_malformed_and_names_no_rule() {
    for text in [
        "STD-03 §R14 to R11",
        "STD-03 §R14–R11",
        "STD-03 §R1 to R99999999999999999999",
        "STD-03 §R1 to R5000",
    ] {
        let reading = read(text);
        assert_eq!(reading.cited, [], "{text}");
        assert_eq!(reading.malformed.len(), 1, "{text}");
        assert_eq!(reading.malformed[0].standard, "STD-03");
        assert_eq!(citations(text), []);
    }
    let reading = read("STD-03@2 §R14 to R11 and R3");
    assert_eq!(reading.malformed[0].text, "R14 to R11");
    assert_eq!(reading.malformed[0].version.as_deref(), Some("2"));
    assert_eq!(reading.cited.len(), 1);
}

#[test]
fn a_range_needs_both_ends_of_one_kind_and_a_number_after_the_word() {
    assert_eq!(
        read_all("STD-03 R1 to a point, STD-03 R2 - 3 files"),
        [rule("STD-03", None, "1"), rule("STD-03", None, "2")]
    );
    assert_eq!(read("STD-03 R1 to P3").cited.len(), 1);
}

#[test]
fn lists_keep_working_and_a_principle_reads_as_a_principle() {
    assert_eq!(
        read_all("STD-01 §R4, R39"),
        [rule("STD-01", None, "4"), rule("STD-01", None, "39")]
    );
    assert_eq!(
        read_all("STD-07 P3"),
        [("STD-07".to_owned(), None, Kind::Principle, "3".to_owned())]
    );
    assert_eq!(citations("STD-07 P3"), []);
    assert_eq!(
        read_all("STD-07@2 §P1 to P2 and R4"),
        [
            (
                "STD-07".to_owned(),
                Some("2".to_owned()),
                Kind::Principle,
                "1".to_owned()
            ),
            (
                "STD-07".to_owned(),
                Some("2".to_owned()),
                Kind::Principle,
                "2".to_owned()
            ),
            rule("STD-07", Some("2"), "4"),
        ]
    );
}

#[test]
fn the_same_rule_at_two_versions_is_two_citations_and_one_rule() {
    let text = "STD-02@7 R6 then STD-02@8 §R6 and STD-02 R6";
    assert_eq!(read(text).cited.len(), 3);
    assert_eq!(citations(text), [("STD-02".to_owned(), "6".to_owned())]);
}

#[test]
fn a_renumbering_rewrites_only_citations_that_name_no_version() {
    let map = BTreeMap::from([("STD-11".to_owned(), "STD-08".to_owned())]);
    assert_eq!(
        renumbered(
            "per STD-11 §R3 and STD-11@2 §R1; see STD-110 §R1, STD-12 §R1.",
            &map
        ),
        "per STD-08 §R3 and STD-11@2 §R1; see STD-110 §R1, STD-12 §R1."
    );
    assert_eq!(renumbered("no citation here", &map), "no citation here");
}

#[test]
fn an_unversioned_citation_of_a_number_is_named_once() {
    let ids = BTreeSet::from(["STD-08".to_owned()]);
    assert_eq!(
        unversioned("STD-08 §R1, then STD-08 §R2 and STD-01 §R1", &ids),
        ["STD-08"]
    );
    assert!(unversioned("STD-08@4 §R1 and STD-01 §R1", &ids).is_empty());
}
