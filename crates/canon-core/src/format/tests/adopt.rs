//! The splice and lint of `[adopt]` as pure functions over its text.
//!
//! STD-04 R23: comma, comment and layout cases are text tables; a command needs a repo per case.

use crate::format::adopt::{self, Change, Citation, Refusal, lint, parse_citation};
use crate::format::config;

const DECLARED: &str = "\
# The canon this repository hosts.
[canon]
format = 1
name = \"team\"

# What it adopts.
[adopt]
canon = \"https://example.invalid/canon\"
standards = [\"STD-01\", \"STD-02\"] # pinned by sync
path = \"docs/standards\"
";

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|&id| id.to_owned()).collect()
}

/// The new text, a new table in the first format.
fn change(
    text: Option<&str>,
    change: Change,
    ids: &[String],
    canon: Option<&str>,
) -> Result<String, Refusal> {
    adopt::change(text, change, ids, canon, config::FORMAT).map(|edited| edited.text)
}

fn codes(text: &str) -> Vec<&'static str> {
    let adopt = config::parse(text)
        .unwrap_or_else(|refusal| panic!("{}", refusal.message()))
        .adopt
        .unwrap_or_else(|| panic!("no [adopt]"));
    lint(&adopt)
        .into_iter()
        .map(|finding| finding.code)
        .collect()
}

#[test]
fn adding_appends_after_the_last_element_and_keeps_every_other_byte() {
    let text = change(Some(DECLARED), Change::Add, &ids(&["STD-05"]), None)
        .unwrap_or_else(|refusal| panic!("{}", refusal.message()));

    assert_eq!(
        text,
        DECLARED.replace(
            "[\"STD-01\", \"STD-02\"]",
            "[\"STD-01\", \"STD-02\", \"STD-05\"]"
        )
    );
}

#[test]
fn removing_drops_the_element_and_its_comma_wherever_it_sits() {
    let first = change(Some(DECLARED), Change::Remove, &ids(&["STD-01"]), None)
        .unwrap_or_else(|refusal| panic!("{}", refusal.message()));
    let last = change(Some(DECLARED), Change::Remove, &ids(&["STD-02"]), None)
        .unwrap_or_else(|refusal| panic!("{}", refusal.message()));
    let both = change(
        Some(DECLARED),
        Change::Remove,
        &ids(&["STD-02", "STD-01"]),
        None,
    )
    .unwrap_or_else(|refusal| panic!("{}", refusal.message()));

    assert_eq!(
        first,
        DECLARED.replace("[\"STD-01\", \"STD-02\"]", "[\"STD-02\"]")
    );
    assert_eq!(
        last,
        DECLARED.replace("[\"STD-01\", \"STD-02\"]", "[\"STD-01\"]")
    );
    assert_eq!(both, DECLARED.replace("[\"STD-01\", \"STD-02\"]", "[]"));
}

#[test]
fn a_multi_line_list_keeps_its_comments_and_layout() {
    let text = concat!(
        "[adopt]\ncanon = \"u\"\nstandards = [\n",
        "  \"STD-01\", # cli\n  \"STD-02\",\n  \"STD-03\", # tests\n]\n",
    );

    let added = change(Some(text), Change::Add, &ids(&["STD-09"]), None)
        .unwrap_or_else(|refusal| panic!("{}", refusal.message()));
    let removed = change(Some(text), Change::Remove, &ids(&["STD-02"]), None)
        .unwrap_or_else(|refusal| panic!("{}", refusal.message()));

    assert_eq!(
        added,
        text.replace("\"STD-03\",", "\"STD-03\", \"STD-09\",")
    );
    assert_eq!(removed, text.replace("\"STD-02\",\n  ", ""));
}

