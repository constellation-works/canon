use crate::app::migrate::rule;
use crate::format::Tree;

/// The parts of a one-standard canon a test varies.
struct Prose<'text> {
    /// The rule bullets, under `## Rules`.
    rules: &'text str,
    /// `why.md`.
    why: &'text str,
    /// `checks.md`.
    checks: &'text str,
    /// `CHANGELOG.md`.
    changelog: &'text str,
}

/// The `rules.toml` migrate writes for one standard with `prose`.
fn index(prose: &Prose<'_>) -> String {
    let rules_file = format!(
        "---\nid: STD-01-example\ntitle: Example — a test\nsummary: \"x\"\ntags: [standard]\nversion: 3\ncreated_date: 2026-01-01\nupdated_date: 2026-03-03\nlast_validated: 2026-03-03\n---\n\n## Rules\n\n{}\n",
        prose.rules
    );
    let tree = Tree::default()
        .with("STD-01-example/STD-01.md", rules_file.as_bytes())
        .with("STD-01-example/why.md", prose.why.as_bytes())
        .with("STD-01-example/checks.md", prose.checks.as_bytes())
        .with("STD-01-example/CHANGELOG.md", prose.changelog.as_bytes());
    let migrated = rule::standards(&tree);
    assert_eq!(migrated.len(), 1);
    migrated[0].index.clone()
}

/// The table of rule `number` in `index`.
fn table(index: &str, number: u32) -> String {
    let head = format!("[R{number}]\n");
    let start = index.find(&head).unwrap();
    let rest = &index[start..];
    rest.split("\n\n").next().unwrap().to_owned()
}

/// A standard with one rule, `R1`, and the given reason and changelog.
fn one_rule<'text>(why: &'text str, changelog: &'text str) -> Prose<'text> {
    Prose {
        rules: "- **R1.** A rule.",
        why,
        checks: "| Rule | Gate |\n|---|---|\n| R1 | review-only |\n",
        changelog,
    }
}

#[test]
fn a_record_id_of_several_groups_is_kept_whole_and_apart_from_its_siblings() {
    let why = "- **R1.** Twice: F2026-07-102 and F2026-07-125, after TASK-1.\n";
    let got = index(&one_rule(why, "- v1 (2026-01-01): initial, R1.\n"));
    assert!(
        got.contains("refs = [\"F2026-07-102\", \"F2026-07-125\", \"TASK-1\"]\n"),
        "{got}"
    );
    assert!(got.contains("origin = \"incident\"\n"), "{got}");
}

#[test]
fn pull_requests_and_commits_are_records_and_document_ids_are_not() {
    let why = concat!(
        "- **R1.** See orbit#77, example/repo#12, #9 and commit 4f2a9c1; ",
        "STD-02 R1, RB-3, SHA-256 and UTF-8 are not records.\n",
    );
    let got = index(&one_rule(why, "- v1 (2026-01-01): initial, R1.\n"));
    assert!(
        got.contains("refs = [\"orbit#77\", \"example/repo#12\", \"#9\", \"4f2a9c1\"]\n"),
        "{got}"
    );
}

#[test]
fn a_scribe_standard_entry_is_the_owners_direction_and_no_record_is_unrecorded() {
    let directed = index(&one_rule(
        "- **R1.** The owner asked (scribe standard-7, TASK-2).\n",
        "- v1 (2026-01-01): initial, R1.\n",
    ));
    assert!(directed.contains("origin = \"direction\"\n"), "{directed}");
    assert!(
        directed.contains("refs = [\"standard-7\", \"TASK-2\"]\n"),
        "{directed}"
    );
    let bare = index(&one_rule(
        "- **R1.** Because.\n",
        "- v1 (2026-01-01): initial, R1.\n",
    ));
    assert!(bare.contains("origin = \"unrecorded\"\n"), "{bare}");
    assert!(!bare.contains("refs"), "{bare}");
}

#[test]
fn a_word_that_only_contains_add_does_not_add_the_rule() {
    // "padding" once read as "add", dating the rule at the change.
    let changelog =
        "- v1 (2026-01-01): initial publication.\n- v2 (2026-02-02): R1 keeps its padding.\n";
    let got = table(&index(&one_rule("- **R1.** Because.\n", changelog)), 1);
    assert!(got.contains("added = \"unknown\"\n"), "{got}");
    assert!(
        got.contains("changed = { version = 2, date = \"2026-02-02\" }\n"),
        "{got}"
    );
}

