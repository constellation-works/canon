//! The format 1 lint over the example canon (docs/format.md §8; design
//! §15, "Format"): the example passes, each lint code fires on a copy made
//! to break it, and an unknown format is refused. The example is read from
//! `tests/fixture/canon/` into a [`Tree`]; nothing is written.
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test reads the example canon from the repository; production code may not"
)]

use canon_core::format::lint::{self, Severity};
use canon_core::format::{File, FileKind, Tree};
use std::path::{Path, PathBuf};

/// The fixture's first standard.
const STD01: &str = "STD-01-commit-messages";

/// The fixture's second standard.
const STD02: &str = "STD-02-todo-comments";

/// The fixture canon's repository root.
fn example_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/canon")
}

/// Every file under `dir`, keyed by its path relative to `base`.
fn walk(base: &Path, dir: &Path, tree: &mut Tree) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(base, &path, tree);
            continue;
        }
        let rel = path
            .strip_prefix(base)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        tree.files.insert(
            rel,
            File {
                kind: FileKind::Regular,
                bytes: std::fs::read(&path).unwrap(),
            },
        );
    }
}

/// The example canon: its `canon.toml` text and its standards tree.
fn example() -> (String, Tree) {
    let root = example_root();
    let config = std::fs::read_to_string(root.join("canon.toml")).unwrap();
    let mut tree = Tree::default();
    let standards = root.join("standards");
    walk(&standards, &standards, &mut tree);
    (config, tree)
}

/// The codes of a report's errors.
fn error_codes(config: &str, tree: &Tree) -> Vec<&'static str> {
    lint::canon(config, tree)
        .problems
        .into_iter()
        .filter(|problem| problem.severity == Severity::Error)
        .map(|problem| problem.code)
        .collect()
}

/// Replace `from` with `to` in one file of the tree.
fn edit(tree: &mut Tree, path: &str, from: &str, to: &str) {
    let file = tree.files.get_mut(path).unwrap();
    let text = String::from_utf8(file.bytes.clone()).unwrap();
    assert!(text.contains(from), "{path} does not hold {from:?}");
    file.bytes = text.replacen(from, to, 1).into_bytes();
}

#[test]
fn the_example_canon_passes_with_its_two_standards() {
    let (config, tree) = example();
    let report = lint::canon(&config, &tree);
    assert_eq!(report.problems, Vec::new());
    let found: Vec<(&str, Option<u32>, usize)> = report
        .standards
        .iter()
        .map(|standard| (standard.id.as_str(), standard.version, standard.live))
        .collect();
    assert_eq!(found, vec![("STD-01", Some(3), 3), ("STD-02", Some(1), 2)]);
}

#[test]
fn checks_coverage_requires_the_rule_in_the_first_cell() {
    for (checks, missing) in [
        ("| R1 | review-only |\n", false),
        ("|| R1 | make lint |\n", true),
    ] {
        let (config, mut tree) = example();
        tree.files
            .get_mut(&format!("{STD02}/checks.md"))
            .unwrap()
            .bytes = checks.into();
        let report = lint::canon(&config, &tree);
        let r1_missing = report.problems.iter().any(|problem| {
            problem.code == "check_missing" && problem.message.contains("STD-02: R1 ")
        });
        assert_eq!(r1_missing, missing, "{checks}");
    }
}

#[test]
fn an_unknown_format_is_refused_naming_the_one_needed() {
    let (config, tree) = example();
    let report = lint::canon(&config.replace("format = 1", "format = 3"), &tree);
    assert_eq!(report.problems.len(), 1);
    assert_eq!(report.problems[0].code, "format_unsupported");
    assert_eq!(
        report.problems[0].message,
        "canon.toml: format 3 is not supported; this tool reads formats 1 and 2"
    );
}

#[test]
fn an_adopter_declaration_alone_lints_clean_and_beside_a_canon_in_one_report() {
    let (config, tree) = example();
    let adopt = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";
    let broken = "[adopt]\ncanon = \"u\"\nstandards = [\"STD-1\"]\n";

    let alone = lint::canon(adopt, &Tree::default());
    let both = lint::canon(&format!("{config}\n{broken}"), &tree);

    assert!(alone.problems.is_empty(), "{:?}", alone.problems);
    assert_eq!(
        both.problems
            .iter()
            .map(|problem| (problem.standard.as_str(), problem.code))
            .collect::<Vec<_>>(),
        [("adopt", "standard_invalid")]
    );
    assert!(
        !both.standards.is_empty(),
        "the canon's standards are still read"
    );
}

#[test]
fn a_config_problem_is_config_invalid() {
    let (config, tree) = example();
    for broken in [
        config.replace("[canon.budget]", "[canon.budgets]"),
        config.replace("name = \"example\"", "name = \"Example Canon\""),
        config.replace("name = \"example\"\n", ""),
        "not = [toml".to_owned(),
        "# neither table\n".to_owned(),
    ] {
        assert_eq!(
            error_codes(&broken, &tree),
            vec!["config_invalid"],
            "{broken}"
        );
    }
}

