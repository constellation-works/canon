//! A write that fails after its rename leaves the tree byte-identical: for
//! each directory sync an amend makes, the test fails that one sync, once,
//! after the rename before it landed, and checks that every file is back
//! (docs/design/0-canon/2_design.md §15). The sync failure is injected on this
//! thread (STD-04 R23); each run builds its own repository (STD-03 R20).

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up a repository with files and git; production code may not"
)]

use crate::app::amend::{self, Command, Input};
use crate::{Origin, Runtime, State, Surface};
use canon_store::Store;
use cw_testkit::TempRoot;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The fixture canon.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// A change to the fixture's STD-02: four files.
const CHANGE: &str = concat!(
    r#"{"op":"change","standard":"STD-02","expect_version":1,"rule":"R1","#,
    r#""text":"A TODO MUST name its item.","why":"Narrower.","changelog":"R1 narrowed."}"#,
);

/// A new standard: six files staged, then one directory renamed.
const CREATE: &str = concat!(
    r#"{"op":"create","slug":"naming","title":"Naming","summary":"Names.","#,
    r#""changelog":"initial publication.","rules":[{"text":"A name MUST say what it holds.","#,
    r#""why":"Seen in review.","check":"review-only","kind":"review","origin":"direction"}]}"#,
);

/// Clears the injected failure, including when the test panics.
struct ClearSync;

impl Drop for ClearSync {
    fn drop(&mut self) {
        crate::worktree::fail_sync_at(None);
    }
}

/// Copy `from` to `to`, recursively.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Every file and directory under `dir` but `.git`, with a file's bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().unwrap() == ".git" {
                continue;
            }
            if path.is_dir() {
                found.insert(path.clone(), None);
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                found.insert(path, Some(bytes));
            }
        }
    }
    found
}

/// Run `change` against a fresh committed copy of the fixture with the
/// `nth` directory sync failing: `None` when the run made fewer syncs and
/// succeeded, else the error's code, with the tree checked unchanged.
fn fail_at(nth: u32, change: &str) -> Option<&'static str> {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON), &dir);
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "canon",
        ],
    ] {
        let out = temp
            .command("git")
            .arg("-C")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }
    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let before = files(&dir);
    let _clear = ClearSync;
    crate::worktree::fail_sync_at(Some(nth));
    let command = Command::Apply {
        dir: dir.clone(),
        input: Input::Json(change.as_bytes().to_vec()),
    };
    let (outcome, _) = amend::exec(&runtime, &origin, command).into_parts();
    crate::worktree::fail_sync_at(None);
    let err = outcome.err()?;
    assert_eq!(
        files(&dir),
        before,
        "sync {nth} failed with {}: the tree changed",
        err.code()
    );
    Some(err.code())
}

#[test]
fn a_failure_after_any_rename_puts_every_file_back() {
    for change in [CHANGE, CREATE] {
        let mut nth = 1;
        while let Some(code) = fail_at(nth, change) {
            assert_eq!(code, "io_failed", "sync {nth}");
            nth += 1;
        }
        assert!(nth > 2, "the change made {} syncs", nth - 1);
    }
}

