//! `canon foresight` and the lint of `foresight.toml` through the built
//! binary: every shipped question is listed with its answer, a malformed
//! file lists nothing, and `canon lint` fails a rule answer that names a rule
//! the canon lacks. Each test copies `tests/fixture/canon/` into its own temp
//! root.
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test copies the fixture canon, writes foresight.toml and runs the binary"
)]

mod support;

use cw_testkit::Goldens;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{Fixture, text};

/// One answer of each kind, for questions the tool ships.
const ANSWERS: &str = "\
[Q-secrets-1]
rule = \"STD-01 §R1\"

[Q-spending-1]
not_applicable = \"The project spends nothing.\"

[Q-publishing-4]
accepted = \"The release check calls home until a mirror exists.\"
";

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A fixture with a copy of the canon at `canon/`, and `answers` as its
/// `foresight.toml`, beside the standards, when given.
fn canon(answers: Option<&str>) -> (Fixture, PathBuf) {
    let fx = Fixture::new();
    let dir = fx.canon("canon");
    if let Some(answers) = answers {
        std::fs::write(dir.join("standards/foresight.toml"), answers).unwrap();
    }
    (fx, dir)
}

/// The binary with `args`, run in `dir`, so the output names it `.`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(&["--root", "data"]);
    cmd.args(args).current_dir(dir);
    cmd.output().unwrap()
}