#[test]
fn each_lint_code_fires_on_a_copy_made_to_break_it() {
    let rules01 = format!("{STD01}/STD-01.md");
    let index01 = format!("{STD01}/rules.toml");
    let index02 = format!("{STD02}/rules.toml");
    type Break = Box<dyn Fn(&mut Tree)>;
    let cases: Vec<(&str, Break)> = vec![
        (
            "layout_missing",
            Box::new(move |tree| {
                tree.files.remove(&format!("{STD01}/exemplars.md"));
            }),
        ),
        (
            "layout_extra",
            Box::new(|tree| {
                *tree = tree.clone().with(&format!("{STD01}/notes.md"), b"x\n");
            }),
        ),
        (
            "id_mismatch",
            Box::new({
                let rules01 = rules01.clone();
                move |tree| {
                    edit(
                        tree,
                        &rules01,
                        "id: STD-01-commit-messages",
                        "id: STD-01-commits",
                    )
                }
            }),
        ),
        (
            "id_retired",
            Box::new(|tree| {
                let copy: Vec<(String, File)> = tree
                    .files
                    .iter()
                    .filter(|(path, _)| path.starts_with(STD02))
                    .map(|(path, file)| {
                        (
                            path.replacen("STD-02-todo-comments", "STD-03-todo-comments", 1),
                            file.clone(),
                        )
                    })
                    .collect();
                tree.files.retain(|path, _| !path.starts_with(STD02));
                tree.files.extend(copy);
                edit(
                    tree,
                    "STD-03-todo-comments/STD-02.md",
                    "id: STD-02-todo-comments",
                    "id: STD-03-todo-comments",
                );
            }),
        ),
        (
            "frontmatter_invalid",
            Box::new({
                let rules01 = rules01.clone();
                move |tree| edit(tree, &rules01, "last_validated: 2026-03-02\n", "")
            }),
        ),
        (
            "version_invalid",
            Box::new({
                let rules01 = rules01.clone();
                move |tree| edit(tree, &rules01, "version: 3", "version: three")
            }),
        ),
        (
            "binds_invalid",
            Box::new({
                let rules01 = rules01.clone();
                move |tree| edit(tree, &rules01, "  globs: []", "  paths: []")
            }),
        ),
        (
            "rules_missing",
            Box::new({
                let rules01 = rules01.clone();
                move |tree| edit(tree, &rules01, "## Rules", "## Rulez")
            }),
        ),
        (
            "rule_reused",
            Box::new({
                let rules01 = rules01.clone();
                move |tree| edit(tree, &rules01, "- **R3.** A commit", "- **R1.** A commit")
            }),
        ),
        (
            "rule_gap",
            Box::new({
                let rules01 = rules01.clone();
                move |tree| edit(tree, &rules01, "- **R3.** A commit", "- **R5.** A commit")
            }),
        ),
        (
            "why_missing",
            Box::new(move |tree| {
                edit(
                    tree,
                    &format!("{STD02}/why.md"),
                    "- **R2.** A reader",
                    "- A reader",
                );
            }),
        ),
        (
            "check_missing",
            Box::new(move |tree| {
                edit(
                    tree,
                    &format!("{STD02}/checks.md"),
                    "| R2 | review-only |\n",
                    "",
                );
            }),
        ),
        (
            "changelog_missing",
            Box::new(move |tree| {
                edit(
                    tree,
                    &format!("{STD01}/CHANGELOG.md"),
                    "- v3 (2026-03-02)",
                    "- (2026-03-02)",
                );
            }),
        ),
        (
            "line_wrapped",
            Box::new(move |tree| {
                edit(
                    tree,
                    &format!("{STD01}/exemplars.md"),
                    "meets R1 and R4.",
                    "meets R1\nand R4.",
                );
            }),
        ),
        (
            "index_missing",
            Box::new({
                let index01 = index01.clone();
                move |tree| {
                    let text = tree.text(&index01).unwrap();
                    let cut = text.find("[R4]").unwrap();
                    tree.files.get_mut(&index01).unwrap().bytes = text.as_bytes()[..cut].to_vec();
                }
            }),
        ),
        (
            "index_extra",
            Box::new({
                let index02 = index02.clone();
                move |tree| {
                    let mut text = tree.text(&index02).unwrap();
                    text.push_str(concat!(
                        "\n[R3]\nstate = \"live\"\ncluster = \"Form\"\n",
                        "added = \"unknown\"\norigin = \"unrecorded\"\ncheck = \"review\"\n",
                    ));
                    tree.files.get_mut(&index02).unwrap().bytes = text.into_bytes();
                }
            }),
        ),
        (
            "index_invalid",
            Box::new({
                let index02 = index02.clone();
                move |tree| {
                    edit(
                        tree,
                        &index02,
                        "check = \"portable\"",
                        "check = \"portable\"\npartial = true",
                    )
                }
            }),
        ),
        (
            "index_mismatch",
            Box::new({
                let index01 = index01.clone();
                move |tree| {
                    edit(
                        tree,
                        &index01,
                        "cluster = \"Body\"",
                        "cluster = \"Subject\"",
                    )
                }
            }),
        ),
        (
            "merge_invalid",
            Box::new({
                let index01 = index01.clone();
                move |tree| {
                    edit(
                        tree,
                        &index01,
                        "merged_into = \"R4\"",
                        "merged_into = \"R2\"",
                    )
                }
            }),
        ),
        (
            "script_missing",
            Box::new(move |tree| {
                tree.files.remove(&format!("{STD02}/checks/todo-item.sh"));
            }),
        ),
        (
            "script_unused",
            Box::new(|tree| {
                *tree = tree
                    .clone()
                    .with(&format!("{STD02}/checks/spare.sh"), b"#!/bin/sh\nexit 0\n");
            }),
        ),
        (
            "ref_unstated",
            Box::new({
                let index01 = index01.clone();
                move |tree| edit(tree, &index01, "refs = [\"task-a\"]", "refs = [\"task-z\"]")
            }),
        ),
    ];
    let (config, clean) = example();
    for (code, breaker) in cases {
        let mut tree = clean.clone();
        breaker(&mut tree);
        let codes = error_codes(&config, &tree);
        assert!(codes.contains(&code), "{code} did not fire; got {codes:?}");
    }
}