#[test]
fn a_file_without_adopt_needs_a_canon_url_to_start_one() {
    let canon_only = "[canon]\nformat = 1\nname = \"team\"\n";

    let refused = change(Some(canon_only), Change::Add, &ids(&["STD-01"]), None);
    let started = change(
        Some(canon_only),
        Change::Add,
        &ids(&["STD-01"]),
        Some("https://example.invalid/canon"),
    )
    .unwrap_or_else(|refusal| panic!("{}", refusal.message()));
    let fresh = change(
        None,
        Change::Add,
        &ids(&["STD-01"]),
        Some("https://x.invalid/\"q\""),
    )
    .unwrap_or_else(|refusal| panic!("{}", refusal.message()));

    assert_eq!(
        refused.map_err(|refusal| refusal.code()),
        Err("adopt_not_declared")
    );
    assert_eq!(
        started,
        format!(
            "{canon_only}\n[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n"
        )
    );
    let adopt = config::parse(&fresh)
        .ok()
        .and_then(|parsed| parsed.adopt)
        .unwrap_or_else(|| panic!("{fresh}"));
    assert_eq!(adopt.canon, "https://x.invalid/\"q\"");
}

#[test]
fn a_duplicate_an_undeclared_or_a_malformed_id_is_refused() {
    let code = |change_kind, list: &[&str]| {
        change(Some(DECLARED), change_kind, &ids(list), None).map_err(|refusal| refusal.code())
    };

    assert_eq!(code(Change::Add, &["STD-01"]), Err("standard_duplicate"));
    assert_eq!(
        code(Change::Add, &["STD-07", "STD-07"]),
        Err("standard_duplicate")
    );
    assert_eq!(
        code(Change::Remove, &["STD-07"]),
        Err("standard_not_adopted")
    );
    assert_eq!(code(Change::Add, &["STD-7"]), Err("standard_invalid"));
    assert_eq!(code(Change::Add, &["std-07"]), Err("standard_invalid"));
}

#[test]
fn an_empty_id_list_and_canon_url_with_remove_are_refused() {
    assert_eq!(
        change(Some(DECLARED), Change::Add, &[], None).map_err(|refusal| refusal.code()),
        Err("adopt_ids_empty")
    );
    assert_eq!(
        change(
            Some(DECLARED),
            Change::Remove,
            &ids(&["STD-01"]),
            Some("https://example.invalid/other")
        )
        .map_err(|refusal| refusal.code()),
        Err("adopt_remove_canon_url_conflict")
    );
}

#[test]
fn a_clean_declaration_has_no_findings() {
    assert!(codes(DECLARED).is_empty());
}

#[test]
fn each_malformed_entry_is_a_finding_with_its_code() {
    let text = "\
[adopt]
canon = \"u\"
standards = [\"STD-01\", \"STD-1\", \"STD-01\"]
path = \"../out\"

[adopt.binds]
\"STD-1\" = [\"x/**\"]
\"STD-04\" = [\"y/**\"]

[adopt.gates]
\"STD-01 R5\" = \"make a\"
\"STD-01@2 §R5\" = \"make b\"
\"STD-01 §R6\" = \"\"

[[adopt.deviation]]
rule = \"STD-01 §R3\"
decision = \"docs/d.md#x\"

[[adopt.deviation]]
rule = \"STD-01@3 §R3\"
decision = \"/abs/d.md\"
";

    assert_eq!(
        codes(text),
        [
            "standard_invalid",
            "standard_duplicate",
            "config_invalid",
            "standard_invalid",
            "gate_invalid",
            "gate_invalid",
            "gate_invalid",
            "deviation_invalid",
            "deviation_invalid",
            "not_adopted",
        ]
    );
}

#[test]
fn citations_take_an_optional_version_and_no_leading_zero() {
    assert_eq!(
        parse_citation("STD-02@11 §R43"),
        Some(Citation {
            id: "STD-02".to_owned(),
            version: Some(11),
            rule: 43
        })
    );
    assert_eq!(
        parse_citation("STD-02 §R4").map(|citation| citation.version),
        Some(None)
    );
    for invalid in [
        "STD-02 §R04",
        "STD-02@0 §R4",
        "STD-2 §R4",
        "STD-02 R4",
        "STD-02  §R4",
    ] {
        assert_eq!(parse_citation(invalid), None, "{invalid}");
    }
}