/// The `--json` payload of `canon foresight` in `dir`.
fn listed(fx: &Fixture, dir: &Path) -> Value {
    let out = run_in(fx, dir, &["foresight", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn every_question_is_listed_with_its_answer() {
    let (fx, dir) = canon(Some(ANSWERS));
    let json = run_in(&fx, &dir, &["foresight", "--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", text(&json.stderr));
    goldens().assert("output/foresight.json", &text(&json.stdout));
    let payload: Value = serde_json::from_slice(&json.stdout).unwrap();
    let questions = payload["questions"].as_array().unwrap();
    let total = questions.len();
    assert_eq!(payload["answered"], 3);
    assert_eq!(payload["unanswered"], total - 3);
    let answer = |id: &str| {
        questions
            .iter()
            .find(|question| question["id"] == id)
            .cloned()
            .unwrap()
    };
    assert_eq!(answer("Q-secrets-1")["rules"][0], "STD-01 §R1");
    assert_eq!(answer("Q-spending-1")["answer"], "not_applicable");
    assert_eq!(answer("Q-publishing-4")["answer"], "accepted");
    assert_eq!(answer("Q-people-1")["answer"], "unanswered");
    assert_eq!(answer("Q-people-1")["reason"], Value::Null);
    assert_eq!(
        text(&json.stderr),
        format!("{} of {total} questions unanswered\n", total - 3)
    );
    let table = run_in(&fx, &dir, &["foresight", "--format", "table"]);
    goldens().assert("output/foresight.table.txt", &text(&table.stdout));
}

#[test]
fn a_canon_without_foresight_toml_answers_nothing() {
    let (fx, dir) = canon(None);
    let payload = listed(&fx, &dir);
    assert_eq!(payload["answered"], 0);
    let lint = run_in(&fx, &dir, &["lint", "."]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
}

#[test]
fn a_malformed_file_lists_nothing_and_fails_the_lint() {
    let (fx, dir) = canon(Some(
        "[Q-secrets-1]\nrule = \"STD-01 §R1\"\naccepted = \"x\"\n",
    ));
    let out = run_in(&fx, &dir, &["foresight", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "foresight_invalid");
    let lint = run_in(&fx, &dir, &["lint", "--json"]);
    assert_eq!(lint.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    assert_eq!(report["problems"][0]["standard"], "foresight.toml");
    assert_eq!(report["problems"][0]["code"], "foresight_invalid");
}

#[test]
fn a_reason_with_carriage_return_fails_listing_and_lint() {
    for kind in ["accepted", "not_applicable"] {
        let answers = format!("[Q-secrets-1]\n{kind} = \"a\\rb\"\n");
        let (fx, dir) = canon(Some(&answers));

        let listed = run_in(&fx, &dir, &["foresight", "--json"]);
        let lint = run_in(&fx, &dir, &["lint", "--json"]);
        let listing_error: Value = serde_json::from_slice(&listed.stderr).unwrap_or(Value::Null);
        let listing_code = listing_error["code"].as_str().unwrap_or("none");
        let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
        let lint_code = report["problems"][0]["code"].as_str().unwrap_or("none");
        assert_eq!(
            (
                listed.status.code(),
                listing_code,
                lint.status.code(),
                lint_code
            ),
            (Some(1), "foresight_invalid", Some(1), "foresight_invalid"),
            "{kind}: lint stderr {}",
            text(&lint.stderr)
        );
    }
}

#[test]
fn an_answer_id_with_a_line_break_is_escaped_in_foresight_and_lint() {
    let answers = r#"["Q-test\nnext"]
accepted = false
"#;
    let (fx, dir) = canon(Some(answers));

    let listed = run_in(&fx, &dir, &["foresight", "--json"]);
    assert_eq!(code(&listed), "foresight_invalid");
    let listing_error: Value = serde_json::from_slice(&listed.stderr).unwrap();
    let listing_message = listing_error["error"].as_str().unwrap();
    assert!(
        listing_message.contains(r"Q-test\nnext"),
        "{listing_message:?}"
    );
    assert!(
        !listing_message.contains(['\n', '\r']),
        "{listing_message:?}"
    );

    let lint = run_in(&fx, &dir, &["lint", "--json"]);
    assert_eq!(lint.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let problem = &report["problems"][0];
    assert_eq!(problem["code"], "foresight_invalid");
    let lint_message = problem["message"].as_str().unwrap();
    assert!(lint_message.contains(r"Q-test\nnext"), "{lint_message:?}");
    assert!(!lint_message.contains(['\n', '\r']), "{lint_message:?}");
}

#[test]
fn an_unshipped_answer_id_with_a_line_break_is_escaped_in_lint() {
    let answers = r#"["Q-test\nnext"]
accepted = "The risk is one line."
"#;
    let (fx, dir) = canon(Some(answers));
    let lint = run_in(&fx, &dir, &["lint", "--json"]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0]["code"], "foresight_question_unknown");
    let message = problems[0]["message"].as_str().unwrap();
    assert!(message.contains(r"Q-test\nnext"), "{message:?}");
    assert!(!message.contains(['\n', '\r']), "{message:?}");
}

#[test]
fn the_lint_fails_a_rule_answer_naming_a_rule_the_canon_lacks() {
    let (fx, dir) = canon(Some("[Q-secrets-1]\nrule = \"STD-01 §R9\"\n"));
    let lint = run_in(&fx, &dir, &["lint", "--json"]);
    assert_eq!(lint.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0]["code"], "foresight_rule_unknown");
    assert_eq!(
        problems[0]["message"],
        "foresight.toml: [Q-secrets-1] STD-01 §R9 names a rule STD-01 lacks"
    );
    let clean = canon(Some(ANSWERS));
    let lint = run_in(&clean.0, &clean.1, &["lint", "."]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
}

#[test]
fn lint_ignores_unresolved_rule_citations_for_unknown_and_merged_questions() {
    let answers = "\
[Q-secrets-99]
rule = \"STD-01 §R999\"

[Q-installing-4]
rule = \"STD-01 §R999\"
";
    let (fx, dir) = canon(Some(answers));
    let lint = run_in(&fx, &dir, &["lint", "--json"]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems.iter().all(|problem| {
        problem["code"] == "foresight_question_unknown" && problem["severity"] == "warning"
    }));

    let (fx, dir) = canon(Some("[Q-secrets-1]\nrule = \"STD-01 §R999\"\n"));
    let lint = run_in(&fx, &dir, &["lint", "--json"]);
    assert_eq!(lint.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0]["code"], "foresight_rule_unknown");
    assert_eq!(problems[0]["severity"], "error");
}

#[test]
fn a_directory_without_a_canon_is_named() {
    let (fx, dir) = canon(None);
    let out = run_in(&fx, &dir.join("standards"), &["foresight", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_found");
    assert_eq!(error["error"], ".: holds no canon.toml");
}

/// The `code` of the JSON error a failed command printed.
fn code(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    error["code"].as_str().unwrap().to_owned()
}

#[test]
fn a_declaration_foresight_cannot_read_keeps_its_own_code() {
    let (fx, dir) = canon(Some(ANSWERS));
    let config = dir.join("canon.toml");
    let cases: [(&[u8], &str); 5] = [
        (
            b"[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = []\n",
            "canon_not_found",
        ),
        (b"[canon\n", "config_invalid"),
        (
            b"[canon]\nformat = 99\nname = \"x\"\n",
            "format_unsupported",
        ),
        (b"[canon]\nformat = 1\nname = \"\xff\"\n", "config_invalid"),
        (
            b"[canon]\nformat = 1\nname = \"x\"\npath = \"standardz\"\n",
            "layout_missing",
        ),
    ];
    for (bytes, expected) in cases {
        std::fs::write(&config, bytes).unwrap();
        let out = run_in(&fx, &dir, &["foresight", "--json"]);
        assert_eq!(code(&out), expected, "{}", String::from_utf8_lossy(bytes));
        assert_eq!(text(&out.stdout), "");
    }
}

#[test]
fn a_foresight_toml_that_is_not_a_regular_file_fails_both_commands() {
    let (fx, dir) = canon(None);
    let answers = dir.join("standards/foresight.toml");
    let check = |what: &str| {
        let listed = run_in(&fx, &dir, &["foresight", "--json"]);
        assert_eq!(code(&listed), "foresight_invalid", "{what}");
        let lint = run_in(&fx, &dir, &["lint", "--json"]);
        assert_eq!(lint.status.code(), Some(1), "{what}");
        let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
        let problem = &report["problems"][0];
        assert_eq!(problem["code"], "foresight_invalid", "{what}: {report}");
        assert_eq!(problem["message"], "foresight.toml: is not a regular file");
    };
    std::fs::create_dir(&answers).unwrap();
    check("an empty directory");
    std::fs::write(answers.join("inside.md"), "# Inside\n").unwrap();
    check("a directory with a file");
    std::fs::remove_dir_all(&answers).unwrap();
    std::fs::write(dir.join("elsewhere.toml"), ANSWERS).unwrap();
    std::os::unix::fs::symlink(dir.join("elsewhere.toml"), &answers).unwrap();
    check("a link");
}

#[test]
fn a_value_outside_a_table_is_named_by_both_commands() {
    let (fx, dir) = canon(Some("Q-secrets-1 = \"STD-01 §R1\"\n"));
    let listed = run_in(&fx, &dir, &["foresight", "--json"]);
    assert_eq!(code(&listed), "foresight_invalid");
    let error: Value = serde_json::from_slice(&listed.stderr).unwrap();
    assert_eq!(
        error["error"],
        "foresight.toml: Q-secrets-1 is a value outside a table"
    );
    let lint = run_in(&fx, &dir, &["lint", "--json"]);
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    assert_eq!(report["problems"][0]["message"], error["error"]);
}
