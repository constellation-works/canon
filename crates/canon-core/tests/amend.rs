//! Two amends of one canon cannot both win: while one holds the canon's
//! lock in the data directory, a second is refused as `concurrent_edit` and
//! writes nothing; once the lock is released, the same change is written.
//! The test holds the lock itself, as a running amend would, so the race is
//! deterministic (STD-04 R6). It builds a real repository in its own
//! temporary root (STD-03 R20).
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
    reason = "a test sets up a repository with files and git; production code may not"
)]
#![cfg(unix)]

use canon_core::app::amend::{self, Command, Input};
use canon_core::{Origin, Runtime, State, Surface};
use canon_store::Store;
use cw_testkit::TempRoot;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The system's program directories, where the tests find `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The fixture canon.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// A change to the fixture's STD-02 at version 1.
const CHANGE: &str = concat!(
    r#"{"op":"change","standard":"STD-02","expect_version":1,"rule":"R1","#,
    r#""text":"A TODO MUST name its item.","changelog":"R1 narrowed."}"#,
);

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

/// Every file under `dir` but `.git`, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().unwrap() == ".git" {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                found.insert(path, bytes);
            }
        }
    }
    found
}

#[test]
fn a_second_amend_while_one_holds_the_lock_is_refused_and_writes_nothing() {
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
    let store = Store::open(&data);
    let state = State::new(store.clone()).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let command = || Command::Apply {
        dir: dir.clone(),
        input: Input::Json(CHANGE.as_bytes().to_vec()),
    };

    // The lock belongs to the thread that took it, as a running amend's
    // does, so another thread holds it until told to let go.
    let name = amend::lock_name(&dir).unwrap();
    // Each channel carries one unit, so capacity 1 never blocks its sender.
    let (taken_tx, taken) = std::sync::mpsc::sync_channel(1);
    let (release, release_rx) = std::sync::mpsc::sync_channel::<()>(1);
    let holder = {
        let store = store.clone();
        std::thread::spawn(move || {
            let held = store.try_hold(&name).unwrap().expect("the lock is free");
            taken_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            drop(held);
        })
    };
    taken.recv().unwrap();
    let before = files(&dir);
    let (refused, _) = amend::exec(&runtime, &origin, command()).into_parts();
    let err = refused.expect_err("a second amend is refused");
    assert_eq!(err.code(), "concurrent_edit", "{err}");
    assert_eq!(files(&dir), before, "the refused amend wrote");

    release.send(()).unwrap();
    holder.join().unwrap();
    let (written, _) = amend::exec(&runtime, &origin, command()).into_parts();
    written.expect("the amend runs once the lock is free");
    assert_ne!(files(&dir), before);
}
