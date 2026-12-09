//! Two syncs of one adopter cannot overlap: while one holds the adopter's
//! directory lock, a second, whatever commit or data root it selects, is
//! refused as `concurrent_edit` and writes nothing; once the lock is
//! released, a sync at another commit leaves the adopter at that one pin,
//! its lock, checksums, rule files and instruction block in agreement. Two
//! adopters never share a lock, even when their names differ only in bytes
//! that are not UTF-8, and every spelling of one adopter selects its lock.
//! The tests hold the lock themselves, as a running sync would, so each
//! overlap is deterministic (STD-04 R6). They build real repositories in
//! their own temporary root (STD-03 R20).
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
    reason = "a test sets up repositories with files and git; production code may not"
)]
#![cfg(unix)]

use canon_core::app::sync::{self, Command, Outcome};
use canon_core::{Origin, Runtime, State, Surface};
use canon_store::Store;
use cw_testkit::TempRoot;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;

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

/// A canon of two commits, the second changing one file: the canon's path,
/// then the first and the second commit.
fn two_commit_canon(temp: &TempRoot) -> (PathBuf, String, String) {
    let canon = temp.path().join("canon");
    copy(Path::new(CANON), &canon);
    git(temp, &canon, &["init", "-q"]);
    git(temp, &canon, &["add", "-A"]);
    git(temp, &canon, &["commit", "-qm", "one"]);
    let first = git(temp, &canon, &["rev-parse", "HEAD"]);
    let why = canon.join("standards/STD-01-commit-messages/why.md");
    let mut text = std::fs::read_to_string(&why).unwrap();
    text.push_str("\nMore reasons.\n");
    std::fs::write(&why, text).unwrap();
    git(temp, &canon, &["commit", "-qam", "two"]);
    let second = git(temp, &canon, &["rev-parse", "HEAD"]);
    assert_ne!(first, second);
    (canon, first, second)
}

/// Write the declaration and the instruction file of an adopter into `dir`.
fn write_adopter(dir: &Path) {
    // The declared source is the canon `two_commit_canon` makes beside the
    // adopter, which sync asks whether the commit it pins is on it.
    let source = dir.parent().unwrap().join("canon");
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "[adopt]\ncanon = {:?}\nstandards = [\"STD-01\"]\n",
            source.display().to_string()
        ),
    )
    .unwrap();
    std::fs::write(dir.join("AGENTS.md"), "# Agents\n").unwrap();
}

/// A new adopter named `adopter-` and then `byte`. Bytes `0xfe` and `0xff`
/// are never UTF-8, so two such adopters differ only in a byte that a lossy
/// decode would replace. `None` where the filesystem refuses a name that is
/// not UTF-8 (APFS on macOS answers `EILSEQ`), so the case cannot arise.
fn non_utf8_adopter(temp: &TempRoot, byte: u8) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    let mut name = b"adopter-".to_vec();
    name.push(byte);
    let dir = temp.path().join(OsStr::from_bytes(&name));
    match std::fs::create_dir_all(&dir) {
        Ok(()) => {}
        Err(err) if err.raw_os_error() == Some(libc_eilseq()) => return None,
        Err(err) => panic!("{}: {err}", dir.display()),
    }
    write_adopter(&dir);
    Some(dir)
}

/// `EILSEQ`, the error a filesystem gives for a name it will not store.
fn libc_eilseq() -> i32 {
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        92
    } else {
        84
    }
}

/// Take the directory lock on a thread of its own, as a running sync's thread
/// does, and return once it is held. The lock stays held until a unit is
/// sent on the returned channel; joining the thread then ends it.
fn hold(root: &Path) -> (SyncSender<()>, JoinHandle<()>) {
    // Each channel carries one unit, so capacity 1 never blocks its sender.
    let (taken_tx, taken) = mpsc::sync_channel(1);
    let (release, release_rx) = mpsc::sync_channel::<()>(1);
    let root = root.to_path_buf();
    let holder = std::thread::spawn(move || {
        let held = std::fs::File::open(root).unwrap();
        held.try_lock().unwrap();
        taken_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        held.unlock().unwrap();
        drop(held);
    });
    taken.recv().unwrap();
    (release, holder)
}

