//! `canon lint` through the built binary: a clean canon exits 0 with a
//! notice, a broken one prints every problem and exits 1, `--rev` reads a
//! commit rather than the working tree, and a directory without a canon is
//! named. Each test copies `tests/fixture/canon/` into its own temp root.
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
    reason = "a test copies the fixture canon and runs git and the binary"
)]

mod support;

use cw_testkit::Goldens;
use std::path::{Path, PathBuf};
use std::process::Output;
use support::Fixture;

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A fixture with a copy of the canon at `canon/`.
fn canon() -> (Fixture, PathBuf) {
    let fx = Fixture::new();
    let dir = fx.canon("canon");
    (fx, dir)
}

/// The binary with `args`, run in `dir`, so the output names it `.`.
fn lint_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(&["--root", "data", "lint"]);
    cmd.args(args).current_dir(dir);
    cmd.output().unwrap()
}

/// Break the standard: drop its `why.md`, so the layout and every rule's
/// reason go missing.
fn break_canon(dir: &Path) {
    let standard = dir.join("standards/STD-01-todo-comments");
    std::fs::remove_file(standard.join("why.md")).unwrap();
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn a_clean_canon_exits_zero_with_a_notice_and_an_empty_stdout() {
    let (fx, dir) = canon();
    let out = lint_in(&fx, &dir, &["."]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(text(&out.stderr), ".: no problems in 1 standard(s)\n");
    let json = lint_in(&fx, &dir, &["--json"]);
    assert_eq!(json.status.code(), Some(0));
    goldens().assert("output/lint-clean.json", &text(&json.stdout));
}

#[test]
fn a_broken_canon_lists_every_problem_and_exits_one() {
    let (fx, dir) = canon();
    break_canon(&dir);
    let plain = lint_in(&fx, &dir, &["."]);
    assert_eq!(plain.status.code(), Some(1));
    assert!(
        text(&plain.stderr).starts_with("error: .: the canon has "),
        "{}",
        text(&plain.stderr)
    );
    goldens().assert("output/lint-broken.plain.txt", &text(&plain.stdout));
    let table = lint_in(&fx, &dir, &["--format", "table"]);
    goldens().assert("output/lint-broken.table.txt", &text(&table.stdout));
    let json = lint_in(&fx, &dir, &["--json"]);
    assert_eq!(json.status.code(), Some(1));
    goldens().assert("output/lint-broken.json", &text(&json.stdout));
    let error: serde_json::Value = serde_json::from_slice(&json.stderr).unwrap();
    assert_eq!(error["code"], "lint_failed");
}

#[test]
fn rev_reads_the_commit_and_not_the_working_tree() {
    let (fx, dir) = canon();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);
    break_canon(&dir);
    assert_eq!(lint_in(&fx, &dir, &["."]).status.code(), Some(1));
    let at_head = lint_in(&fx, &dir, &["--rev", "HEAD", "--json"]);
    assert_eq!(at_head.status.code(), Some(0), "{}", text(&at_head.stderr));
    let payload: serde_json::Value = serde_json::from_slice(&at_head.stdout).unwrap();
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["commit"].as_str().map(str::len), Some(40));
}

#[test]
fn a_directory_without_a_canon_is_named() {
    let (fx, dir) = canon();
    let empty = dir.join("standards");
    let out = lint_in(&fx, &empty, &["--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_found");
    assert_eq!(error["error"], ".: holds no canon.toml");
}

#[test]
fn an_unknown_revision_is_refused() {
    let (fx, dir) = canon();
    fx.git(&dir, &["init", "-q"]);
    let out = lint_in(&fx, &dir, &["--rev", "no-such-branch", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "rev_unknown");
}
