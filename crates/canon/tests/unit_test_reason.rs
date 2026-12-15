//! The unit-test reason guard names a touched unit-test file with no
//! `STD-04 R23:` reason and passes once the reason has six words.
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
    reason = "the fixture writes isolated test files and invokes the guard"
)]

mod support;

use std::path::Path;
use std::process::Output;

use support::{CommandDeadline, Fixture, text};

const UNIT: &str = "crates/canon-core/src/app/x/tests/rule.rs";

const MODULE: &str = "crates/canon-core/src/app/x/tests/mod.rs";

const UNTOUCHED: &str = "crates/canon-core/src/app/x/tests/old.rs";

const REASON: &str = "//! STD-04 R23: the boundary cannot reach this private helper cheaply.\n";

fn write(root: &Path, name: &str, contents: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn guard(fixture: &Fixture, root: &Path) -> Output {
    fixture
        .command("python3")
        .arg("-I")
        .arg(root.join("scripts/check-unit-test-reasons.py"))
        .output_with_deadline()
        .unwrap()
}

/// A repository whose `main_branch` holds one committed unit-test file with
/// no reason, so a clean tree passes only because untouched files are skipped.
fn repository(fixture: &Fixture, main_branch: &str) -> std::path::PathBuf {
    let root = fixture.elsewhere("tree");
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/check-unit-test-reasons.py");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::copy(script, root.join("scripts/check-unit-test-reasons.py")).unwrap();
    write(&root, UNTOUCHED, "//! Old tests.\nfn old() {}\n");
    fixture.git(&root, &["init", "-b", main_branch]);
    fixture.git(&root, &["add", "-A"]);
    fixture.git(&root, &["commit", "-m", "base"]);
    root
}

fn rejected(result: &Output) -> String {
    assert_eq!(result.status.code(), Some(1), "{}", text(&result.stderr));
    text(&result.stderr)
}

#[test]
fn names_a_touched_unit_test_file_without_a_reason() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));

    write(&root, MODULE, "mod rule;\n");
    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    let errors = rejected(&guard(&fixture, &root));
    assert!(
        errors.contains(&format!("{UNIT}: unit test file has no STD-04 R23 reason")),
        "{errors}"
    );
    assert!(
        !errors.contains("mod.rs") && !errors.contains(UNTOUCHED),
        "{errors}"
    );

    write(
        &root,
        UNIT,
        "//! Rule tests.\n//! STD-04 R23: too short a reason here.\nfn t() {}\n",
    );
    assert!(rejected(&guard(&fixture, &root)).contains(UNIT));

    write(
        &root,
        UNIT,
        &format!("//! Rule tests.\n{REASON}fn t() {{}}\n"),
    );
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));
}

#[test]
fn checks_committed_staged_and_modified_files() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    fixture.git(&root, &["checkout", "-b", "feature"]);
    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    fixture.git(&root, &["add", "-A"]);
    assert!(rejected(&guard(&fixture, &root)).contains(UNIT));
    fixture.git(&root, &["commit", "-m", "add"]);
    assert!(rejected(&guard(&fixture, &root)).contains(UNIT));

    write(
        &root,
        UNIT,
        &format!("//! Rule tests.\n{REASON}fn t() {{}}\n"),
    );
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));
    fixture.git(&root, &["commit", "-am", "reason"]);

    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    assert!(rejected(&guard(&fixture, &root)).contains(UNIT));
}

#[test]
fn skips_when_no_base_ref_resolves() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "trunk");
    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let out = text(&result.stdout);
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(out.starts_with("skip"), "{out}");
}
