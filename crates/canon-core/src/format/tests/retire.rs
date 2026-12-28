//! The spliced edits of `[canon] retired` and `[canon.renumbering]`.
//!
//! STD-04 R23: pure text splices of declaration edge cases, checked against exact bytes.

use std::collections::BTreeMap;

use crate::format::config::{self, Retired};
use crate::format::retire::{renumber, set_retired};

/// A format 2 declaration with one retired standard and a budget table.
const CANON: &str = "\
# The example canon.
[canon]
format = 2
name = \"example\"
path = \"standards\"
retired = [{ id = \"STD-03\", rules = { R1 = [\"STD-01 §R1\"] } }]

[canon.budget]
\"STD-01\" = { rules = 4 }
";

/// The `[canon]` table `text` declares.
fn canon(text: &str) -> config::Canon {
    config::read(text)
        .unwrap_or_else(|refusal| panic!("{text}: {refusal:?}"))
        .canon
        .expect("a [canon] table")
}

#[test]
fn the_retired_list_is_replaced_and_the_rest_is_kept_as_written() {
    let mut entries = canon(CANON).retired;
    entries.push(Retired {
        id: "STD-02".to_owned(),
        into: Some("STD-01".to_owned()),
        rules: Some(BTreeMap::from([
            ("R1".to_owned(), vec!["STD-01 §R3".to_owned()]),
            ("R2".to_owned(), Vec::new()),
        ])),
        relocated: BTreeMap::from([("R2".to_owned(), "docs/runbook.md".to_owned())]),
        until: None,
    });
    let edited = set_retired(CANON, &entries).expect("the list is set");
    assert_eq!(canon(&edited).retired, entries);
    assert!(edited.starts_with("# The example canon.\n[canon]\nformat = 2\n"));
    assert!(edited.ends_with("\n[canon.budget]\n\"STD-01\" = { rules = 4 }\n"));
    assert!(
        edited.contains("relocated = { R2 = \"docs/runbook.md\" }"),
        "{edited}"
    );
}

#[test]
fn a_declaration_without_a_retired_list_gains_one() {
    let bare = CANON.replace(
        "retired = [{ id = \"STD-03\", rules = { R1 = [\"STD-01 §R1\"] } }]\n",
        "",
    );
    let entries = canon(CANON).retired;
    let edited = set_retired(&bare, &entries).expect("the list is added");
    assert_eq!(canon(&edited).retired, entries);
    assert_eq!(canon(&edited).budget, canon(CANON).budget);
}

#[test]
fn the_renumbering_is_written_once() {
    let map = BTreeMap::from([("STD-11".to_owned(), "STD-08".to_owned())]);
    let edited = renumber(CANON, "2027-01-14", &map).expect("the table is written");
    let renumbering = canon(&edited).renumbering.expect("the renumbering");
    assert_eq!(renumbering.date, "2027-01-14");
    assert_eq!(renumbering.map, map);
    assert!(
        edited.contains(
            "[canon.renumbering]\ndate = \"2027-01-14\"\nmap = { \"STD-11\" = \"STD-08\" }\n"
        ),
        "{edited}"
    );
    assert_eq!(canon(&edited).budget, canon(CANON).budget);
    let again = renumber(&edited, "2027-02-01", &map);
    assert!(again.is_err_and(|reason| reason.contains("already holds")));
}