#[test]
fn a_second_sync_while_one_holds_the_lock_is_refused_and_writes_nothing() {
    let temp = TempRoot::new("CANON").unwrap();
    let (canon, first, second) = two_commit_canon(&temp);
    let adopter = temp.path().join("adopter");
    std::fs::create_dir_all(&adopter).unwrap();
    write_adopter(&adopter);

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

    let (release, holder) = hold(&adopter);
    for to in [&second, &first] {
        let (refused, _) = sync::exec(&runtime, &origin, command(to)).into_parts();
        let err = refused.expect_err("an overlapping sync is refused");
        assert_eq!(err.code(), "concurrent_edit", "{err}");
        #[cfg(target_os = "linux")]
        assert!(
            err.to_string()
                .contains(&format!("pid {}", std::process::id())),
            "{err}"
        );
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

#[test]
fn different_data_roots_cannot_sync_the_same_adopter_at_once() {
    let temp = TempRoot::new("CANON").unwrap();
    let (canon, first, second) = two_commit_canon(&temp);
    let adopter = temp.path().join("adopter");
    std::fs::create_dir_all(&adopter).unwrap();
    write_adopter(&adopter);
    let data_a = temp.path().join("data-a");
    let data_b = temp.path().join("data-b");
    let runtime = |data: &Path| {
        let state =
            State::new(Store::open(data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
        Runtime::new(data, state)
    };
    let origin = Origin::new(Surface::CLI, None);
    let command = |to: &str| Command::Vendor {
        root: adopter.clone(),
        to: Some(to.to_owned()),
        canon: Some(canon.clone()),
    };
    let (done, _) = sync::exec(&runtime(&data_a), &origin, command(&first)).into_parts();
    done.expect("initial sync");
    let pinned = files(&adopter);

    // Hold the same directory lock as the production sync, without timing races.
    let held = std::fs::File::open(&adopter).unwrap();
    held.try_lock().unwrap();
    let (refused, _) = sync::exec(&runtime(&data_b), &origin, command(&second)).into_parts();
    let err = refused.expect_err("a different data root must still contend");
    assert_eq!(err.code(), "concurrent_edit", "{err}");
    assert_eq!(files(&adopter), pinned);
    held.unlock().unwrap();
    drop(held);
    let (done, _) = sync::exec(&runtime(&data_b), &origin, command(&second)).into_parts();
    done.expect("sync proceeds after release");
    assert_ne!(files(&adopter), pinned);
}

#[test]
fn adopters_whose_names_differ_only_in_non_utf8_bytes_sync_independently() {
    let temp = TempRoot::new("CANON").unwrap();
    let (canon, first, _second) = two_commit_canon(&temp);
    let (Some(one), Some(other)) = (non_utf8_adopter(&temp, 0xfe), non_utf8_adopter(&temp, 0xff))
    else {
        return;
    };
    assert_ne!(
        sync::lock_name(&one).unwrap(),
        sync::lock_name(&other).unwrap(),
    );

    let data = temp.path().join("data");
    let store = Store::open(&data);
    let state = State::new(store.clone()).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let command = |root: &Path| Command::Vendor {
        root: root.to_path_buf(),
        to: Some(first.clone()),
        canon: Some(canon.clone()),
    };

    // While `one` holds its lock, a sync of `other` under the same data
    // directory runs to completion rather than contending for it.
    let (release, holder) = hold(&one);
    let (done, _) = sync::exec(&runtime, &origin, command(&other)).into_parts();
    let Outcome::Synced { commit, .. } = done.expect("a sync of another adopter runs");
    assert_eq!(commit, first);
    release.send(()).unwrap();
    holder.join().unwrap();

    let (done, _) = sync::exec(&runtime, &origin, command(&one)).into_parts();
    let Outcome::Synced { commit, .. } = done.expect("the first adopter syncs too");
    assert_eq!(commit, first);
}

#[test]
fn alternate_spellings_of_one_non_utf8_adopter_share_one_sync_scope() {
    let temp = TempRoot::new("CANON").unwrap();
    let (canon, first, _second) = two_commit_canon(&temp);
    let Some(dir) = non_utf8_adopter(&temp, 0xfe) else {
        return;
    };
    let link = temp.path().join("link");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let mut slashed = dir.clone().into_os_string();
    slashed.push("/");
    let spellings = [
        PathBuf::from(slashed),
        dir.join("."),
        temp.path().join(".").join(dir.file_name().unwrap()),
        link,
    ];
    let name = sync::lock_name(&dir).unwrap();
    for spelling in &spellings {
        assert_eq!(
            sync::lock_name(spelling).unwrap(),
            name,
            "{}",
            spelling.display(),
        );
    }

    // A sync holding the lock under one spelling refuses a sync under each
    // other spelling, and writes nothing.
    let data = temp.path().join("data");
    let store = Store::open(&data);
    let state = State::new(store.clone()).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let (release, holder) = hold(&dir);
    let before = files(&dir);
    for spelling in &spellings {
        let command = Command::Vendor {
            root: spelling.clone(),
            to: Some(first.clone()),
            canon: Some(canon.clone()),
        };
        let (refused, _) = sync::exec(&runtime, &origin, command).into_parts();
        let err = refused.expect_err("a sync under another spelling is refused");
        assert_eq!(err.code(), "concurrent_edit", "{err}");
        assert_eq!(files(&dir), before, "the refused sync wrote");
    }
    release.send(()).unwrap();
    holder.join().unwrap();
}
