//! The format 2 lint over the example canon in `tests/fixture/canon-two/`
//! (docs/format.md §8): the fixture reads clean with each rule in its part,
//! an unknown subgroup key is refused, principle citations resolve, an
//! adopter's record reads, and each lint code format 2 adds fires on a copy
//! made to break it and stays quiet on a near miss. Nothing is written.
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

use canon_core::format::config::{self, Adopt};
use canon_core::format::lint::{self, Problem, Severity, View, adopter};
use canon_core::format::principle::{self, Principles, Resolved};
use canon_core::format::vocabulary::{self, Vocabulary};
use canon_core::format::{File, FileKind, Tree, cite, index, listing, part};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The standard with no subgroup.
const STD01: &str = "STD-01-commit-messages";

/// The standard with a `rust/` subgroup.
const STD02: &str = "STD-02-todo-comments";

/// An adopter's record that lints clean: a profile, a decline and a debt.
const ADOPTER: &str = r#"[adopt]
format = 2
canon = "https://example.invalid/canon"
standards = ["STD-01"]
profile = ["cli", "rust"]

[[adopt.declined]]
standard = "STD-02"
version = 2
reason = "The repository tracks no work in comments."
decision = "docs/design/todo/4_decisions.md#no-todo-comments"

[[adopt.deviation]]
rule = "STD-01@3 §R1"
decision = "docs/design/history/4_decisions.md#long-subjects"
kind = "debt"
scope = "The release commits the version bump writes."
until = "2027-01-31"
"#;

/// One section 12 code: an edit that raises it and a near miss that does
/// not.
struct Case {
    /// The code.
    code: &'static str,
    /// Its severity.
    severity: Severity,
    /// Break the canon so the code fires.
    raise: fn(&mut String, &mut Tree),
    /// Change the canon nearly as much, so the code does not.
    miss: fn(&mut String, &mut Tree),
}

/// The fixture canon's repository root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/canon-two")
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
        let file = File {
            kind: FileKind::Regular,
            bytes: std::fs::read(&path).unwrap(),
        };
        tree.files.insert(rel, file);
    }
}

/// The fixture: its `canon.toml` text and its standards tree.
fn fixture() -> (String, Tree) {
    let root = root();
    let config = std::fs::read_to_string(root.join("canon.toml")).unwrap();
    let standards = root.join("standards");
    let mut tree = Tree::default();
    walk(&standards, &standards, &mut tree);
    (config, tree)
}

/// Set the file at `path` to `text`.
fn put(tree: &mut Tree, path: &str, text: &str) {
    let file = File {
        kind: FileKind::Regular,
        bytes: text.as_bytes().to_vec(),
    };
    tree.files.insert(path.to_owned(), file);
}

/// Replace `from` with `to` in the file at `path`, which holds it.
fn edit(tree: &mut Tree, path: &str, from: &str, to: &str) {
    let text = tree.text(path).unwrap();
    assert!(text.contains(from), "{path} lacks {from:?}");
    put(tree, path, &text.replacen(from, to, 1));
}

/// Replace `from` with `to` in the declaration, which holds it.
fn config_edit(config: &mut String, from: &str, to: &str) {
    assert!(config.contains(from), "canon.toml lacks {from:?}");
    *config = config.replacen(from, to, 1);
}

/// Move STD-02's `rust/` subgroup to `<key>/`, naming it `key` in its
/// frontmatter and in `rules.toml`.
fn rename_subgroup(tree: &mut Tree, key: &str) {
    let from = format!("{STD02}/rust/");
    let moved: Vec<String> = tree
        .files
        .keys()
        .filter(|path| path.starts_with(&from))
        .cloned()
        .collect();
    for path in moved {
        let file = tree.files.remove(&path).unwrap();
        let to = format!("{STD02}/{key}/{}", &path[from.len()..]);
        tree.files.insert(to, file);
    }
    let rules = format!("{STD02}/{key}/rules.md");
    edit(tree, &rules, "subgroup: rust", &format!("subgroup: {key}"));
    let facts = format!("{STD02}/rules.toml");
    edit(
        tree,
        &facts,
        "subgroup = \"rust\"",
        &format!("subgroup = \"{key}\""),
    );
}

/// The problems with `code`.
fn with_code<'report>(problems: &'report [Problem], code: &str) -> Vec<&'report Problem> {
    problems
        .iter()
        .filter(|problem| problem.code == code)
        .collect()
}

/// The fixture's vocabulary.
fn fixture_vocabulary() -> Vocabulary {
    let (_, tree) = fixture();
    vocabulary::parse(&tree.text(vocabulary::FILE).unwrap()).0
}

/// The fixture's principles.
fn fixture_principles() -> Principles {
    let (_, tree) = fixture();
    principle::parse(&tree.text(principle::FILE).unwrap()).0
}

/// The fixture's view, as an adopter's record is checked against it.
fn fixture_view() -> View {
    let (config, tree) = fixture();
    let canon = config::read(&config).unwrap().canon.unwrap();
    lint::view(&canon, &tree)
}

/// The adopter's record in `text`.
fn adopt(text: &str) -> Adopt {
    config::read(text).unwrap().adopt.unwrap()
}

/// The fixture's adopter record with `from` replaced by `to`.
fn adopter_with(from: &str, to: &str) -> Adopt {
    assert!(ADOPTER.contains(from), "the record lacks {from:?}");
    adopt(&ADOPTER.replacen(from, to, 1))
}