#[test]
fn passing_a_budget_line_warns_and_does_not_fail() {
    let (config, tree) = example();
    let config = config.replace("\"STD-01\" = { rules = 4 }", "\"STD-01\" = { rules = 2 }");
    let report = lint::canon(&config, &tree);
    assert!(!report.failed());
    let warnings: Vec<(&str, &str)> = report
        .problems
        .iter()
        .map(|problem| (problem.code, problem.message.as_str()))
        .collect();
    assert_eq!(
        warnings,
        vec![("over_budget", "STD-01: 3 live rules, past its budget of 2")]
    );
}

#[test]
fn a_merge_chain_through_a_retired_rule_to_a_live_one_passes() {
    let (config, mut tree) = example();
    let rules01 = format!("{STD01}/STD-01.md");
    let index01 = format!("{STD01}/rules.toml");
    edit(
        &mut tree,
        &rules01,
        "- **R4.** The subject",
        "- **R4.** *Retired in v3.* Merged into R1.\n- **R5.** The subject",
    );
    edit(
        &mut tree,
        &format!("{STD01}/why.md"),
        "- **R4.** One form",
        "- **R4.** Retired into R1 (direction `note-b`).\n- **R5.** One form",
    );
    edit(
        &mut tree,
        &format!("{STD01}/checks.md"),
        "| R4 | review-only |",
        "| R4 | Retired |\n| R5 | review-only |",
    );
    let mut text = tree.text(&index01).unwrap();
    let cut = text.find("[R4]").unwrap();
    text.truncate(cut);
    text.push_str(concat!(
        "[R4]\nstate = \"retired\"\ncluster = \"Subject\"\nadded = { version = 3, date = \"2026-03-02\" }\n",
        "origin = \"direction\"\nrefs = [\"note-b\"]\ncheck = \"review\"\n",
        "retired = { version = 3, date = \"2026-03-02\" }\nmerged_into = \"R1\"\n\n",
        "[R5]\nstate = \"live\"\ncluster = \"Subject\"\nadded = { version = 3, date = \"2026-03-02\" }\n",
        "origin = \"unrecorded\"\ncheck = \"review\"\n",
    ));
    tree.files.get_mut(&index01).unwrap().bytes = text.into_bytes();
    let report = lint::canon(&config, &tree);
    assert_eq!(report.problems, Vec::new());
}

#[test]
fn a_misnamed_standard_directory_is_reported_not_skipped() {
    let (config, clean) = example();
    for name in ["STD-01-Commit", "STD-1-commit"] {
        let tree = Tree {
            files: clean
                .files
                .iter()
                .map(|(path, file)| (path.replacen(STD01, name, 1), file.clone()))
                .collect(),
        };
        let report = lint::canon(&config, &tree);
        let found: Vec<(&str, &str)> = report
            .problems
            .iter()
            .map(|problem| (problem.standard.as_str(), problem.code))
            .collect();
        assert_eq!(found, vec![("canon", "layout_extra")], "{name}");
    }
}

#[test]
fn merged_into_on_a_live_rule_is_merge_invalid() {
    let (config, mut tree) = example();
    let index01 = format!("{STD01}/rules.toml");
    edit(
        &mut tree,
        &index01,
        "refs = [\"note-b\"]",
        "refs = [\"note-b\"]\nmerged_into = \"R1\"",
    );
    assert_eq!(error_codes(&config, &tree), vec!["merge_invalid"]);
}

#[test]
fn a_quoted_or_block_list_first_tag_is_read() {
    let (config, mut tree) = example();
    let rules01 = format!("{STD01}/STD-01.md");
    edit(
        &mut tree,
        &rules01,
        "tags: [standard, git]",
        "tags: [\"standard\", git]",
    );
    assert_eq!(error_codes(&config, &tree), Vec::<&str>::new());
    edit(
        &mut tree,
        &rules01,
        "tags: [\"standard\", git]",
        "tags:\n  - standard\n  - git",
    );
    assert_eq!(error_codes(&config, &tree), Vec::<&str>::new());
}

