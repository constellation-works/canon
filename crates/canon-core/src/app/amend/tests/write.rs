//! A write that fails after its rename leaves the tree byte-identical: for
//! each directory sync an amend makes, the test fails that one sync, once,
//! after the rename before it landed, and checks that every file is back
//! (docs/design/canon/2_design.md §15). The sync failure is injected on this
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