/// Every format 2 code that lints the canon itself, with its raise and its
/// near miss.
fn canon_cases() -> Vec<Case> {
    vec![
        Case {
            code: "status_invalid",
            severity: Severity::Error,
            raise: |_, tree| edit(tree, &main(STD02), "status: active", "status: retired"),
            miss: |_, tree| edit(tree, &main(STD02), "status: active", "status: deprecated"),
        },
        Case {
            code: "successor_invalid",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    &main(STD02),
                    "status: active",
                    "status: active\nsuccessor: STD-01",
                );
            },
            miss: |_, tree| {
                edit(
                    tree,
                    &main(STD02),
                    "status: active",
                    "status: deprecated\nsuccessor: STD-01",
                );
            },
        },
        Case {
            code: "applies_unknown",
            severity: Severity::Error,
            raise: |_, tree| edit(tree, &main(STD02), "status:", "applies: [go]\nstatus:"),
            miss: |_, tree| edit(tree, &main(STD02), "status:", "applies: [rust]\nstatus:"),
        },
        Case {
            code: "tag_unknown",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    &main(STD02),
                    "tags: [standard, code]",
                    "tags: [standard, codes]",
                );
            },
            miss: |_, tree| {
                edit(
                    tree,
                    &main(STD02),
                    "tags: [standard, code]",
                    "tags: [standard, code, rust]",
                );
            },
        },
        Case {
            code: "subgroup_unknown_key",
            severity: Severity::Error,
            raise: |_, tree| rename_subgroup(tree, "go"),
            miss: |_, tree| rename_subgroup(tree, "cli"),
        },
        Case {
            code: "subgroup_invalid",
            severity: Severity::Error,
            raise: |_, tree| edit(tree, &rust("rules.md"), "subgroup: rust", "subgroup: cli"),
            miss: |_, tree| edit(tree, &rust("rules.md"), "title: Rust", "title: Rust source"),
        },
        Case {
            code: "subgroup_layout",
            severity: Severity::Error,
            raise: |_, tree| {
                tree.files.remove(&rust("exemplars.md"));
            },
            miss: |_, tree| edit(tree, &rust("exemplars.md"), "meets R3", "meets R3 and R1"),
        },
        Case {
            code: "rule_two_places",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    &rust("rules.md"),
                    "- **R3.**",
                    "- **R2.** A second R2.\n- **R3.**",
                );
            },
            miss: |_, tree| {
                edit(
                    tree,
                    &rust("rules.md"),
                    "- **R3.**",
                    "- **R4.** A new rule.\n- **R3.**",
                );
            },
        },
        Case {
            code: "realizes_invalid",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    &facts(STD02),
                    "realizes = [\"R1\"]",
                    "realizes = [\"R9\"]",
                )
            },
            miss: |_, tree| {
                edit(
                    tree,
                    &facts(STD02),
                    "realizes = [\"R1\"]",
                    "realizes = [\"R2\"]",
                )
            },
        },
        Case {
            code: "forward_invalid",
            severity: Severity::Error,
            raise: |config, _| {
                config_edit(config, "R1 = [\"STD-01 §R1\"]", "R1 = [\"STD-01 §R9\"]")
            },
            miss: |config, _| config_edit(config, "R1 = [\"STD-01 §R1\"]", "R1 = [\"STD-01 §R2\"]"),
        },
        Case {
            code: "concern_missing",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    &main(STD02),
                    "concern: \"Can a reader find the work each TODO leaves?\"\n",
                    "",
                );
            },
            miss: |_, tree| {
                edit(
                    tree,
                    &main(STD02),
                    "concern: \"Can a reader find the work each TODO leaves?\"",
                    "concern: Is the work a TODO leaves tracked?",
                );
            },
        },
        Case {
            code: "realizes_stale",
            severity: Severity::Note,
            raise: |config, tree| {
                r1_changed(config, tree);
                edit(
                    tree,
                    &facts(STD02),
                    "added = { version = 2, date = \"2026-03-20\" }",
                    "added = { version = 1, date = \"2026-02-15\" }",
                );
            },
            miss: r1_changed,
        },
        Case {
            code: "forward_cycle",
            severity: Severity::Error,
            raise: |config, _| {
                config_edit(config, "R1 = [\"STD-01 §R1\"]", "R1 = [\"STD-03 §R2\"]");
                config_edit(config, "R2 = [\"CP-1\"]", "R2 = [\"STD-03 §R1\"]");
            },
            miss: |config, _| config_edit(config, "R1 = [\"STD-01 §R1\"]", "R1 = [\"STD-03 §R2\"]"),
        },
        Case {
            code: "script_parts",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    &facts(STD02),
                    "subgroup = \"rust\"",
                    "subgroup = \"rust\"\nscript = \"checks/todo-item.sh\"",
                );
            },
            miss: |_, tree| {
                edit(
                    tree,
                    &facts(STD02),
                    "refs = [\"other-canon@4f2a9c1\"]",
                    "refs = [\"other-canon@4f2a9c1\"]\nscript = \"checks/todo-item.sh\"",
                );
            },
        },
        Case {
            code: "index_stale",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(tree, &listing_of(STD02), "- R2 · review", "- R2 · local");
            },
            miss: |_, tree| {
                edit(tree, &listing_of(STD02), "generator 4:", "generator 5:");
                edit(tree, &listing_of(STD02), "- R2 · review", "- R2 · local");
            },
        },
        Case {
            code: "principles_invalid",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    principle::FILE,
                    "## Retired",
                    "- **CP-1. Said twice.** Again.\n\n## Retired",
                );
            },
            miss: |_, tree| {
                edit(
                    tree,
                    principle::FILE,
                    "## Retired",
                    "- **CP-5. Said once.** New.\n\n## Retired",
                );
            },
        },
        Case {
            code: "refines_invalid",
            severity: Severity::Error,
            raise: |_, tree| {
                edit(
                    tree,
                    &facts(STD01),
                    "refines = [\"CP-1\"]",
                    "refines = [\"CP-2\"]",
                )
            },
            miss: |_, tree| {
                edit(
                    tree,
                    &facts(STD01),
                    "refines = [\"CP-1\"]",
                    "refines = [\"CP-4\"]",
                )
            },
        },
        Case {
            code: "subgroup_small",
            severity: Severity::Warning,
            raise: |config, _| config_edit(config, "subgroup_min = 1", "subgroup_min = 2"),
            miss: |config, _| config_edit(config, "subgroup_min = 1", "subgroup_min = 0"),
        },
        Case {
            code: "standard_small",
            severity: Severity::Warning,
            raise: |config, _| config_edit(config, "standard_min = 2", "standard_min = 4"),
            miss: |config, _| config_edit(config, "standard_min = 2", "standard_min = 3"),
        },
    ]
}

/// The path of `id`'s `STD-nn.md`, `id` a fixture directory.
fn main(directory: &str) -> String {
    format!("{directory}/{}.md", &directory[..6])
}

/// The path of `id`'s `rules.toml`.
fn facts(directory: &str) -> String {
    format!("{directory}/{}", index::FILE)
}

/// The path of `id`'s `INDEX.md`.
fn listing_of(directory: &str) -> String {
    format!("{directory}/{}", listing::FILE)
}

/// The path of a file of STD-02's `rust/` subgroup.
fn rust(name: &str) -> String {
    format!("{STD02}/rust/{name}")
}

/// Mark STD-02's R1 changed in v2.
fn r1_changed(_: &mut String, tree: &mut Tree) {
    edit(
        tree,
        &facts(STD02),
        "script = \"checks/todo-item.sh\"",
        "script = \"checks/todo-item.sh\"\nchanged = { version = 2, date = \"2026-03-20\" }",
    );
}

