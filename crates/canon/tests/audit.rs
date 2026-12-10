//! `canon audit` through the built binary (docs/design/check-script/2_design.md
//! §4): in a synced adopter it runs the generated check.sh, counts the
//! findings the scripts print per rule with the files they are in and the
//! baseline's total for the rule, and exits 0 whatever they found. It lists
//! the findings under `--json`, bounded, and says when the list is cut. A
//! check.sh that could not run is a typed error. It writes nothing and adds
//! no audit line. Its JSON and text output are goldens.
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
    reason = "a test builds a canon and an adopter with files and git, and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;
use support::{CommandDeadline as _, Fixture, text, tree};

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output_with_deadline().unwrap()
}

/// `canon audit --json` with `args` in `dir`: its exit code, its payload and
/// the error object on stderr, when there is one.
fn audit(fx: &Fixture, dir: &Path, args: &[&str]) -> (Option<i32>, Value, Value) {
    let out = run_in(fx, dir, &[&["audit", "--json"], args].concat());
    let payload = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let error = text(&out.stderr)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    (out.status.code(), payload, error)
}

/// An adopter of the fixture canon's STD-01, synced, with `src/a.rs`
/// holding two untracked TODOs and `src/b.rs` one. STD-01 R1 is enforced by
/// a script that prints one finding per untracked TODO.
fn adopter(fx: &Fixture) -> PathBuf {
    adopter_with_silent_rule(fx, false)
}

/// An adopter whose R2 script exits 1 without printing a finding, while
/// R1 can still print findings.
fn adopter_with_silent_rule(fx: &Fixture, silent_rule: bool) -> PathBuf {
    let canon = fx.canon("canon");
    if silent_rule {
        let rules = canon.join("standards/STD-01-todo-comments/rules.toml");
        let source = std::fs::read_to_string(&rules).unwrap();
        let source = source.replace(
            "check = \"review\"\n",
            "check = \"portable\"\nscript = \"checks/silent.sh\"\n",
        );
        std::fs::write(rules, source).unwrap();
        let script = canon.join("standards/STD-01-todo-comments/checks/silent.sh");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(script, "#!/bin/sh\nexit 1\n").unwrap();
    }
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    let url = "https://example.invalid/canon";
    fx.serve(url, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\ncanon = \"{url}\"\nstandards = [\"STD-01\"]\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n// TODO two\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// TODO three\n").unwrap();
    let synced = run_in(fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    dir
}

#[test]
fn audit_counts_findings_per_rule_exits_0_and_writes_nothing() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t5\tsrc/b.rs\n",
    )
    .unwrap();
    let before = tree(&dir);
    let log = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();

    let (code, audited, _) = audit(&fx, &dir, &[]);
    let shown = run_in(&fx, &dir, &["audit"]);

    assert_eq!(code, Some(0), "{audited}");
    assert_eq!(
        audited["rules"],
        json!([{"rule": "STD-01 §R1", "findings": 3, "files": 2, "baseline": 7}])
    );
    assert_eq!(audited["total"], 3);
    assert_eq!(audited["cut"], false);
    assert_eq!(
        audited["findings"][0],
        json!({
            "rule": "STD-01 §R1", "path": "src/a.rs", "line": 1,
            "message": "TODO names no tracked item"
        })
    );
    let shown_json = serde_json::to_string_pretty(&audited)
        .unwrap()
        .replace(&dir.display().to_string(), "<repo>");
    goldens().assert("output/audit.json", &format!("{shown_json}\n"));
    assert_eq!(shown.status.code(), Some(0), "{}", text(&shown.stderr));
    goldens().assert("output/audit.txt", &text(&shown.stdout));
    assert_eq!(tree(&dir), before, "audit wrote to the working tree");
    assert_eq!(
        std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap(),
        log,
        "audit left an audit line"
    );
}