#[test]
fn frontmatter_with_no_closing_line_is_frontmatter_invalid() {
    let (config, mut tree) = example();
    let rules01 = format!("{STD01}/STD-01.md");
    edit(&mut tree, &rules01, "  globs: []\n---\n", "  globs: []\n\n");
    let report = lint::canon(&config, &tree);
    assert!(report.failed());
    assert!(report.problems.iter().any(|problem| {
        problem.code == "frontmatter_invalid"
            && problem.severity == Severity::Error
            && problem.message == "STD-01: frontmatter has no closing --- line"
    }));
}

#[test]
fn tags_that_are_not_a_list_are_frontmatter_invalid() {
    let rules01 = format!("{STD01}/STD-01.md");
    for written in ["tags: standard", "tags:\n  name: standard"] {
        let (config, mut tree) = example();
        edit(&mut tree, &rules01, "tags: [standard, git]", written);
        let report = lint::canon(&config, &tree);
        let messages: Vec<&str> = report
            .problems
            .iter()
            .map(|problem| problem.message.as_str())
            .collect();
        assert_eq!(
            messages,
            vec!["STD-01: frontmatter tags is not a list"],
            "{written:?}"
        );
    }
}

/// STD-01 R35: a key Canon removed stays accepted for one release, whatever
/// it holds, and is reported by name.
#[test]
fn a_key_canon_no_longer_uses_is_accepted_and_named() {
    let (config, mut tree) = example();
    edit(
        &mut tree,
        &format!("{STD02}/rules.toml"),
        "[R1]",
        "[R1]\nkept = { date = \"2026-02-15\", reason = \"still argued\" }",
    );
    let config = format!("{config}\n[canon.upkeep]\nevery = 10\n");
    assert_eq!(error_codes(&config, &tree), Vec::<&str>::new());
    let named: Vec<(String, String)> = lint::canon(&config, &tree)
        .problems
        .into_iter()
        .filter(|problem| problem.code == "key_retired")
        .map(|problem| (problem.standard, problem.message))
        .collect();
    assert_eq!(named.len(), 2, "{named:?}");
    assert_eq!(named[0].0, "canon");
    assert!(named[0].1.contains("[canon.upkeep]"), "{named:?}");
    assert_eq!(named[1].0, "STD-02");
    assert!(named[1].1.contains("`kept` on R1"), "{named:?}");
}

#[test]
fn a_signed_rule_number_is_not_a_rule_number() {
    let (config, mut tree) = example();
    let index01 = format!("{STD01}/rules.toml");
    edit(&mut tree, &index01, "[R1]", "[\"R+1\"]");
    assert_eq!(error_codes(&config, &tree), vec!["index_invalid"]);
    let (_, mut tree) = example();
    edit(
        &mut tree,
        &index01,
        "merged_into = \"R4\"",
        "merged_into = \"R+4\"",
    );
    assert_eq!(error_codes(&config, &tree), vec!["merge_invalid"]);
}

#[test]
fn a_missing_version_is_version_invalid_and_a_tab_bullet_is_a_rule() {
    let (config, mut tree) = example();
    let rules01 = format!("{STD01}/STD-01.md");
    edit(
        &mut tree,
        &rules01,
        "- **R3.** A commit",
        "-\t**R3.** A commit",
    );
    assert_eq!(error_codes(&config, &tree), Vec::<&str>::new());
    edit(&mut tree, &rules01, "version: 3\n", "");
    let codes = error_codes(&config, &tree);
    assert!(codes.contains(&"version_invalid"), "{codes:?}");
}

#[test]
fn a_rule_bullet_with_a_leading_zero_or_zero_is_not_a_rule() {
    let rules02 = format!("{STD02}/STD-02.md");
    for number in ["R02", "R0"] {
        let (config, mut tree) = example();
        edit(
            &mut tree,
            &rules02,
            "- **R2.** A TODO SHOULD",
            &format!("- **{number}.** A TODO SHOULD"),
        );
        assert_eq!(error_codes(&config, &tree), vec!["index_extra"], "{number}");
    }
}

#[test]
fn rule_bullets_that_are_all_leading_zero_define_no_rules() {
    let (config, mut tree) = example();
    let rules02 = format!("{STD02}/STD-02.md");
    edit(&mut tree, &rules02, "- **R1.** A TODO", "- **R01.** A TODO");
    edit(&mut tree, &rules02, "- **R2.** A TODO", "- **R02.** A TODO");
    let codes = error_codes(&config, &tree);
    assert!(codes.contains(&"rules_missing"), "{codes:?}");
}