#[test]
fn changed_foresight_after_validation_refuses_before_writing() {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON), &dir);
    let answers = dir.join("standards/foresight.toml");
    std::fs::write(&answers, "[Q-test]\nrule = \"STD-01 §R1\"\n").unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "canon",
        ],
    ] {
        assert!(
            temp.command("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let before = files(&dir.join("standards/STD-02-todo-comments"));
    let replacement = "[Q-test]\nrule = \"STD-02 §R1\"\n";
    let target = answers.clone();
    crate::app::amend::edit::BEFORE_WRITE.with(|slot| {
        slot.set(Some(Box::new(move || {
            let staged = target.with_extension("new");
            std::fs::write(&staged, replacement).unwrap();
            std::fs::rename(staged, target).unwrap();
        })))
    });
    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let change = concat!(
        r#"{"op":"retire","standard":"STD-02","expect_version":1,"rule":"R1", "#,
        r#""text":"Gone.","changelog":"Retired."}"#,
    );
    let command = Command::Apply {
        dir: dir.clone(),
        input: Input::Json(change.as_bytes().to_vec()),
    };
    let (outcome, _) = amend::exec(&runtime, &origin, command).into_parts();
    assert_eq!(outcome.err().map(|err| err.code()), Some("concurrent_edit"));
    assert_eq!(files(&dir.join("standards/STD-02-todo-comments")), before);
    assert_eq!(std::fs::read_to_string(answers).unwrap(), replacement);
}

#[test]
fn new_foresight_after_validation_refuses_before_writing() {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON), &dir);
    let answers = dir.join("standards/foresight.toml");
    assert!(!answers.exists());
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "canon",
        ],
    ] {
        assert!(
            temp.command("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let before = files(&dir.join("standards/STD-02-todo-comments"));
    let answer = "[Q-secrets-1]\nrule = \"STD-02 §R1\"\n";
    let target = answers.clone();
    crate::app::amend::edit::BEFORE_WRITE.with(|slot| {
        slot.set(Some(Box::new(move || {
            let staged = target.with_extension("new");
            std::fs::write(&staged, answer).unwrap();
            std::fs::rename(staged, target).unwrap();
        })))
    });
    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let change = concat!(
        r#"{"op":"retire","standard":"STD-02","expect_version":1,"rule":"R1", "#,
        r#""text":"Gone.","changelog":"Retired."}"#,
    );
    let command = Command::Apply {
        dir: dir.clone(),
        input: Input::Json(change.as_bytes().to_vec()),
    };
    let (outcome, _) = amend::exec(&runtime, &origin, command).into_parts();
    assert_eq!(outcome.err().map(|err| err.code()), Some("concurrent_edit"));
    assert_eq!(files(&dir.join("standards/STD-02-todo-comments")), before);
    assert_eq!(std::fs::read_to_string(answers).unwrap(), answer);
}

/// Commit everything in the fixture copy at `dir`, in a fresh repository.
fn commit_fixture(temp: &TempRoot, dir: &Path) {
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "canon",
        ],
    ] {
        assert!(
            temp.command("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
}

/// Apply `CHANGE` to the canon at `dir`: the refusal code, or `None` when
/// the amendment proceeds.
fn amend_std_02(temp: &TempRoot, dir: &Path) -> Option<&'static str> {
    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let command = Command::Apply {
        dir: dir.to_path_buf(),
        input: Input::Json(CHANGE.as_bytes().to_vec()),
    };
    let (outcome, _) = amend::exec(&runtime, &origin, command).into_parts();
    outcome.err().map(|err| err.code())
}

#[test]
fn a_directory_at_foresight_after_validation_does_not_refuse() {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON), &dir);
    commit_fixture(&temp, &dir);
    let before = files(&dir.join("standards/STD-02-todo-comments"));
    let answers = dir.join("standards/foresight.toml");
    crate::app::amend::edit::BEFORE_WRITE.with(|slot| {
        slot.set(Some(Box::new(move || {
            std::fs::create_dir(answers).unwrap()
        })))
    });
    assert_eq!(amend_std_02(&temp, &dir), None);
    assert_ne!(files(&dir.join("standards/STD-02-todo-comments")), before);
    assert!(dir.join("standards/foresight.toml").is_dir());
}

#[test]
fn a_link_at_foresight_is_not_an_answers_file() {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON), &dir);
    std::fs::write(
        dir.join("elsewhere.toml"),
        "[Q-test]\nrule = \"STD-01 §R1\"\n",
    )
    .unwrap();
    std::os::unix::fs::symlink("../elsewhere.toml", dir.join("standards/foresight.toml")).unwrap();
    commit_fixture(&temp, &dir);
    assert_eq!(amend_std_02(&temp, &dir), None);
}
