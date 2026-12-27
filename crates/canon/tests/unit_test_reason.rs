//! The unit-test reason guard names a touched unit-test file with no
//! `STD-04 R23:` reason and passes once the reason has six words. It skips
//! only when no base ref exists; any Git failure fails the gate.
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
    guard_with(fixture, root, "python3", None, &[])
}

/// The fixture's inherited `PATH`.
fn inherited(fixture: &Fixture) -> std::ffi::OsString {
    fixture
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap()
}

/// The first `program` on the fixture's `PATH`.
fn find(fixture: &Fixture, program: &str) -> std::path::PathBuf {
    std::env::split_paths(&inherited(fixture))
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
        .unwrap()
}

/// Run the guard with `python` and an optional replacement `PATH`.
fn guard_with(
    fixture: &Fixture,
    root: &Path,
    python: impl AsRef<std::ffi::OsStr>,
    path: Option<&std::ffi::OsStr>,
    env: &[(&str, &str)],
) -> Output {
    let mut command = fixture.command(python);
    command
        .arg("-I")
        .arg(root.join("scripts/check-unit-test-reasons.py"))
        .envs(env.iter().copied());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    command.output_with_deadline().unwrap()
}

/// A `PATH` whose `git` runs `action` (shell) when `subcommand` is among its
/// arguments and is the real git otherwise.
#[cfg(unix)]
fn git_that(fixture: &Fixture, subcommand: &str, action: &str) -> std::ffi::OsString {
    let real = find(fixture, "git");
    let bin = fixture.elsewhere("wrapper/git");
    support::write_executable(
        &bin,
        format!(
            "#!/bin/sh\nfor a; do\n  if [ \"$a\" = {subcommand} ]; then {action}; fi\ndone\nexec {real:?} \"$@\"\n"
        ),
    );
    let mut path = bin.parent().unwrap().as_os_str().to_owned();
    path.push(":");
    path.push(inherited(fixture));
    path
}

fn failed_on_git(result: &Output) -> String {
    let errors = rejected(result);
    assert!(
        errors.starts_with("error: the unit-test reason gate could not check the change"),
        "{errors}"
    );
    assert!(text(&result.stdout).is_empty(), "{}", text(&result.stdout));
    errors
}

/// A repository whose `main_branch` holds one committed unit-test file with
/// no reason, so a clean tree passes only because untouched files are skipped.
fn repository(fixture: &Fixture, main_branch: &str) -> std::path::PathBuf {
    let root = fixture.elsewhere("tree");
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/check-unit-test-reasons.py");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::copy(script, root.join("scripts/check-unit-test-reasons.py")).unwrap();
    let runner =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/bounded_run/__init__.py");
    std::fs::create_dir_all(root.join("scripts/bounded_run")).unwrap();
    std::fs::copy(runner, root.join("scripts/bounded_run/__init__.py")).unwrap();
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

#[test]
fn comparison_ignores_git_trace_and_unrelated_broken_refs() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    let plain = guard(&fixture, &root);
    assert!(plain.status.success(), "{}", text(&plain.stderr));
    let traced = guard_with(&fixture, &root, "python3", None, &[("GIT_TRACE", "1")]);
    assert_eq!(
        traced.status.code(),
        plain.status.code(),
        "{}",
        text(&traced.stderr)
    );
    assert_eq!(traced.stdout, plain.stdout);

    let descendant = root.join(".git/refs/remotes/origin/agent-main/topic");
    std::fs::create_dir_all(descendant.parent().unwrap()).unwrap();
    std::fs::write(descendant, "not an object id\n").unwrap();
    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    assert!(rejected(&guard(&fixture, &root)).contains(UNIT));
}