#[test]
fn a_why_or_checks_entry_with_a_leading_zero_covers_no_rule() {
    let why02 = format!("{STD02}/why.md");
    let checks02 = format!("{STD02}/checks.md");
    let (config, mut tree) = example();
    edit(
        &mut tree,
        &why02,
        "- **R2.** A reader",
        "- **R02.** A reader",
    );
    assert_eq!(
        error_codes(&config, &tree),
        vec!["why_missing", "ref_unstated"]
    );
    let (config, mut tree) = example();
    edit(
        &mut tree,
        &why02,
        "- **R2.** A reader",
        "- **R0.** A reader",
    );
    assert_eq!(
        error_codes(&config, &tree),
        vec!["why_missing", "ref_unstated"]
    );
    let (config, mut tree) = example();
    edit(
        &mut tree,
        &checks02,
        "| R2 | review-only |",
        "| R02 | review-only |",
    );
    assert_eq!(error_codes(&config, &tree), vec!["check_missing"]);
}

#[test]
fn a_merged_into_with_a_leading_zero_is_merge_invalid() {
    let index01 = format!("{STD01}/rules.toml");
    for target in ["R04", "R0"] {
        let (config, mut tree) = example();
        edit(
            &mut tree,
            &index01,
            "merged_into = \"R4\"",
            &format!("merged_into = \"{target}\""),
        );
        assert_eq!(
            error_codes(&config, &tree),
            vec!["merge_invalid"],
            "{target}"
        );
    }
}

#[test]
fn standard_numbers_at_and_above_u32_max_are_not_layout_errors() {
    for id in ["STD-4294967295", "STD-4294967296"] {
        let (config, mut tree) = example();
        let directory = format!("{id}-large-number");
        tree = tree.with(&format!("{directory}/{id}.md"), b"# x\n");
        let report = lint::canon(&config, &tree);

        assert!(
            report.standards.iter().any(|standard| standard.id == id),
            "{id} was not recognized as a standard: {:?}",
            report.standards
        );
        assert!(
            report.problems.iter().all(|problem| {
                problem.code != "layout_extra" || !problem.message.contains(&directory)
            }),
            "{id} was misreported as a layout error: {:?}",
            report.problems
        );
    }
}

/// The messages of a report's `rule_gap` problems, in the order found.
fn rule_gap_messages(report: &lint::Report) -> Vec<&str> {
    report
        .problems
        .iter()
        .filter(|problem| problem.code == "rule_gap")
        .map(|problem| problem.message.as_str())
        .collect()
}

#[test]
fn a_small_rule_gap_names_its_one_number() {
    let (config, mut tree) = example();
    let rules01 = format!("{STD01}/STD-01.md");
    edit(
        &mut tree,
        &rules01,
        "- **R3.** A commit",
        "- **R5.** A commit",
    );
    let report = lint::canon(&config, &tree);
    assert_eq!(
        rule_gap_messages(&report),
        vec!["STD-01: R3 is not defined; a number is retired in place, never removed"]
    );
    assert!(report.problems.iter().any(|problem| {
        problem.code == "rule_gap" && problem.series == Some(lint::GapSeries::Rule)
    }));
}

#[test]
fn a_rule_gap_below_the_lowest_rule_names_its_one_number() {
    let (config, mut tree) = example();
    let rules01 = format!("{STD01}/STD-01.md");
    edit(
        &mut tree,
        &rules01,
        "- **R1.** The subject line",
        "- **R5.** The subject line",
    );
    let report = lint::canon(&config, &tree);
    assert_eq!(
        rule_gap_messages(&report),
        vec!["STD-01: R1 is not defined; a number is retired in place, never removed"]
    );
}

#[test]
fn a_sparse_rule_gap_is_one_bounded_diagnostic_and_the_lint_fails() {
    let (config, mut tree) = example();
    let rules01 = format!("{STD01}/STD-01.md");
    edit(
        &mut tree,
        &rules01,
        "- **R4.** The subject",
        "- **R100000.** The subject",
    );
    let report = lint::canon(&config, &tree);
    assert!(report.failed());
    let gaps = rule_gap_messages(&report);
    assert_eq!(gaps.len(), 1);
    assert_eq!(
        gaps,
        vec!["STD-01: R4 to R99999 are not defined; a number is retired in place, never removed"]
    );
}

/// The example tree with STD-02's script as `checks/todo-item.py`, which its
/// rule names.
fn python_example() -> (String, Tree) {
    let (config, mut tree) = example();
    let shell = format!("{STD02}/checks/todo-item.sh");
    let file = tree.files.remove(&shell).unwrap();
    tree.files
        .insert(format!("{STD02}/checks/todo-item.py"), file);
    edit(
        &mut tree,
        &format!("{STD02}/rules.toml"),
        "checks/todo-item.sh",
        "checks/todo-item.py",
    );
    (config, tree)
}

#[test]
fn a_python_script_named_by_a_portable_rule_passes() {
    let (config, tree) = python_example();
    assert_eq!(lint::canon(&config, &tree).problems, Vec::new());
}