#[test]
fn a_rule_with_a_script_and_no_finding_is_a_row_of_zero() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    std::fs::write(dir.join("src/a.rs"), "// TODO(<id>): one\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// done\n").unwrap();

    let (code, audited, _) = audit(&fx, &dir, &[]);

    assert_eq!(code, Some(0), "{audited}");
    assert_eq!(
        audited["rules"],
        json!([{"rule": "STD-01 §R1", "findings": 0, "files": 0, "baseline": 0}])
    );
    assert_eq!(audited["findings"], json!([]));
}

#[test]
fn standard_narrows_the_rows_and_names_only_adopted_ids() {
    let fx = Fixture::new();
    let dir = adopter(&fx);

    let (code, narrowed, _) = audit(&fx, &dir, &["--standard", "std-1"]);
    let (not_adopted, _, adopted_error) = audit(&fx, &dir, &["--standard", "STD-02"]);
    let (malformed, _, malformed_error) = audit(&fx, &dir, &["--standard", "one"]);

    assert_eq!(code, Some(0), "{narrowed}");
    assert_eq!(narrowed["rules"][0]["findings"], 3);
    assert_eq!(not_adopted, Some(1), "{adopted_error}");
    assert_eq!(adopted_error["code"], "standard_not_adopted");
    assert_eq!(malformed, Some(2), "{malformed_error}");
    assert_eq!(malformed_error["code"], "standard_id_invalid");
}

#[test]
fn the_findings_list_is_cut_at_the_bound_and_the_counts_are_not() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    std::fs::write(dir.join("src/a.rs"), "// TODO x\n".repeat(201)).unwrap();

    let out = run_in(&fx, &dir, &["audit", "--json"]);
    let audited: Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(audited["total"], 202);
    assert_eq!(audited["limit"], 200);
    assert_eq!(audited["cut"], true);
    assert_eq!(audited["findings"].as_array().unwrap().len(), 200);
    assert_eq!(audited["rules"][0]["findings"], 202);
    assert!(
        text(&out.stderr).contains("200 of 202 finding(s) listed"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_check_that_cannot_run_or_a_tampered_copy_is_a_typed_error_with_no_counts() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    let locked = dir.join("src/locked");
    std::fs::create_dir_all(&locked).unwrap();
    let chmod = |mode: &str| {
        let out = fx.command("chmod").arg(mode).arg(&locked).output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
    };
    chmod("000");
    let out = run_in(&fx, &dir, &["audit", "--json"]);
    let broken_error = text(&out.stderr);
    chmod("755");
    std::fs::remove_dir(&locked).unwrap();
    let rules = dir.join("docs/standards/STD-01-todo-comments/STD-01.md");
    let rules_text = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, format!("{rules_text}\nEdited.\n")).unwrap();
    let (tampered, payload, tampered_error) = audit(&fx, &dir, &[]);

    assert_eq!(out.status.code(), Some(2), "{broken_error}");
    assert!(out.stdout.is_empty(), "{}", text(&out.stdout));
    assert!(broken_error.contains("check_cannot_run"), "{broken_error}");
    assert_eq!(tampered, Some(1), "{tampered_error}");
    assert_eq!(payload, Value::Null);
    assert_eq!(tampered_error["code"], "check_failed");
}

#[test]
fn a_silent_script_failure_is_not_hidden_by_findings_from_another_script() {
    let fx = Fixture::new();
    let dir = adopter_with_silent_rule(&fx, true);
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n").unwrap();

    let (code, payload, error) = audit(&fx, &dir, &[]);

    assert_eq!(code, Some(2), "{error}");
    assert_eq!(payload, Value::Null);
    assert_eq!(error["code"], "check_cannot_run");
    assert!(
        error
            .to_string()
            .contains("checks/silent.sh (exit 1 without a finding line)"),
        "{error}"
    );
}

#[test]
fn an_adopter_that_is_not_synced_is_refused_before_anything_runs() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("bare");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();

    let (code, _, error) = audit(&fx, &dir, &[]);

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "not_synced");
}
