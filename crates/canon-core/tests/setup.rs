//! While `setup.lock` is held in the data directory, both `setup` modes
//! (`Install` and `Remove`) are refused with `concurrent_edit` before
//! changing provider files, receipts or pending recovery entries, while
//! unrelated store work proceeds; once released, both modes succeed. Uses
//! deterministic channel synchronization with no timing race.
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
    reason = "a test sets up a provider home and reads files"
)]
#![cfg(unix)]

use canon_core::app::inbox::{self, Filter, NewItem};
use canon_core::app::setup::{self, Command};
use canon_core::contract::Kind;
use canon_core::{Env, Origin, Runtime, State, Surface};
use canon_store::Store;
use cw_testkit::TempRoot;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

/// Every file under `dir`, relative to it, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap().to_path_buf();
                found.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

#[test]
fn held_setup_lock_refuses_install_and_remove_while_store_work_proceeds() {
    let temp = TempRoot::new("CANON").unwrap();
    let home = temp.path().join("home");
    let claude = home.join(".claude");
    for dir in [&home, &claude] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let data = temp.path().join("data");
    let store = Store::open(&data);
    let env = Env::from_vars([("HOME", home.to_str().unwrap())]);
    let state = State::new(store.clone()).with_env(env);
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);

    setup::exec(
        &runtime,
        &origin,
        Command::Install {
            providers: Vec::new(),
        },
    )
    .into_parts()
    .0
    .expect("initial install succeeds");

    let skill = claude.join("skills/canon/SKILL.md");
    std::fs::remove_file(&skill).unwrap();
    let before_files = files(&claude);
    let before_receipts = store.read().unwrap().setup().all().unwrap();
    assert!(!before_receipts.is_empty());
    assert!(store.read().unwrap().setup().pending().unwrap().is_empty());

    // The lock belongs to the thread that took it, as a running setup's
    // does, so another thread holds it until told to let go.
    let (taken_tx, taken) = std::sync::mpsc::sync_channel(1);
    let (release, release_rx) = std::sync::mpsc::sync_channel::<()>(1);
    let holder = {
        let store = store.clone();
        std::thread::spawn(move || {
            let held = store.try_hold("setup").unwrap().expect("the lock is free");
            taken_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            drop(held);
        })
    };
    taken.recv().unwrap();

    for command in [
        Command::Install {
            providers: Vec::new(),
        },
        Command::Remove {
            providers: Vec::new(),
        },
    ] {
        let (outcome, _) = setup::exec(&runtime, &origin, command).into_parts();
        let err = outcome.expect_err("held setup.lock refuses setup");
        assert_eq!(err.code(), "concurrent_edit", "{err}");
        assert_eq!(files(&claude), before_files);
        assert_eq!(
            store.read().unwrap().setup().all().unwrap(),
            before_receipts
        );
        assert!(store.read().unwrap().setup().pending().unwrap().is_empty());
    }

    // Unrelated store work proceeds while setup.lock is held.
    let item = NewItem {
        canon: Some(String::from("house")),
        dir: PathBuf::from("."),
        kind: Kind::Gap,
        rule: String::from("STD-02@1 §R1"),
        repo: None,
        at: None,
        text: String::from("setup gate does not block store writes"),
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

    release.send(()).unwrap();
    holder.join().unwrap();

    setup::exec(
        &runtime,
        &origin,
        Command::Install {
            providers: Vec::new(),
        },
    )
    .into_parts()
    .0
    .expect("install succeeds after release");
    assert!(skill.is_file());
    assert_eq!(
        store.read().unwrap().setup().all().unwrap(),
        before_receipts
    );
    assert!(store.read().unwrap().setup().pending().unwrap().is_empty());

    setup::exec(
        &runtime,
        &origin,
        Command::Remove {
            providers: Vec::new(),
        },
    )
    .into_parts()
    .0
    .expect("remove succeeds after release");
    assert!(files(&claude).is_empty());
    assert!(store.read().unwrap().setup().all().unwrap().is_empty());
    assert!(store.read().unwrap().setup().pending().unwrap().is_empty());
}