#[test]
fn a_missing_or_unused_python_script_is_reported_as_a_shell_one_is() {
    let (config, tree) = python_example();
    let mut missing = tree.clone();
    missing
        .files
        .remove(&format!("{STD02}/checks/todo-item.py"));
    let unused = tree.with(
        &format!("{STD02}/checks/spare.py"),
        b"raise SystemExit(0)\n",
    );

    assert_eq!(error_codes(&config, &missing), vec!["script_missing"]);
    assert_eq!(error_codes(&config, &unused), vec!["script_unused"]);
}

#[test]
fn any_other_name_under_checks_is_refused() {
    let (config, tree) = python_example();
    for name in [
        "checks/spare.rb",
        "checks/spare.py.txt",
        "checks/.py",
        "checks/.sh",
        "checks/.hidden.sh",
        "checks/..sh",
        "checks/.hidden.py",
        "checks/spare",
        "checks/nested/spare.py",
    ] {
        let tree = tree.clone().with(&format!("{STD02}/{name}"), b"x\n");
        assert_eq!(error_codes(&config, &tree), vec!["layout_extra"], "{name}");
    }
    let mut tree = tree;
    edit(
        &mut tree,
        &format!("{STD02}/rules.toml"),
        "checks/todo-item.py",
        "checks/todo-item.rb",
    );
    assert!(
        error_codes(&config, &tree).contains(&"index_invalid"),
        "a rule naming checks/todo-item.rb is not refused"
    );
}

#[test]
fn a_portable_rule_cannot_name_a_leading_dot_script() {
    let (config, tree) = python_example();
    for script in ["checks/.hidden.sh", "checks/..sh", "checks/.hidden.py"] {
        let mut named = tree.clone();
        edit(
            &mut named,
            &format!("{STD02}/rules.toml"),
            "checks/todo-item.py",
            script,
        );
        assert!(
            error_codes(&config, &named).contains(&"script_missing"),
            "{script} was reported present without a file"
        );

        let present = named.with(&format!("{STD02}/{script}"), b"x\n");
        let codes = error_codes(&config, &present);
        assert!(
            codes.contains(&"index_invalid"),
            "{script} was accepted as a portable rule script"
        );
        assert!(
            codes.contains(&"layout_extra"),
            "{script} did not remain refused by the format 1 layout"
        );
        assert!(
            !codes.contains(&"script_missing"),
            "{script} exists but was reported missing"
        );
    }
}

#[test]
fn huge_and_backwards_rule_ranges_are_bounded_in_rule_numbers_and_lint() {
    use canon_core::format::rule;

    assert_eq!(rule::numbers("R1–R1000").len(), 1000);
    assert!(rule::numbers("R1–R1001").is_empty());
    assert!(rule::numbers("R1–R4294967295").is_empty());
    assert_eq!(rule::numbers("R1–R4294967296, R4"), vec![4]);
    assert_eq!(rule::numbers("R1–R04294967296, R4"), vec![4]);
    assert!(rule::numbers("R1-R1000000000").is_empty());
    assert!(rule::numbers("R5–R2").is_empty());
    assert_eq!(rule::numbers("R1–R0, R4"), vec![4]);
    assert_eq!(rule::numbers("R1-R0, R4"), vec![4]);
    assert_eq!(rule::numbers("R1—R0, R4"), vec![4]);
    assert_eq!(rule::numbers("R1 to R0, R4"), vec![4]);
    assert!(rule::numbers("R1–R0").is_empty());
    assert_eq!(rule::numbers("R1–R02, R4"), vec![4]);
    assert_eq!(rule::numbers("R1-R02, R4"), vec![4]);
    assert!(rule::numbers("R1–R02").is_empty());
    assert!(rule::numbers("R1–R01").is_empty());
    assert!(rule::numbers("R2–R02").is_empty());
    assert_eq!(rule::numbers("R1–R00, R4"), vec![4]);
    assert!(rule::why_entries("- **R1–R0.** example").is_empty());
    assert!(rule::in_checks("| R1–R0 | example |").is_empty());
    assert!(rule::why_entries("- **R1–R02.** example").is_empty());
    assert!(rule::in_checks("| R1–R02 | example |").is_empty());
    assert_eq!(rule::numbers("R1–R2, R3–R1000000000, R4"), vec![1, 2, 4]);
    assert!(rule::numbers("R4294967296–R1").is_empty());
    assert_eq!(rule::numbers("R4294967296–R1, R4"), vec![4]);
    assert_eq!(rule::numbers("R4294967296-R1, R4"), vec![4]);
    assert_eq!(rule::numbers("R4294967296—R1, R4"), vec![4]);
    assert_eq!(rule::numbers("R4294967296 to R1, R4"), vec![4]);
    assert_eq!(rule::numbers("R04294967296–R1, R4"), vec![4]);
    assert!(rule::numbers("R4294967296").is_empty());
    assert_eq!(rule::numbers("R4294967296, R4"), vec![4]);
    assert_eq!(rule::numbers("R1–R2"), vec![1, 2]);
    assert_eq!(rule::numbers("R3"), vec![3]);

    let (config, mut tree) = example();
    edit(
        &mut tree,
        &format!("{STD01}/why.md"),
        "- **R1.**",
        "- **R1–R4294967296.**",
    );
    edit(
        &mut tree,
        &format!("{STD01}/checks.md"),
        "| R1 |",
        "| R1–R4294967296 |",
    );
    let codes = error_codes(&config, &tree);
    assert!(
        codes.contains(&"why_missing"),
        "expected why_missing after ignoring oversized why.md range, got {codes:?}"
    );
    assert!(
        codes.contains(&"check_missing"),
        "expected check_missing after ignoring oversized checks.md range, got {codes:?}"
    );

    let (config, mut tree) = example();
    edit(
        &mut tree,
        &format!("{STD01}/why.md"),
        "- **R1.**",
        "- **R4294967296–R1.**",
    );
    edit(
        &mut tree,
        &format!("{STD01}/checks.md"),
        "| R1 |",
        "| R4294967296–R1 |",
    );
    let codes = error_codes(&config, &tree);
    assert!(
        codes.contains(&"why_missing"),
        "expected why_missing after ignoring range with oversized first endpoint, got {codes:?}"
    );
    assert!(
        codes.contains(&"check_missing"),
        "expected check_missing after ignoring range with oversized first endpoint, got {codes:?}"
    );

    for end in ["R0", "R02"] {
        let (config, mut tree) = example();
        edit(
            &mut tree,
            &format!("{STD01}/why.md"),
            "- **R1.**",
            &format!("- **R1–{end}.**"),
        );
        edit(
            &mut tree,
            &format!("{STD01}/checks.md"),
            "| R1 |",
            &format!("| R1–{end} |"),
        );
        let report = lint::canon(&config, &tree);
        let why_missing = report.problems.iter().any(|problem| {
            problem.code == "why_missing" && problem.message.contains("STD-01: R1 has no entry")
        });
        let check_missing = report.problems.iter().any(|problem| {
            problem.code == "check_missing" && problem.message.contains("STD-01: R1 has no row")
        });
        assert!(
            why_missing,
            "{end}: expected why_missing for R1, got {:?}",
            report.problems
        );
        assert!(
            check_missing,
            "{end}: expected check_missing for R1, got {:?}",
            report.problems
        );
        let other_missing: Vec<_> = report
            .problems
            .iter()
            .filter(|problem| {
                (problem.code == "why_missing" || problem.code == "check_missing")
                    && !problem.message.contains("STD-01: R1 ")
            })
            .map(|problem| problem.code)
            .collect();
        assert!(
            other_missing.is_empty(),
            "{end}: a later rule was dropped, got {other_missing:?}"
        );
    }
}

