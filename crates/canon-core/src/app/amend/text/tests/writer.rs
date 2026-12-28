//! The writers on the forms a canon's files take that the fixtures of the
//! integration tests do not all hold.
//! STD-04 R23: edge-case combinations of why.md addenda, headings and take
//! are cheaper and easier to localize on the private writer than through
//! subprocesses.

use std::collections::BTreeSet;

use crate::app::amend::text::{Clusters, changelog, check, join, lines, standard, why};

/// Owned lines.
fn owned(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| (*line).to_owned()).collect()
}

#[test]
fn a_rule_added_after_the_last_line_of_a_crlf_standard_keeps_crlf() {
    let mut file = lines("## Rules\r\n\r\n- **R1.** one.\r\n- **R2.** two.\r\n");
    let rules = standard::rules(&file);
    standard::add(&mut file, &rules, 3, "three.", None).unwrap();
    assert_eq!(
        join(&file),
        "## Rules\r\n\r\n- **R1.** one.\r\n- **R2.** two.\r\n- **R3.** three.\r\n"
    );
}

#[test]
fn a_new_reason_goes_after_the_unindented_addenda_of_the_entry_before_it() {
    let mut file = owned(&[
        "## Layout",
        "- **R41.** The previous rule.",
        "  Its indented continuation.",
        "Changed in v12: its first addendum.",
        "Changed in v13: its second addendum.",
    ]);
    let clusters = Clusters::from([(Some("Layout".to_owned()), BTreeSet::from([41, 46]))]);
    why::write(
        &mut file,
        why::Edit::Add,
        46,
        "The new rule's reason.",
        Some("Layout"),
        &clusters,
    );
    assert_eq!(
        file.last().map(String::as_str),
        Some("- **R46.** The new rule's reason.")
    );
}

#[test]
fn a_new_row_in_a_wider_table_fills_the_other_columns() {
    let mut file = owned(&[
        "| Rule | Gate | Notes |",
        "|---|---|---|",
        "| R1 | review-only | — |",
    ]);
    check::write(&mut file, true, 2, "a gate", None, &Clusters::new()).unwrap();
    assert_eq!(file.last().map(String::as_str), Some("| R2 | a gate | — |"));
    check::write(&mut file, false, 1, "new \\| gate", None, &Clusters::new()).unwrap();
    assert_eq!(
        file.get(2).map(String::as_str),
        Some("| R1 | new \\| gate | — |")
    );
    assert_eq!(check::cell("a | b \\| c"), "a \\| b \\| c");
}

#[test]
fn a_version_entry_follows_the_files_style_and_a_pending_one_joins_it() {
    let mut bare =
        lines("# Changelog\n\n- **1** (2026-01-01): first.\n- **2** (2026-02-01): second.\n");
    changelog::write(
        &mut bare,
        changelog::Entry::Version(3),
        "third.",
        "2026-03-01",
    );
    assert!(
        bare.contains(&"- **3** (2026-03-01): third.".to_owned()),
        "{bare:?}"
    );
    changelog::write(
        &mut bare,
        changelog::Entry::Pending(3),
        "more.",
        "2026-03-02",
    );
    let at = bare
        .iter()
        .position(|line| line.starts_with("- **3**"))
        .unwrap();
    assert_eq!(bare.get(at + 1).map(String::as_str), Some("  - more."));

    let mut plain = lines("# Changelog\n\n- v2 (2026-02-01): second.\n- v1 (2026-01-01): first.\n");
    changelog::write(
        &mut plain,
        changelog::Entry::Version(3),
        "third.",
        "2026-03-01",
    );
    assert_eq!(
        plain.get(2).map(String::as_str),
        Some("- v3 (2026-03-01): third.")
    );
    changelog::write(
        &mut plain,
        changelog::Entry::Editorial,
        "words.",
        "2026-03-02",
    );
    assert_eq!(
        plain.get(2).map(String::as_str),
        Some("- **Editorial (2026-03-02, version unchanged):** words.")
    );
}

#[test]
fn why_append_and_take_keep_unprefixed_addenda_with_the_rule_and_stop_at_headings() {
    let mut file = owned(&[
        "## First",
        "- **R1.** First rule.",
        "- **R2.** Second rule.",
        "Changed in v2: earlier addendum.",
        "",
        "## Second",
        "- **R3.** Third rule.",
        "",
    ]);
    let clusters = Clusters::from([(Some("First".to_owned()), BTreeSet::from([1, 2]))]);
    why::write(
        &mut file,
        why::Edit::Append,
        2,
        "Unprefixed addendum.\nSecond line of addendum.",
        Some("First"),
        &clusters,
    );
    why::write(
        &mut file,
        why::Edit::Append,
        2,
        "Later addendum.",
        Some("First"),
        &clusters,
    );
    why::write(
        &mut file,
        why::Edit::Add,
        4,
        "Fourth rule.",
        Some("First"),
        &clusters,
    );
    assert_eq!(
        join(&file),
        "\
## First
- **R1.** First rule.
- **R2.** Second rule.
Changed in v2: earlier addendum.

Unprefixed addendum.
  Second line of addendum.

Later addendum.
- **R4.** Fourth rule.

## Second
- **R3.** Third rule.
"
    );

    let taken = why::take(&mut file, &BTreeSet::from([2])).unwrap();
    assert_eq!(
        taken,
        vec![owned(&[
            "- **R2.** Second rule.",
            "Changed in v2: earlier addendum.",
            "",
            "Unprefixed addendum.",
            "  Second line of addendum.",
            "",
            "Later addendum.",
        ])]
    );
    assert_eq!(
        join(&file),
        "\
## First
- **R1.** First rule.
- **R4.** Fourth rule.

## Second
- **R3.** Third rule.
"
    );

    // A trailing unprefixed addendum before a heading stops before the heading.
    let taken_last = why::take(&mut file, &BTreeSet::from([4])).unwrap();
    assert_eq!(taken_last, vec![owned(&["- **R4.** Fourth rule."])]);
    assert_eq!(
        join(&file),
        "\
## First
- **R1.** First rule.

## Second
- **R3.** Third rule.
"
    );
}
