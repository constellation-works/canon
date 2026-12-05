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
fn a_directory_without_a_canon_is_named() {
    let (fx, dir) = canon(None);
    let out = run_in(&fx, &dir.join("standards"), &["foresight", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_found");
    assert_eq!(error["error"], ".: holds no canon.toml");
}