#[test]
fn block_openers_after_a_blockquote_are_not_lazy_continuations() {
    let (config, base) = example();
    let path = format!("{STD01}/exemplars.md");
    let non_wrapping = [
        ("heading", "> Note\n## Next\nPlain line.\n"),
        (
            "fence",
            "> Note\n```text\nline one\nline two\n```\nPlain line.\n",
        ),
        ("rule", "> Note\n---\nPlain line.\n"),
        (
            "comment",
            "> Note\n<!-- line one\nline two\n-->\nPlain line.\n",
        ),
        ("table", "> Note\n| a | b |\n| --- | --- |\n| c | d |\n"),
        (
            "table_alignment_and_no_trailing_pipe",
            "> Note\n| a | b | c\n| :--- | :---: | ---:\n| 1 | 2 | 3\n",
        ),
        (
            "table_escaped_pipe_matching_columns",
            "> Note\n| a \\| b | c |\n| --- | --- |\n",
        ),
        (
            "table_escaped_trailing_pipe",
            "> Note\n| a | b \\|\n| --- | --- |\n",
        ),
        (
            "table_escaped_backslash_before_pipe",
            "> Note\n| a \\\\| b |\n| --- | --- |\n",
        ),
        (
            "table_indented_three_spaces",
            "> Note\n   | a | b |\n   | --- | --- |\n",
        ),
        (
            "table_header_and_delimiter_only",
            "> Note\n| a | b |\n| - | - |\n",
        ),
        (
            "table_empty_single_cell_header",
            "> Note\n||\n| --- |\n| value |\n",
        ),
        ("unordered_list", "> Note\n- first\n- second\n"),
        ("ordered_list", "> Note\n1. first\n2. second\n"),
    ];
    for (name, snippet) in non_wrapping {
        let mut tree = base.clone();
        let mut text = tree.text(&path).unwrap();
        text.push('\n');
        text.push_str(snippet);
        tree.files.get_mut(&path).unwrap().bytes = text.into_bytes();
        let wrapped: Vec<_> = lint::canon(&config, &tree)
            .problems
            .into_iter()
            .filter(|problem| problem.code == "line_wrapped")
            .collect();
        assert!(
            wrapped.is_empty(),
            "{name}: expected no line_wrapped after blockquote, got {wrapped:?}"
        );
    }

    let wrapping = [
        (
            "plain_prose",
            "> Note\ncontinued prose line.\n",
            "paragraph",
        ),
        ("pipe_led_prose", "> Note\n| literal pipe\n", "paragraph"),
        (
            "two_pipe_lines_without_delimiter",
            "> Note\n| a | b |\n| c | d |\n",
            "paragraph",
        ),
        (
            "table_column_mismatch",
            "> Note\n| a | b |\n| --- |\n",
            "paragraph",
        ),
        (
            "table_invalid_delimiter_colon_only",
            "> Note\n| a | b |\n| : | --- |\n",
            "paragraph",
        ),
        (
            "table_invalid_delimiter_inner_space",
            "> Note\n| a | b |\n| - - | --- |\n",
            "paragraph",
        ),
        (
            "table_escaped_pipe_column_mismatch",
            "> Note\n| a \\| b | c |\n| --- | --- | --- |\n",
            "paragraph",
        ),
        (
            "table_indented_four_spaces",
            "> Note\n    | a | b |\n    | --- | --- |\n",
            "paragraph",
        ),
        (
            "table_quoted_delimiter",
            "> Note\n| a | b |\n> | --- | --- |\n",
            "paragraph",
        ),
        (
            "bare_pipe_with_delimiter",
            "> Note\n|\n| --- |\n",
            "paragraph",
        ),
        (
            "empty_cell_row_as_delimiter",
            "> Note\n| a |\n||\n",
            "paragraph",
        ),
        (
            "table_empty_header_column_mismatch",
            "> Note\n||\n| --- | --- |\n",
            "paragraph",
        ),
        (
            "list_item_pipe_led_prose",
            "> - item\n| literal pipe\n",
            "list item",
        ),
    ];
    for (name, snippet, block_label) in wrapping {
        let mut tree = base.clone();
        let mut text = tree.text(&path).unwrap();
        text.push('\n');
        let first_line = text.split('\n').count();
        text.push_str(snippet);
        tree.files.get_mut(&path).unwrap().bytes = text.into_bytes();
        let wrapped: Vec<_> = lint::canon(&config, &tree)
            .problems
            .into_iter()
            .filter(|problem| problem.code == "line_wrapped")
            .map(|problem| problem.message)
            .collect();
        let expected =
            format!("{path}:{first_line}: {block_label} spans more than one source line");
        assert_eq!(
            wrapped,
            vec![expected],
            "{name}: expected line_wrapped at blockquote start"
        );
    }
}