#[test]
fn the_fixture_reads_clean_with_each_rule_in_its_part() {
    let (config, tree) = fixture();

    let report = lint::canon(&config, &tree);

    assert!(report.problems.is_empty(), "{:#?}", report.problems);
    let placed = |directory: &str| {
        part::parts(&tree, directory, &main(directory)[directory.len() + 1..])
            .iter()
            .flat_map(|part| {
                part.rules
                    .iter()
                    .map(|bullet| (bullet.number, part.name().to_owned()))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let common = |numbers: &[u32]| {
        numbers
            .iter()
            .map(|number| (*number, "common".to_owned()))
            .collect::<Vec<_>>()
    };
    let mut std02 = common(&[1, 2]);
    std02.push((3, "rust".to_owned()));
    assert_eq!(placed(STD01), common(&[1, 2, 4, 3]));
    assert_eq!(placed(STD02), std02);
    let facts = index::parse_facts(&tree.text(&facts(STD02)).unwrap()).unwrap();
    assert_eq!(facts.reach[&3].subgroup.as_deref(), Some("rust"));
    assert_eq!(
        facts
            .reach
            .get(&1)
            .and_then(|reach| reach.subgroup.as_deref()),
        None
    );
    let standards: Vec<(&str, usize)> = report
        .standards
        .iter()
        .map(|standard| (standard.id.as_str(), standard.live))
        .collect();
    assert_eq!(standards, [("STD-01", 3), ("STD-02", 3)]);
}

#[test]
fn a_subgroup_whose_key_the_vocabulary_lacks_is_refused() {
    let (config, mut tree) = fixture();
    rename_subgroup(&mut tree, "go");

    let report = lint::canon(&config, &tree);

    let refused = with_code(&report.problems, "subgroup_unknown_key");
    assert_eq!(refused.len(), 1, "{:#?}", report.problems);
    assert_eq!(refused[0].severity, Severity::Error);
    assert_eq!(
        refused[0].message,
        "STD-02-todo-comments/go: \"go\" is not a [profile] key of vocabulary.toml, so it names no subgroup"
    );
}

#[test]
fn retired_subgroups_skip_subgroup_small_while_active_ones_warn() {
    let (mut config, tree) = fixture();
    config_edit(&mut config, "subgroup_min = 1", "subgroup_min = 2");
    let report = lint::canon(&config, &tree);
    let warned = with_code(&report.problems, "subgroup_small");
    assert_eq!(warned.len(), 1, "{:#?}", report.problems);
    assert_eq!(warned[0].severity, Severity::Warning);

    let (config, mut tree) = fixture();
    edit(
        &mut tree,
        &rust("rules.md"),
        "status: active",
        "status: retired",
    );
    edit(
        &mut tree,
        &rust("rules.md"),
        "- **R3.**",
        "- **R3.** *Retired in v3.* Merged into R1.",
    );
    let report = lint::canon(&config, &tree);
    assert!(
        with_code(&report.problems, "subgroup_small").is_empty(),
        "{:#?}",
        report.problems
    );
}

#[test]
fn each_canon_code_fires_on_its_break_and_not_on_a_near_miss() {
    for case in canon_cases() {
        let (mut config, mut tree) = fixture();
        (case.raise)(&mut config, &mut tree);
        let raised = lint::canon(&config, &tree);
        let found = with_code(&raised.problems, case.code);
        assert!(
            !found.is_empty(),
            "{}: not raised: {:#?}",
            case.code,
            raised.problems
        );
        assert!(
            found
                .iter()
                .all(|problem| problem.severity == case.severity),
            "{}: {found:#?}",
            case.code
        );

        let (mut config, mut tree) = fixture();
        (case.miss)(&mut config, &mut tree);
        let missed = lint::canon(&config, &tree);
        assert!(
            with_code(&missed.problems, case.code).is_empty(),
            "{}: raised on the near miss: {:#?}",
            case.code,
            missed.problems
        );
    }
}

#[test]
fn a_format_one_reader_refuses_format_two_by_name() {
    let (config, _) = fixture();

    let refusal = config::parse(&config).unwrap_err();

    assert_eq!(refusal.code(), "format_unsupported");
    assert_eq!(
        refusal.message(),
        "canon.toml: format 2 is not supported; this tool needs format 1"
    );
}

#[test]
fn a_format_two_key_in_a_format_one_canon_stays_unknown() {
    let (config, tree) = fixture();
    let one = config
        .replace("format = 2", "format = 1")
        .replace(", rules = { R1 = [\"STD-01 §R1\"], R2 = [\"CP-1\"] }", "");

    let report = lint::canon(&one, &tree);

    let invalid = with_code(&report.problems, "config_invalid");
    assert_eq!(invalid.len(), 1, "{:#?}", report.problems);
    assert!(
        invalid[0].message.contains("charter"),
        "{}",
        invalid[0].message
    );
}

#[test]
fn principle_citations_parse_and_resolve_against_the_principles() {
    let principles = fixture_principles();

    let reading = cite::read("See CP-4 and CP-4@1; CP-99 and CP-2@2 too. NOTCP-4 is a word.");

    let cited: Vec<(&str, Option<&str>)> = reading
        .principles
        .iter()
        .map(|cited| (cited.number.as_str(), cited.version.as_deref()))
        .collect();
    assert_eq!(
        cited,
        [
            ("4", None),
            ("4", Some("1")),
            ("99", None),
            ("2", Some("2"))
        ]
    );
    let resolved: Vec<Resolved> = reading
        .principles
        .iter()
        .map(|cited| principles.resolve(&cited.number, cited.version.as_deref()))
        .collect();
    let live = Resolved::Live {
        number: 4,
        title: "Track what is left".to_owned(),
    };
    assert_eq!(resolved[0], live);
    assert_eq!(resolved[1], live);
    assert_eq!(resolved[2], Resolved::Unknown);
    assert_eq!(
        resolved[3],
        Resolved::Retired {
            number: 2,
            into: vec![1],
        }
    );
}

#[test]
fn an_adopter_record_with_a_profile_a_decline_and_a_debt_reads_clean() {
    let parsed = config::read(ADOPTER).unwrap();
    let record = parsed.adopt.unwrap();

    let report = lint::canon(ADOPTER, &Tree::default());

    assert!(report.problems.is_empty(), "{:#?}", report.problems);
    assert_eq!(
        record.profile,
        Some(vec!["cli".to_owned(), "rust".to_owned()])
    );
    assert_eq!(record.declined[0].version, Some(2));
    let debt = &record.deviation[0];
    assert_eq!(debt.kind.as_deref(), Some("debt"));
    assert_eq!(
        debt.scope.as_deref(),
        Some("The release commits the version bump writes.")
    );
    assert_eq!(debt.until.as_deref(), Some("2027-01-31"));
    assert!(adopter::profile_keys(&record, &fixture_vocabulary()).is_empty());
}

#[test]
fn a_deviation_with_no_decision_is_refused() {
    let record = ADOPTER.replace(
        "decision = \"docs/design/history/4_decisions.md#long-subjects\"\n",
        "",
    );

    let report = lint::canon(&record, &Tree::default());

    let refused = with_code(&report.problems, "deviation_invalid");
    assert_eq!(refused.len(), 1, "{:#?}", report.problems);
    assert_eq!(
        refused[0].message,
        "canon.toml: [[adopt.deviation]] STD-01@3 §R1: has no decision; a deviation names the decision that allows it"
    );
}

#[test]
fn each_record_code_fires_on_its_break_and_not_on_a_near_miss() {
    let lints = |text: &str, code: &str| {
        !with_code(&lint::canon(text, &Tree::default()).problems, code).is_empty()
    };
    assert!(lints(
        &ADOPTER.replace(
            "reason = \"The repository tracks no work in comments.\"\n",
            ""
        ),
        "declined_invalid"
    ));
    assert!(!lints(
        &ADOPTER.replace("version = 2", "version = 3"),
        "declined_invalid"
    ));
    assert!(lints(
        &ADOPTER.replace("kind = \"debt\"", "kind = \"waiver\"\nfrom = \"\""),
        "deviation_invalid"
    ));
    assert!(!lints(
        &ADOPTER.replace("kind = \"debt\"", "kind = \"waiver\""),
        "deviation_invalid"
    ));

    let vocabulary = fixture_vocabulary();
    let codes = |problems: &[Problem]| {
        problems
            .iter()
            .map(|problem| problem.code)
            .collect::<Vec<_>>()
    };
    let unknown = adopter_with("profile = [\"cli\", \"rust\"]", "profile = [\"go\"]");
    assert_eq!(
        codes(&adopter::profile_keys(&unknown, &vocabulary)),
        ["profile_unknown"]
    );
    let alias = adopter_with("profile = [\"cli\", \"rust\"]", "profile = [\"rs\"]");
    assert!(adopter::profile_keys(&alias, &vocabulary).is_empty());

    let record = adopt(ADOPTER);
    let files = vec!["src/main.rs".to_owned()];
    let cli_only = adopter_with("profile = [\"cli\", \"rust\"]", "profile = [\"cli\"]");
    assert_eq!(
        codes(&adopter::undeclared(&cli_only, &vocabulary, &files)),
        ["profile_undeclared"]
    );
    assert!(adopter::undeclared(&record, &vocabulary, &files).is_empty());

    let decisions = |text: &'static str| {
        move |path: &str| path.starts_with("docs/design/").then(|| text.to_owned())
    };
    let found = adopter::decisions(
        &record,
        decisions("## Long subjects\n\n## No TODO comments\n"),
    );
    assert!(found.is_empty(), "{found:#?}");
    let missing = adopter::decisions(&record, decisions("## Long subjects\n"));
    assert_eq!(codes(&missing), ["deviation_decision_missing"]);

    let [profile, declined] = adopter::check_record(&record);
    assert_eq!(profile, "# canon profile: cli rust");
    assert_eq!(declined, "# canon declined: STD-02");
    let fresh = format!("#!/bin/sh\n{profile}\n{declined}\n");
    assert!(adopter::checks_stale(&record, &fresh).is_none());
    let stale = fresh.replace("cli rust", "rust");
    assert_eq!(
        adopter::checks_stale(&record, &stale).map(|problem| problem.code),
        Some("checks_stale")
    );

    let today = "2027-02-01";
    assert_eq!(
        codes(&adopter::debts(&record, today, &BTreeSet::new())),
        ["debt_due"]
    );
    assert!(adopter::debts(&record, "2027-01-31", &BTreeSet::new()).is_empty());
    let tasked = adopter_with("until = \"2027-01-31\"", "until = \"TASK-7\"");
    let closed: BTreeSet<String> = ["TASK-7".to_owned()].into();
    assert_eq!(
        codes(&adopter::debts(&tasked, today, &closed)),
        ["debt_due"]
    );
    assert!(adopter::debts(&tasked, today, &BTreeSet::new()).is_empty());
}

#[test]
fn each_code_against_the_canon_fires_on_its_break_and_not_on_a_near_miss() {
    let view = fixture_view();
    let everything: BTreeSet<String> = ["cli".to_owned(), "rust".to_owned()].into();
    let codes = |record: &Adopt| {
        adopter::against_canon(record, &view, &everything)
            .into_iter()
            .map(|problem| problem.code)
            .collect::<Vec<_>>()
    };
    let record = adopt(ADOPTER);
    assert!(codes(&record).is_empty(), "{:?}", codes(&record));

    let retired = adopter_with(
        "standards = [\"STD-01\"]",
        "standards = [\"STD-01\", \"STD-03\"]",
    );
    assert_eq!(codes(&retired), ["standard_retired"]);
    let message = &adopter::against_canon(&retired, &view, &everything)[0].message;
    assert_eq!(
        message,
        "canon.toml: [adopt] standards lists STD-03, which the canon retired: R1 to STD-01 §R1; R2 to CP-1"
    );

    let undecided = adopter_with("standard = \"STD-02\"", "standard = \"STD-09\"");
    assert_eq!(codes(&undecided), ["unreviewed_standard"]);

    let behind = adopter_with("version = 2", "version = 1");
    assert_eq!(codes(&behind), ["decline_due"]);
    let common_only: BTreeSet<String> = ["cli".to_owned()].into();
    assert!(adopter::against_canon(&behind, &view, &common_only).is_empty());

    let forwarded = adopter_with("rule = \"STD-01@3 §R1\"", "rule = \"STD-03@1 §R1\"");
    assert_eq!(codes(&forwarded), ["deviation_forwarded"]);
    let merged = adopter_with("rule = \"STD-01@3 §R1\"", "rule = \"STD-01@2 §R2\"");
    assert_eq!(codes(&merged), ["deviation_forwarded"]);
    let lapsed = adopter_with("rule = \"STD-01@3 §R1\"", "rule = \"STD-03@1 §R2\"");
    assert_eq!(codes(&lapsed), ["deviation_lapsed"]);

    let principles = fixture_principles();
    let notes = |text: &str| {
        adopter::citations("AGENTS.md", text, &view, Some(&principles))
            .into_iter()
            .map(|problem| (problem.code, problem.message))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        notes("Cites STD-01 §R2, STD-03 §R2 and CP-2."),
        [
            (
                "citation_forwarded",
                "AGENTS.md: STD-01 §R2 is retired; it ends in STD-01 §R4".to_owned()
            ),
            (
                "citation_forwarded",
                "AGENTS.md: STD-03 §R2 is retired; no rule replaces it; it gave way to CP-1"
                    .to_owned()
            ),
            (
                "citation_forwarded",
                "AGENTS.md: CP-2 is retired; it ends in CP-1".to_owned()
            ),
        ]
    );
    assert!(notes("Cites STD-01 §R4, STD-02 §R3 and CP-4.").is_empty());
}

#[test]
fn the_fixture_indexes_are_what_the_generator_writes() {
    let (_, tree) = fixture();
    for directory in [STD01, STD02] {
        let rules_file = format!("{}.md", &directory[..6]);
        let parts = part::parts(&tree, directory, &rules_file);
        let facts = index::parse_facts(&tree.text(&facts(directory)).unwrap()).unwrap();

        let fresh = listing::render(&directory[..6], &parts, &facts);

        assert_eq!(
            tree.text(&listing_of(directory)).unwrap(),
            fresh,
            "{directory}"
        );
        assert_eq!(listing::generator(&fresh), Some(listing::GENERATOR));
    }
}

/// The fixture with STD-02's R2 naming a literal asterisk in a code span,
/// and its `INDEX.md` set to `index`.
fn asterisk_canon(index: impl FnOnce(&str) -> String) -> (String, Tree) {
    let (config, mut tree) = fixture();
    edit(
        &mut tree,
        &main(STD02),
        "A TODO SHOULD say what is left in one sentence.",
        "A TODO SHOULD say what is left, never `*` alone.",
    );
    let parts = part::parts(&tree, STD02, &main(STD02)[STD02.len() + 1..]);
    let facts = index::parse_facts(&tree.text(&facts(STD02)).unwrap()).unwrap();
    let fresh = listing::render(&STD02[..6], &parts, &facts);
    put(&mut tree, &listing_of(STD02), &index(&fresh));
    (config, tree)
}

#[test]
fn an_index_the_previous_generator_wrote_is_not_stale_after_an_upgrade() {
    // Generator 1 dropped the `*` inside the code span and left it empty.
    let (config, tree) = asterisk_canon(|fresh| {
        let old = fresh.replacen("generator 4:", "generator 1:", 1).replacen(
            "never `*` alone",
            "never `` alone",
            1,
        );
        assert_ne!(old, fresh);
        old
    });

    let report = lint::canon(&config, &tree);

    assert!(
        with_code(&report.problems, "index_stale").is_empty(),
        "{:#?}",
        report.problems
    );
}

/// The fixture with STD-02's R2 reading `Keep secrets out of envs. Next.`,
/// and its `INDEX.md` set to `index`.
fn envs_canon(index: impl FnOnce(&str) -> String) -> (String, Tree) {
    let (config, mut tree) = fixture();
    edit(
        &mut tree,
        &main(STD02),
        "A TODO SHOULD say what is left in one sentence.",
        "Keep secrets out of envs. Next.",
    );
    let parts = part::parts(&tree, STD02, &main(STD02)[STD02.len() + 1..]);
    let facts = index::parse_facts(&tree.text(&facts(STD02)).unwrap()).unwrap();
    let fresh = listing::render(&STD02[..6], &parts, &facts);
    put(&mut tree, &listing_of(STD02), &index(&fresh));
    (config, tree)
}

#[test]
fn a_generator_3_envs_index_stays_valid_and_the_current_generator_reports_stale() {
    let parent_line = "- R2 · review · Keep secrets out of envs. Next.";
    let corrected = "- R2 · review · Keep secrets out of envs.";

    let (config, tree) = envs_canon(str::to_owned);
    let fresh = tree.text(&listing_of(STD02)).unwrap();
    assert_eq!(listing::generator(&fresh), Some(listing::GENERATOR));
    assert!(fresh.lines().any(|line| line == corrected), "{fresh}");
    assert!(lint::canon(&config, &tree).problems.is_empty());

    // Generator 3 matched `vs` as a suffix of `envs`, so the index it wrote
    // for this rule kept the following sentence.
    let (config, tree) = envs_canon(|fresh| {
        let old = fresh
            .replacen(
                &format!("generator {}:", listing::GENERATOR),
                "generator 3:",
                1,
            )
            .replacen(corrected, parent_line, 1);
        assert_ne!(old, fresh);
        assert_eq!(listing::generator(&old), Some(3));
        assert!(old.lines().any(|line| line == parent_line), "{old}");
        old
    });
    let report = lint::canon(&config, &tree);
    assert!(
        with_code(&report.problems, "index_stale").is_empty(),
        "{:#?}",
        report.problems
    );

    let (config, tree) = envs_canon(|fresh| fresh.replacen(corrected, parent_line, 1));
    assert_eq!(
        listing::generator(&tree.text(&listing_of(STD02)).unwrap()),
        Some(listing::GENERATOR)
    );
    let report = lint::canon(&config, &tree);
    assert_eq!(
        with_code(&report.problems, "index_stale").len(),
        1,
        "{:#?}",
        report.problems
    );
}

#[test]
fn a_fresh_index_keeps_the_literal_asterisk_and_a_changed_one_is_stale() {
    let (config, tree) = asterisk_canon(str::to_owned);
    let text = tree.text(&listing_of(STD02)).unwrap();
    assert!(text.contains("never `*` alone."), "{text}");
    assert_eq!(listing::generator(&text), Some(listing::GENERATOR));
    assert!(lint::canon(&config, &tree).problems.is_empty());

    let (config, tree) = asterisk_canon(|fresh| fresh.replacen("never `*` alone", "never ``", 1));

    let report = lint::canon(&config, &tree);
    assert_eq!(
        with_code(&report.problems, "index_stale").len(),
        1,
        "{:#?}",
        report.problems
    );
}

/// The fixture's `directory` listing with `from` replaced by `to` in its
/// rules file, as the generator writes it.
fn listing_after(directory: &str, from: &str, to: &str) -> String {
    let (_, mut tree) = fixture();
    edit(&mut tree, &main(directory), from, to);
    let parts = part::parts(&tree, directory, &main(directory)[directory.len() + 1..]);
    let facts = index::parse_facts(&tree.text(&facts(directory)).unwrap()).unwrap();
    listing::render(&directory[..6], &parts, &facts)
}

#[test]
fn a_rule_summary_keeps_a_multi_backtick_span_that_holds_a_sentence_stop() {
    let text = listing_after(
        STD02,
        "A TODO SHOULD say what is left in one sentence.",
        "Use ``*. txt`` here. Next.",
    );

    assert!(
        text.lines()
            .any(|line| line == "- R2 · review · Use ``*. txt`` here."),
        "{text}"
    );
}

#[test]
fn a_principle_summary_keeps_a_double_asterisk_in_code_and_drops_the_bold_title() {
    let text = listing_after(
        STD01,
        "- **P1.** The history is read more often than it is written.",
        "- **P1. A literal `**` stays.** The history is read.",
    );

    assert!(
        text.lines()
            .any(|line| line == "- P1 · A literal `**` stays."),
        "{text}"
    );
}

#[test]
fn an_escaped_backtick_outside_code_leaves_a_later_span_whole() {
    let text = listing_after(
        STD02,
        "A TODO SHOULD say what is left in one sentence.",
        r"Use \` then `*` here. Next.",
    );

    assert!(
        text.lines()
            .any(|line| line == r"- R2 · review · Use \` then `*` here."),
        "{text}"
    );
}

#[test]
fn a_python_script_is_a_script_in_format_two_and_other_names_are_not() {
    let (config, mut tree) = fixture();
    let shell = format!("{STD02}/checks/todo-item.sh");
    let file = tree.files.remove(&shell).unwrap();
    tree.files
        .insert(format!("{STD02}/checks/todo-item.py"), file);
    edit(
        &mut tree,
        &facts(STD02),
        "checks/todo-item.sh",
        "checks/todo-item.py",
    );
    assert_eq!(lint::canon(&config, &tree).problems, Vec::new());

    let mut missing = tree.clone();
    missing
        .files
        .remove(&format!("{STD02}/checks/todo-item.py"));
    let unused = tree
        .clone()
        .with(&format!("{STD02}/checks/spare.py"), b"x\n");
    let other = tree.with(&format!("{STD02}/checks/spare.rb"), b"x\n");
    let codes = |tree: &Tree| -> Vec<&'static str> {
        lint::canon(&config, tree)
            .problems
            .iter()
            .map(|problem| problem.code)
            .collect()
    };
    assert!(codes(&missing).contains(&"script_missing"));
    assert!(codes(&unused).contains(&"script_unused"));
    assert!(codes(&other).contains(&"layout_extra"));
}

#[test]
fn a_rule_gap_records_whether_the_missing_numbers_are_rules_or_principles() {
    let (config, mut tree) = fixture();
    let main = format!("{STD01}/STD-01.md");
    edit(&mut tree, &main, "- **P1.**", "- **P3.**");
    edit(&mut tree, &facts(STD01), "[P1]", "[P3]");
    edit(&mut tree, &main, "- **R3.**", "- **R5.**");
    edit(&mut tree, &facts(STD01), "[R3]", "[R5]");
    edit(
        &mut tree,
        &format!("{STD01}/why.md"),
        "- **R3.**",
        "- **R5.**",
    );
    edit(&mut tree, &format!("{STD01}/checks.md"), "| R3 |", "| R5 |");
    let report = lint::canon(&config, &tree);
    let gaps: Vec<&Problem> = report
        .problems
        .iter()
        .filter(|problem| problem.code == "rule_gap")
        .collect();
    let series = |marker: &str| {
        gaps.iter()
            .find(|problem| problem.message.contains(marker))
            .map(|problem| problem.series)
    };
    assert_eq!(series("P1 to P2"), Some(Some(lint::GapSeries::Principle)));
    assert_eq!(series("R3 is"), Some(Some(lint::GapSeries::Rule)));
    assert!(
        gaps.iter()
            .any(|problem| problem.principle_number_gap() && problem.message.contains("P1 to P2"))
    );
    assert!(gaps.iter().any(|problem| {
        !problem.principle_number_gap()
            && problem.series == Some(lint::GapSeries::Rule)
            && problem.message.contains("R3 is")
    }));
}

/// Build a format 2 canon where `STD-03` was retired at `until = 4` (with
/// `R1`, `R2`, `P1` mapped) and then reissued at version 5 (renumbered from
/// `STD-04`), with optional retired rules on the reissued `STD-03`.
fn reissued_canon(reissued_rules: &str, retired_r1: &str, retired_p1: &str) -> (String, Tree) {
    let (mut config, mut tree) = fixture();
    config_edit(
        &mut config,
        "retired = [{ id = \"STD-03\", into = \"STD-01\", rules = { R1 = [\"STD-01 §R1\"], R2 = [\"CP-1\"] } }]",
        &format!(
            "retired = [\
                {{ id = \"STD-03\", into = \"STD-01\", until = 4, \
                   rules = {{ R1 = {retired_r1}, R2 = [], P1 = {retired_p1} }}, \
                   relocated = {{ R1 = \"docs/legacy-r1.md\", P1 = \"docs/legacy-p1.md\" }} }},\
                {{ id = \"STD-05\", into = \"STD-03\", \
                   rules = {{ R1 = [\"STD-03@2 §R1\"], R2 = [\"STD-03@2 §P1\"] }} }}\
            ]\n\n[canon.renumbering]\ndate = \"2027-01-14\"\nmap = {{ \"STD-04\" = \"STD-03\" }}"
        ),
    );
    put(
        &mut tree,
        "STD-03-reissued/STD-03.md",
        "---\nid: STD-03-reissued\ntitle: Reissued standard\nsummary: \"Reissued after renumbering.\"\n\
         tags: [standard]\nversion: 5\nstatus: active\nconcern: \"Does reissued STD-03 hold?\"\n\
         created_date: 2027-01-14\nupdated_date: 2027-01-14\nlast_validated: 2027-01-14\n\
         binds:\n  tags: [git]\n  globs: []\n---\n\n# Reissued\n\n## Principles\n\n\
         - **P1.** Keep history clear.\n\n## Rules\n\n### Core\n\n\
         - **R1.** First reissued rule MUST hold.\n\
         - **R2.** Second reissued rule MUST hold.\n\n## Applies to\n\n`universal`.\n",
    );
    put(&mut tree, "STD-03-reissued/rules.toml", reissued_rules);
    (config, tree)
}

#[test]
fn reissued_retired_version_targets_normalize_for_cycles_and_view() {
    let moved_rules = "[R1]\nstate = \"retired\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\n\
        retired = { version = 6, date = \"2027-01-20\" }\n\
        moved_to = [\"STD-03@2 §R1\"]\norigin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [R2]\nstate = \"live\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\n\
        origin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [P1]\nstate = \"live\"\nadded = { version = 5, date = \"2027-01-14\" }\n";

    // Cycle through a v < until rule target.
    let (cycle_cfg, cycle_tree) =
        reissued_canon(moved_rules, "[\"STD-03 §R1\"]", "[\"STD-01 §R1\"]");
    let cycle_codes: Vec<&'static str> = lint::canon(&cycle_cfg, &cycle_tree)
        .problems
        .into_iter()
        .map(|problem| problem.code)
        .collect();
    assert!(
        cycle_codes.contains(&"forward_cycle"),
        "expected forward_cycle through v < until target, got {cycle_codes:?}"
    );

    // Cycle through a v < until principle target.
    let (p_cycle_cfg, p_cycle_tree) =
        reissued_canon(moved_rules, "[\"STD-01 §R1\"]", "[\"STD-03@2 §P1\"]");
    let p_cycle_codes: Vec<&'static str> = lint::canon(&p_cycle_cfg, &p_cycle_tree)
        .problems
        .into_iter()
        .map(|problem| problem.code)
        .collect();
    assert!(
        p_cycle_codes.contains(&"forward_cycle"),
        "expected forward_cycle through v < until §P target, got {p_cycle_codes:?}"
    );

    // Transitive successors and relocated destinations through v < until hops.
    let (cfg, tree) = reissued_canon(moved_rules, "[\"STD-01 §R1\"]", "[\"STD-01 §R1\"]");
    let canon = config::read(&cfg).unwrap().canon.unwrap();
    let view = lint::view(&canon, &tree);
    assert_eq!(view.until.get("STD-03"), Some(&4));
    assert_eq!(
        view.forward.get("STD-03 §R1").map(Vec::as_slice),
        Some(["STD-01 §R1".to_owned()].as_slice())
    );
    assert_eq!(
        view.relocated.get("STD-03 §R1").map(Vec::as_slice),
        Some(["docs/legacy-r1.md".to_owned()].as_slice())
    );
    assert_eq!(
        view.forward.get("STD-05 §R1").map(Vec::as_slice),
        Some(["STD-01 §R1".to_owned()].as_slice())
    );
    assert_eq!(
        view.relocated.get("STD-05 §R1").map(Vec::as_slice),
        Some(["docs/legacy-r1.md".to_owned()].as_slice())
    );
    assert_eq!(
        view.forward.get("STD-05 §R2").map(Vec::as_slice),
        Some(["STD-01 §R1".to_owned()].as_slice())
    );
    assert_eq!(
        view.relocated.get("STD-05 §R2").map(Vec::as_slice),
        Some(["docs/legacy-p1.md".to_owned()].as_slice())
    );
}

#[test]
fn adopter_checks_resolve_reissued_versions_against_until() {
    let profile: BTreeSet<String> = ["cli".to_owned(), "rust".to_owned()].into();
    let principles = fixture_principles();
    let deviation_record = |rule: &str| {
        adopt(&format!(
            "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\n\
             standards = [\"STD-01\", \"STD-03\"]\nprofile = [\"cli\", \"rust\"]\n\n\
             [[adopt.deviation]]\nrule = \"{rule}\"\n\
             decision = \"docs/d.md#a\"\n"
        ))
    };
    let deviation_findings = |view: &View, rule: &str| -> Vec<(&'static str, String)> {
        adopter::against_canon(&deviation_record(rule), view, &profile)
            .into_iter()
            .filter(|problem| problem.code.starts_with("deviation_"))
            .map(|problem| (problem.code, problem.message))
            .collect()
    };
    let cite_notes = |view: &View, text: &str| -> Vec<String> {
        adopter::citations("docs/guide.md", text, view, Some(&principles))
            .into_iter()
            .map(|problem| problem.message)
            .collect()
    };

    // Subcase A: reissued STD-03 has live R1, R2, P1.
    let live_rules = "[R1]\nstate = \"live\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\norigin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [R2]\nstate = \"live\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\norigin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [P1]\nstate = \"live\"\nadded = { version = 5, date = \"2027-01-14\" }\n";
    let (live_cfg, live_tree) = reissued_canon(live_rules, "[\"STD-01 §R1\"]", "[\"CP-1\"]");
    let live_view = lint::view(&config::read(&live_cfg).unwrap().canon.unwrap(), &live_tree);

    let r1_old = deviation_findings(&live_view, "STD-03@2 §R1");
    assert_eq!(r1_old.len(), 1, "{r1_old:?}");
    assert_eq!(r1_old[0].0, "deviation_forwarded");
    assert!(r1_old[0].1.contains("STD-01 §R1"), "{}", r1_old[0].1);

    let r2_at_until = deviation_findings(&live_view, "STD-03@4 §R2");
    assert_eq!(r2_at_until.len(), 1, "{r2_at_until:?}");
    assert_eq!(r2_at_until[0].0, "deviation_lapsed");

    assert!(deviation_findings(&live_view, "STD-03@5 §R1").is_empty());

    assert_eq!(
        cite_notes(
            &live_view,
            "STD-03@2 §R1, STD-03@4 §R2, STD-03@4 §P1, STD-03@5 §R1, STD-03 §R1"
        ),
        [
            "docs/guide.md: STD-03@4 §R1 is retired; it ends in STD-01 §R1",
            "docs/guide.md: STD-03@4 §R2 is retired; nothing took it over",
            "docs/guide.md: STD-03@4 §P1 is retired; no rule replaces it; it gave way to CP-1",
        ]
    );

    // Subcase B: reissued STD-03 retired R1 -> STD-01 §R4 and R2 -> STD-01 §R3.
    let retired_rules = "[R1]\nstate = \"retired\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\n\
        retired = { version = 6, date = \"2027-01-20\" }\n\
        moved_to = [\"STD-01 §R4\"]\norigin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [R2]\nstate = \"retired\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\n\
        retired = { version = 6, date = \"2027-01-20\" }\n\
        moved_to = [\"STD-01 §R3\"]\norigin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [P1]\nstate = \"live\"\nadded = { version = 5, date = \"2027-01-14\" }\n";
    let (ret_cfg, ret_tree) = reissued_canon(retired_rules, "[\"STD-01 §R1\"]", "[\"CP-1\"]");
    let ret_view = lint::view(&config::read(&ret_cfg).unwrap().canon.unwrap(), &ret_tree);

    let r1_old_ret = deviation_findings(&ret_view, "STD-03@2 §R1");
    assert_eq!(r1_old_ret.len(), 1, "{r1_old_ret:?}");
    assert_eq!(r1_old_ret[0].0, "deviation_forwarded");
    assert!(
        r1_old_ret[0].1.contains("STD-01 §R1"),
        "{}",
        r1_old_ret[0].1
    );

    let r2_old_ret = deviation_findings(&ret_view, "STD-03@4 §R2");
    assert_eq!(r2_old_ret.len(), 1, "{r2_old_ret:?}");
    assert_eq!(r2_old_ret[0].0, "deviation_lapsed");

    let r1_new_ret = deviation_findings(&ret_view, "STD-03@5 §R1");
    assert_eq!(r1_new_ret.len(), 1, "{r1_new_ret:?}");
    assert_eq!(r1_new_ret[0].0, "deviation_forwarded");
    assert!(
        r1_new_ret[0].1.contains("STD-01 §R4"),
        "{}",
        r1_new_ret[0].1
    );

    assert_eq!(
        cite_notes(
            &ret_view,
            "STD-03@2 §R1, STD-03@4 §P1, STD-03@5 §R1, STD-03 §R1"
        ),
        [
            "docs/guide.md: STD-03@4 §R1 is retired; it ends in STD-01 §R1",
            "docs/guide.md: STD-03@4 §P1 is retired; no rule replaces it; it gave way to CP-1",
            "docs/guide.md: STD-03 §R1 is retired; it ends in STD-01 §R4",
            "docs/guide.md: STD-03 §R1 is retired; it ends in STD-01 §R4",
        ]
    );
}

#[test]
fn forwarding_cycles_handle_diamond_dag_deep_chain_and_merge_exclusion() {
    // Acyclic diamond DAG of depth 32 (2^32 paths if unmemoized).
    let (mut dag_cfg, dag_tree) = fixture();
    let mut dag_entries = Vec::new();
    for layer in 0..32u32 {
        let first = layer * 2 + 1;
        let second = first + 1;
        let next_first = first + 2;
        let next_second = first + 3;
        dag_entries.push(format!(
            "R{first} = [\"STD-03 §R{next_first}\", \"STD-03 §R{next_second}\"]"
        ));
        dag_entries.push(format!(
            "R{second} = [\"STD-03 §R{next_first}\", \"STD-03 §R{next_second}\"]"
        ));
    }
    dag_entries.push("R65 = [\"STD-01 §R1\"]".to_owned());
    dag_entries.push("R66 = [\"CP-1\"]".to_owned());
    config_edit(
        &mut dag_cfg,
        "rules = { R1 = [\"STD-01 §R1\"], R2 = [\"CP-1\"] }",
        &format!("rules = {{ {} }}", dag_entries.join(", ")),
    );
    let dag_cycles: Vec<_> = lint::canon(&dag_cfg, &dag_tree)
        .problems
        .into_iter()
        .filter(|problem| problem.code == "forward_cycle")
        .collect();
    assert!(dag_cycles.is_empty(), "unexpected cycles: {dag_cycles:?}");

    // Deep acyclic forwarding chain (10_000 nodes; overflows unbounded recursion).
    let (mut chain_cfg, chain_tree) = fixture();
    let chain_len = 10_000usize;
    let mut chain_entries = Vec::with_capacity(chain_len);
    for number in 1..chain_len {
        chain_entries.push(format!("R{number} = [\"STD-03 §R{}\"]", number + 1));
    }
    chain_entries.push(format!("R{chain_len} = [\"STD-01 §R1\"]"));
    config_edit(
        &mut chain_cfg,
        "rules = { R1 = [\"STD-01 §R1\"], R2 = [\"CP-1\"] }",
        &format!("rules = {{ {} }}", chain_entries.join(", ")),
    );
    let chain_cycles: Vec<_> = lint::canon(&chain_cfg, &chain_tree)
        .problems
        .into_iter()
        .filter(|problem| problem.code == "forward_cycle")
        .collect();
    assert!(
        chain_cycles.is_empty(),
        "unexpected cycles: {chain_cycles:?}"
    );

    // Pure merge-only cycle and a non-merge edge entering it are excluded.
    let (mut merge_cfg, mut merge_tree) = fixture();
    config_edit(
        &mut merge_cfg,
        "R1 = [\"STD-01 §R1\"]",
        "R1 = [\"STD-01 §R2\"]",
    );
    edit(
        &mut merge_tree,
        &facts(STD01),
        "[R4]\nstate = \"live\"",
        "[R4]\nstate = \"retired\"\nretired = { version = 3, date = \"2026-03-02\" }\nmerged_into = \"R2\"",
    );
    let merge_cycles: Vec<_> = lint::canon(&merge_cfg, &merge_tree)
        .problems
        .into_iter()
        .filter(|problem| problem.code == "forward_cycle")
        .collect();
    assert!(
        merge_cycles.is_empty(),
        "merge-only cycle should be excluded: {merge_cycles:?}"
    );

    // Mixed merge + non-merge cycle IS reported as forward_cycle.
    let (mixed_cfg, mut mixed_tree) = fixture();
    edit(
        &mut mixed_tree,
        &facts(STD01),
        "[R4]\nstate = \"live\"",
        "[R4]\nstate = \"retired\"\nretired = { version = 3, date = \"2026-03-02\" }\nmoved_to = [\"STD-01 §R2\"]",
    );
    let mixed_cycles: Vec<_> = lint::canon(&mixed_cfg, &mixed_tree)
        .problems
        .into_iter()
        .filter(|problem| problem.code == "forward_cycle")
        .collect();
    assert_eq!(mixed_cycles.len(), 1, "{mixed_cycles:?}");

    // Self-loop on a non-merge edge IS reported as forward_cycle.
    let (mut self_cfg, self_tree) = fixture();
    config_edit(
        &mut self_cfg,
        "R1 = [\"STD-01 §R1\"]",
        "R1 = [\"STD-03 §R1\"]",
    );
    let self_cycles: Vec<_> = lint::canon(&self_cfg, &self_tree)
        .problems
        .into_iter()
        .filter(|problem| problem.code == "forward_cycle")
        .collect();
    assert_eq!(self_cycles.len(), 1, "{self_cycles:?}");
}

#[test]
fn non_regular_entries_under_principles_are_rejected() {
    let (config, base) = fixture();

    // Non-regular principles/why.md is rejected instead of passing lint.
    let mut why = base.clone();
    why.files.insert(
        "principles/why.md".to_owned(),
        File {
            kind: FileKind::Other,
            bytes: Vec::new(),
        },
    );
    let why_problems = lint::canon(&config, &why).problems;
    assert!(
        why_problems.iter().any(|problem| {
            problem.code == "layout_extra" && problem.message.contains("not a regular file")
        }),
        "expected layout_extra for non-regular principles/why.md, got {why_problems:?}"
    );

    // Non-regular principles/CHANGELOG.md is rejected as not a regular file, not missing.
    let mut changelog = base.clone();
    changelog.files.insert(
        principle::CHANGELOG.to_owned(),
        File {
            kind: FileKind::Other,
            bytes: Vec::new(),
        },
    );
    let changelog_problems = lint::canon(&config, &changelog).problems;
    assert!(
        changelog_problems.iter().any(|problem| {
            problem.code == "layout_extra" && problem.message.contains("not a regular file")
        }),
        "expected layout_extra for non-regular principles/CHANGELOG.md, got {changelog_problems:?}"
    );
    assert!(
        !changelog_problems
            .iter()
            .any(|problem| problem.code == "layout_missing"),
        "non-regular CHANGELOG.md must not be reported missing: {changelog_problems:?}"
    );

    // Non-regular principles/principles.md is reported as not a regular file, not missing.
    let mut main_file = base.clone();
    main_file.files.insert(
        principle::FILE.to_owned(),
        File {
            kind: FileKind::Other,
            bytes: Vec::new(),
        },
    );
    let main_problems = lint::canon(&config, &main_file).problems;
    assert!(
        main_problems.iter().any(|problem| {
            problem.code == "principles_invalid" && problem.message.contains("not a regular file")
        }),
        "expected principles_invalid not-a-regular-file for principles/principles.md, got {main_problems:?}"
    );
    assert!(
        !main_problems
            .iter()
            .any(|problem| problem.message.contains("is missing")),
        "non-regular principles.md must not be reported missing: {main_problems:?}"
    );

    // Non-regular unexpected entry under principles/ is also rejected as not a regular file.
    let mut extra = base;
    extra.files.insert(
        "principles/link".to_owned(),
        File {
            kind: FileKind::Other,
            bytes: Vec::new(),
        },
    );
    let extra_problems = lint::canon(&config, &extra).problems;
    assert!(
        extra_problems.iter().any(|problem| {
            problem.code == "layout_extra" && problem.message.contains("not a regular file")
        }),
        "expected layout_extra not-a-regular-file for principles/link, got {extra_problems:?}"
    );
}