#[test]
fn an_entry_that_says_it_adds_a_rule_dates_it_and_a_later_one_changes_it() {
    let prose = Prose {
        rules: "- **R1.** One.\n- **R2.** Two.\n- **R3.** Three.",
        why: "- **R1–R3.** Because.\n",
        checks: "| Rule | Gate |\n|---|---|\n| R1–R3 | review-only |\n",
        changelog: concat!(
            "- v1 (2026-01-01): initial, R1.\n",
            "- v2 (2026-02-02): Adds a rule, R2; R1 adds that it is short.\n",
            "- v3 (2026-03-03): New rule R3 (x); R2 is clarified.\n",
        ),
    };
    let got = index(&prose);
    let first = table(&got, 1);
    assert!(
        first.contains("added = { version = 1, date = \"2026-01-01\" }\n"),
        "{first}"
    );
    assert!(first.contains("changed = { version = 2, "), "{first}");
    let second = table(&got, 2);
    assert!(second.contains("added = { version = 2, "), "{second}");
    assert!(second.contains("changed = { version = 3, "), "{second}");
    assert!(table(&got, 3).contains("added = { version = 3, "), "{got}");
}

#[test]
fn a_rule_named_after_another_standards_id_is_that_standards() {
    let changelog =
        "- v1 (2026-01-01): initial publication.\n- v2 (2026-02-02): follows STD-02 R1.\n";
    let got = table(&index(&one_rule("- **R1.** Because.\n", changelog)), 1);
    assert!(got.contains("added = \"unknown\"\n"), "{got}");
    assert!(!got.contains("changed"), "{got}");
}

#[test]
fn the_check_kind_comes_from_the_gate_cell() {
    let prose = Prose {
        rules: "- **R1.** One.\n- **R2.** Two.\n- **R3.** Three.\n- **R4.** Four.",
        why: "- **R1–R4.** Because.\n",
        checks: concat!(
            "| Rule | Gate |\n|---|---|\n| R1 | Review-only: read it. |\n",
            "| R2 | `make lint` |\n| R3 | `make lint`; the rest is review-only |\n",
        ),
        changelog: "- v1 (2026-01-01): initial, R1–R4.\n",
    };
    let got = index(&prose);
    assert!(table(&got, 1).contains("check = \"review\""), "{got}");
    assert!(table(&got, 2).ends_with("check = \"local\""), "{got}");
    assert!(
        table(&got, 3).ends_with("check = \"local\"\npartial = true"),
        "{got}"
    );
    // No row: review, and the lint reports the row as missing.
    assert!(table(&got, 4).contains("check = \"review\""), "{got}");
}

#[test]
fn only_a_rule_in_the_first_checks_cell_supplies_a_gate() {
    for checks in ["| R1 | review-only |\n", "|| R1 | make lint |\n"] {
        let prose = Prose {
            checks,
            ..one_rule("- **R1.** Because.\n", "- v1 (2026-01-01): initial, R1.\n")
        };
        let got = index(&prose);
        assert!(
            table(&got, 1).contains("check = \"review\""),
            "{checks}: {got}"
        );
    }
}

#[test]
fn a_retired_rule_is_dated_by_its_version_or_else_by_the_standards_update() {
    let prose = Prose {
        rules: "- **R1.** *Retired in v2.* Gone.\n- **R2.** *Retired in v3.* Gone too.",
        why: "- **R1–R2.** Because.\n",
        checks: "| Rule | Gate |\n|---|---|\n| R1–R2 | review-only |\n",
        changelog: concat!(
            "- v1 (2026-01-01): initial, R1–R2.\n",
            "- v2 (2026-02-02): retires R1.\n- v3: retires R2.\n",
        ),
    };
    let got = index(&prose);
    let first = table(&got, 1);
    assert!(first.contains("state = \"retired\"\n"), "{first}");
    assert!(
        first.contains("retired = { version = 2, date = \"2026-02-02\" }\n"),
        "{first}"
    );
    assert!(
        table(&got, 2).contains("retired = { version = 3, date = \"2026-03-03\" }\n"),
        "{got}"
    );
}

#[test]
fn a_cluster_with_a_quote_is_written_as_valid_toml() {
    let prose = Prose {
        rules: "### The \"quoted\" \\ cluster\n\n- **R1.** One.",
        ..one_rule("- **R1.** Because.\n", "- v1 (2026-01-01): initial, R1.\n")
    };
    let got = index(&prose);
    let parsed = crate::format::index::parse(&got).unwrap();
    assert_eq!(
        parsed[&1].cluster.as_deref(),
        Some("The \"quoted\" \\ cluster")
    );
}

#[test]
fn an_overflowing_standard_number_is_still_migrated() {
    let rules_file = concat!(
        "---\nid: STD-99999999999-x\ntitle: Overflow — test\n",
        "summary: \"x\"\ntags: [standard]\nversion: 1\n",
        "created_date: 2026-01-01\nupdated_date: 2026-01-01\n",
        "last_validated: 2026-01-01\n---\n\n## Rules\n\n- **R1.** One.\n",
    );
    let tree = Tree::default().with(
        "STD-99999999999-x/STD-99999999999.md",
        rules_file.as_bytes(),
    );
    let migrated = rule::standards(&tree);
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0].id, "STD-99999999999");
    assert_eq!(migrated[0].directory, "STD-99999999999-x");
}
