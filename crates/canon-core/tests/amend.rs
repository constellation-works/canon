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
    clippy::disallowed_types,
    reason = "test sets up a repository and provider home; production code may not"
)]
#![cfg(unix)]

use canon_core::app::amend::{self, Command, Input};
use canon_core::app::inbox::{self, Filter, NewItem};
use canon_core::app::setup;
use canon_core::contract::Kind;
use canon_core::{Env, Origin, Runtime, State, Surface};
use canon_store::Store;
use cw_testkit::TempRoot;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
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

/// Copy and commit the fixture canon under `temp` at `name`, keeping
/// `temp.command("git")` untouched for the test-children baseline.
fn init_canon(temp: &TempRoot, name: &str) -> PathBuf {
    let dir = temp.path().join(name);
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
    dir
}

#[test]
fn a_second_amend_while_one_holds_the_lock_is_refused_and_writes_nothing() {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = init_canon(&temp, "canon");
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

#[test]
fn an_independent_amend_key_and_unrelated_store_work_proceed_while_a_gate_is_held() {
    let temp = TempRoot::new("CANON").unwrap();
    let canon_a = init_canon(&temp, "canon-a");
    let canon_b = init_canon(&temp, "canon-b");
    let home = temp.path().join("home");
    for dir in [&home, &home.join(".claude")] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let data = temp.path().join("data");
    let store = Store::open(&data);
    let env = Env::from_vars([("HOME", home.to_str().unwrap())]);
    let state = State::new(store.clone())
        .with_search_path(Some(OsString::from(SEARCH_PATH)))
        .with_env(env);
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let apply = |dir: &Path| Command::Apply {
        dir: dir.to_path_buf(),
        input: Input::Json(CHANGE.as_bytes().to_vec()),
    };

    let name_a = amend::lock_name(&canon_a).unwrap();
    let name_b = amend::lock_name(&canon_b).unwrap();
    assert_ne!(name_a, name_b);

    let (taken_tx, taken) = std::sync::mpsc::sync_channel(1);
    let (release, release_rx) = std::sync::mpsc::sync_channel::<()>(1);
    let holder = {
        let store = store.clone();
        std::thread::spawn(move || {
            let held = store.try_hold(&name_a).unwrap().expect("the lock is free");
            taken_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            drop(held);
        })
    };
    taken.recv().unwrap();

    let before_a = files(&canon_a);
    let before_b = files(&canon_b);
    let (refused, _) = amend::exec(&runtime, &origin, apply(&canon_a)).into_parts();
    assert_eq!(
        refused.expect_err("same canon refused").code(),
        "concurrent_edit"
    );
    assert_eq!(files(&canon_a), before_a);

    // A second canon uses a distinct amend-<key> lock and proceeds.
    let (other_written, _) = amend::exec(&runtime, &origin, apply(&canon_b)).into_parts();
    other_written.expect("independent amend key proceeds");
    assert_ne!(files(&canon_b), before_b);

    // Unrelated store work (inbox writes/reads and setup) proceeds without waiting.
    let item = NewItem {
        canon: Some(String::from("house")),
        dir: PathBuf::from("."),
        kind: Kind::Gap,
        rule: String::from("STD-02@1 §R1"),
        repo: None,
        at: None,
        text: String::from("amend gate does not block store writes"),
        quote: None,
        source: None,
    };
    inbox::exec(&runtime, &origin, inbox::Command::File(item))
        .into_parts()
        .0
        .expect("inbox file proceeds");
    let listed = inbox::exec(
        &runtime,
        &origin,
        inbox::Command::List(Filter {
            canon: Some(String::from("house")),
            dir: PathBuf::from("."),
            kind: None,
            state: None,
            all: true,
        }),
    )
    .into_parts()
    .0
    .expect("inbox list proceeds");
    let inbox::Outcome::Listed(listed) = listed else {
        panic!("expected listed outcome: {listed:?}");
    };
    assert_eq!(listed.items.len(), 1);
    setup::exec(
        &runtime,
        &origin,
        setup::Command::Install {
            providers: Vec::new(),
        },
    )
    .into_parts()
    .0
    .expect("setup proceeds while amend gate is held");
    assert_eq!(files(&canon_a), before_a);

    release.send(()).unwrap();
    holder.join().unwrap();
    let (written, _) = amend::exec(&runtime, &origin, apply(&canon_a)).into_parts();
    written.expect("same-canon amend succeeds after release");
    assert_ne!(files(&canon_a), before_a);
}