#[test]
fn fails_when_base_ref_is_malformed_or_points_to_a_missing_object() {
    for relative_ref in ["heads/agent-main", "remotes/origin/agent-main"] {
        let fixture = Fixture::new();
        let root = repository(&fixture, "agent-main");
        write(&root, MODULE, "mod rule;\n");
        write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
        let ref_path = root.join(".git/refs").join(relative_ref);
        std::fs::create_dir_all(ref_path.parent().unwrap()).unwrap();
        for contents in [
            "not an object id\n".to_owned(),
            format!("{}\n", "a".repeat(40)),
            format!("{}\n", "0".repeat(40)),
        ] {
            std::fs::write(&ref_path, contents).unwrap();
            let errors = failed_on_git(&guard(&fixture, &root));
            assert!(
                errors.contains("symbolic-ref")
                    || errors.contains("show-ref --verify")
                    || errors.contains("rev-parse --verify"),
                "{errors}"
            );
        }
    }
}

#[test]
fn fails_when_comparison_ref_is_dangling() {
    for relative_ref in ["remotes/origin/agent-main", "heads/agent-main"] {
        let fixture = Fixture::new();
        let root = repository(&fixture, "agent-main");
        fixture.git(&root, &["checkout", "-b", "topic"]);
        write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
        fixture.git(&root, &["add", "-A"]);
        fixture.git(&root, &["commit", "-m", "add test"]);
        if relative_ref.starts_with("remotes/") {
            fixture.git(&root, &["branch", "-f", "agent-main", "HEAD"]);
        }
        let ref_path = root.join(".git/refs").join(relative_ref);
        std::fs::create_dir_all(ref_path.parent().unwrap()).unwrap();
        std::fs::write(ref_path, "ref: refs/heads/does-not-exist\n").unwrap();
        let errors = failed_on_git(&guard(&fixture, &root));
        assert!(
            errors.contains("rev-parse --verify"),
            "{relative_ref}: {errors}"
        );
    }
}

#[cfg(unix)]
#[test]
fn fails_when_git_cannot_list_the_changed_files() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    let path = git_that(&fixture, "diff", "echo 'fatal: bad object' >&2; exit 128");
    let python = find(&fixture, "python3");
    let result = guard_with(&fixture, &root, python, Some(&path), &[]);
    let errors = failed_on_git(&result);
    assert!(
        errors.contains("exited 128") && errors.contains("fatal: bad object"),
        "{errors}"
    );
}

#[cfg(unix)]
#[test]
fn fails_when_git_cannot_resolve_a_base_ref() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    let path = git_that(&fixture, "rev-parse", "echo 'fatal: broken' >&2; exit 128");
    let python = find(&fixture, "python3");
    let errors = failed_on_git(&guard_with(&fixture, &root, python, Some(&path), &[]));
    assert!(errors.contains("exited 128"), "{errors}");
}

#[cfg(unix)]
#[test]
fn fails_when_git_is_missing() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    let python = find(&fixture, "python3");
    let empty = fixture.elsewhere("empty/none");
    let path = empty.parent().unwrap().as_os_str().to_owned();
    let errors = failed_on_git(&guard_with(&fixture, &root, python, Some(&path), &[]));
    assert!(errors.contains("could not run"), "{errors}");
}

#[cfg(unix)]
#[test]
fn fails_when_git_times_out() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    let path = git_that(&fixture, "diff", "exec sleep 30");
    let python = find(&fixture, "python3");
    let env = [("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT", "1")];
    let errors = failed_on_git(&guard_with(&fixture, &root, python, Some(&path), &env));
    assert!(
        errors.contains("did not finish within 1 seconds"),
        "{errors}"
    );
}

#[cfg(unix)]
#[test]
fn leaves_no_git_helper_alive_after_a_timeout() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    // The helper ignores SIGTERM and holds none of the guard's streams, so only
    // a sweep of Git's process group stops it. Its `sleep` bounds a failed run.
    let survivor = fixture.elsewhere("survivor/pid");
    std::fs::create_dir_all(survivor.parent().unwrap()).unwrap();
    let action = format!(
        "(trap '' TERM; exec sleep 20) </dev/null >/dev/null 2>&1 & echo $! >{survivor:?}; wait"
    );
    let path = git_that(&fixture, "diff", &action);
    let python = find(&fixture, "python3");
    let env = [("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT", "2")];
    let errors = failed_on_git(&guard_with(&fixture, &root, python, Some(&path), &env));
    assert!(
        errors.contains("did not finish within 2 seconds"),
        "{errors}"
    );

    let pid = std::fs::read_to_string(&survivor).expect("git started its helper");
    let alive = || {
        let out = fixture
            .command("ps")
            .args(["-o", "stat=", "-p", pid.trim()])
            .output_with_deadline()
            .unwrap();
        let state = text(&out.stdout);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    };
    // The kernel may take a moment to finish a killed process.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while alive() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!alive(), "helper {pid} outlived the guard");
}

