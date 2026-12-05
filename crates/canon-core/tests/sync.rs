//! Two syncs of one adopter cannot overlap: while one holds the adopter's
//! lock in the data directory, a second, whatever commit it selects, is
//! refused as `concurrent_edit` and writes nothing; once the lock is
//! released, a sync at another commit leaves the adopter at that one pin,
//! its lock, checksums, rule files and instruction block in agreement. The
//! test holds the lock itself, as a running sync would, so the overlap is
//! deterministic (STD-04 R6). It builds real repositories in its own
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
    reason = "a test sets up repositories with files and git; production code may not"
)]
#![cfg(unix)]

use canon_core::app::sync::{self, Command, Outcome};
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

/// Every file under `dir`, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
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

/// `git args` in `dir`, which must succeed; returns its stdout.
fn git(temp: &TempRoot, dir: &Path, args: &[&str]) -> String {
    let out = temp
        .command("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_second_sync_while_one_holds_the_lock_is_refused_and_writes_nothing() {
    let temp = TempRoot::new("CANON").unwrap();
    let canon = temp.path().join("canon");
    copy(Path::new(CANON), &canon);
    git(&temp, &canon, &["init", "-q"]);
    git(&temp, &canon, &["add", "-A"]);
    git(&temp, &canon, &["commit", "-qm", "one"]);
    let first = git(&temp, &canon, &["rev-parse", "HEAD"]);
    let why = canon.join("standards/STD-01-commit-messages/why.md");
    let mut text = std::fs::read_to_string(&why).unwrap();
    text.push_str("\nMore reasons.\n");
    std::fs::write(&why, text).unwrap();
    git(&temp, &canon, &["commit", "-qam", "two"]);
    let second = git(&temp, &canon, &["rev-parse", "HEAD"]);
    assert_ne!(first, second);

    let adopter = temp.path().join("adopter");
    std::fs::create_dir_all(&adopter).unwrap();
    std::fs::write(
        adopter.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/example\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();
    std::fs::write(adopter.join("AGENTS.md"), "# Agents\n").unwrap();

    let data = temp.path().join("data");
    let store = Store::open(&data);
    let state = State::new(store.clone()).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let command = |to: &str| Command::Vendor {
        root: adopter.clone(),
        to: Some(to.to_owned()),
        canon: Some(canon.clone()),
    };

    // A sync at the first commit completes: the adopter is at one pin.
    let (done, _) = sync::exec(&runtime, &origin, command(&first)).into_parts();
    let Outcome::Synced { commit, .. } = done.expect("the first sync runs");
    assert_eq!(commit, first);
    let pinned = files(&adopter);

    // The lock belongs to the thread that took it, as a running sync's
    // does, so another thread holds it until told to let go.
    let name = sync::lock_name(&adopter).unwrap();
    let (taken_tx, taken) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel::<()>();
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
    for to in [&second, &first] {
        let (refused, _) = sync::exec(&runtime, &origin, command(to)).into_parts();
        let err = refused.expect_err("an overlapping sync is refused");
        assert_eq!(err.code(), "concurrent_edit", "{err}");
        assert_eq!(files(&adopter), pinned, "the refused sync wrote");
    }

    release.send(()).unwrap();
    holder.join().unwrap();
    let (done, _) = sync::exec(&runtime, &origin, command(&second)).into_parts();
    let Outcome::Synced { commit, .. } = done.expect("the sync runs once the lock is free");
    assert_eq!(commit, second);
    let after = files(&adopter);
    assert_ne!(after, pinned);
    let lock = std::fs::read_to_string(adopter.join("docs/standards/canon.lock")).unwrap();
    assert!(lock.contains(&second), "{lock}");
    assert!(!lock.contains(&first), "{lock}");
    let block = std::fs::read_to_string(adopter.join("AGENTS.md")).unwrap();
    assert!(block.contains("STD-01"), "{block}");
}