#[test]
fn a_str_tag_separated_by_spaces_or_a_tab_decodes_through_lint() {
    let rules01 = format!("{STD01}/STD-01.md");
    for separator in [" ", "  ", "\t", " \t"] {
        let (config, mut tree) = example();
        edit(
            &mut tree,
            &rules01,
            "title: Commit messages — the subject line and the body of a commit",
            &format!(r#"title: !!str{separator}"C:\\work""#),
        );
        let report = lint::canon(&config, &tree);
        assert_eq!(report.problems, Vec::new(), "separator {separator:?}");
        let standard = report
            .standards
            .iter()
            .find(|standard| standard.id == "STD-01")
            .unwrap();
        assert_eq!(
            standard.title.as_deref(),
            Some(r"C:\work"),
            "separator {separator:?}"
        );
    }
    let legacy = canon_core::format::frontmatter::fields(
        "---\nplain: C:\\work\nuntagged: \"C:\\\\work\"\nmalformed: !!str\"C:\\\\work\"\n---\n",
    );
    assert_eq!(legacy["plain"], r"C:\work");
    assert_eq!(legacy["untagged"], r"C:\\work");
    assert_eq!(legacy["malformed"], r#"!!str"C:\\work""#);
}

#[test]
fn a_str_tag_value_with_a_trailing_comment_decodes_through_lint() {
    let rules01 = format!("{STD01}/STD-01.md");
    for (written, expected) in [
        (r#"title: !!str "C:\\work" # example"#, r"C:\work"),
        (r#"title: !!str  "C:\\work" # example"#, r"C:\work"),
        ("title: !!str\t\"C:\\\\work\" # example", r"C:\work"),
        (
            r#"title: !!str "C:\\work # dir" # example"#,
            r"C:\work # dir",
        ),
        ("title: !!str \"C:\\\\work\"\t# example", r"C:\work"),
        (r#"title: !!str "C:\\work" # example "quoted""#, r"C:\work"),
    ] {
        let (config, mut tree) = example();
        edit(
            &mut tree,
            &rules01,
            "title: Commit messages — the subject line and the body of a commit",
            written,
        );
        let report = lint::canon(&config, &tree);
        assert_eq!(report.problems, Vec::new(), "{written:?}");
        let standard = report
            .standards
            .iter()
            .find(|standard| standard.id == "STD-01")
            .unwrap();
        assert_eq!(standard.title.as_deref(), Some(expected), "{written:?}");
    }
    let legacy = canon_core::format::frontmatter::fields(
        "---\nplain: C:\\work # example\nuntagged: \"C:\\\\work\" # example\n---\n",
    );
    assert_eq!(legacy["plain"], r"C:\work # example");
    assert_eq!(legacy["untagged"], r#""C:\\work" # example"#);
}