#[test]
fn fails_when_git_timeout_is_not_numeric() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    let result = guard_with(
        &fixture,
        &root,
        "python3",
        None,
        &[("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT", "abc")],
    );
    let errors = rejected(&result);
    assert!(
        errors.contains("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT")
            && errors.contains("positive integer"),
        "{errors}"
    );
    assert!(!errors.contains("Traceback"), "{errors}");
    assert!(text(&result.stdout).is_empty(), "{}", text(&result.stdout));
}

#[test]
fn fails_when_git_timeout_is_not_positive() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    for timeout in ["0", "-1"] {
        let result = guard_with(
            &fixture,
            &root,
            "python3",
            None,
            &[("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT", timeout)],
        );
        let errors = rejected(&result);
        assert!(
            errors.contains("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT")
                && errors.contains("positive integer")
                && errors.contains(timeout),
            "{errors}"
        );
        assert!(!errors.contains("did not finish within"), "{errors}");
        assert!(text(&result.stdout).is_empty(), "{}", text(&result.stdout));
    }
}

#[test]
fn fails_when_git_timeout_is_too_large_for_the_deadline() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    let oversized = format!("1{}", "0".repeat(400));
    let result = guard_with(
        &fixture,
        &root,
        "python3",
        None,
        &[("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT", oversized.as_str())],
    );
    let errors = rejected(&result);
    assert!(
        errors.contains("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT")
            && errors.contains("too large")
            && errors.contains(&oversized),
        "{errors}"
    );
    assert!(!errors.contains("Traceback"), "{errors}");
    assert!(!errors.contains("did not finish within"), "{errors}");
    assert!(text(&result.stdout).is_empty(), "{}", text(&result.stdout));

    let result = guard_with(
        &fixture,
        &root,
        "python3",
        None,
        &[("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT", "60")],
    );
    assert!(result.status.success(), "{}", text(&result.stderr));
}

#[test]
fn compares_with_the_branch_when_a_tag_shares_its_short_name() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    fixture.git(&root, &["checkout", "-b", "topic"]);
    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    fixture.git(&root, &["add", "-A"]);
    fixture.git(&root, &["commit", "-m", "add test"]);
    fixture.git(&root, &["tag", "agent-main", "HEAD"]);
    assert!(rejected(&guard(&fixture, &root)).contains(UNIT));

    // A missing object behind the branch fails even though the tag is readable.
    let branch = root.join(".git/refs/heads/agent-main");
    std::fs::write(branch, format!("{}\n", "a".repeat(40))).unwrap();
    let errors = failed_on_git(&guard(&fixture, &root));
    assert!(errors.contains("rev-parse --verify"), "{errors}");
}

#[test]
fn prefers_the_remote_tracking_ref_over_a_same_named_local_branch() {
    let fixture = Fixture::new();
    let root = repository(&fixture, "agent-main");
    fixture.git(
        &root,
        &["update-ref", "refs/remotes/origin/agent-main", "HEAD"],
    );
    fixture.git(&root, &["checkout", "-b", "topic"]);
    write(&root, UNIT, "//! Rule tests.\nfn t() {}\n");
    fixture.git(&root, &["add", "-A"]);
    fixture.git(&root, &["commit", "-m", "add test"]);
    fixture.git(&root, &["branch", "-f", "agent-main", "HEAD"]);
    assert!(rejected(&guard(&fixture, &root)).contains(UNIT));
}
