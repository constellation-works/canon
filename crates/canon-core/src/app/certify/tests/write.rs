//! Regression coverage for `certify` with absent paths at initial stamp
//! and ordinary unchanged paths, synchronized deterministically through the
//! worktree's post-stamp probe.
//!
//! STD-04 R23: races between stamp, read and commit need the in-process post-stamp probe.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture repositories and files; production code may not"
)]

use canon_store::Store;
use cw_testkit::TempRoot;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::app::certify::{self, Command, Outcome};
use crate::app::sync;
use crate::format::{config, ledger};
use crate::worktree::{clear_after_stamp, install_after_stamp};
use crate::{Kind, Origin, Runtime, State, Surface};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The fixture canon.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// Clears the thread-local stamp probe, even on panic.
struct ClearAfterStamp;

impl Drop for ClearAfterStamp {
    fn drop(&mut self) {
        clear_after_stamp();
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

/// Run `git args` in `dir`, requiring success.
fn git(temp: &TempRoot, dir: &Path, args: &[&str]) {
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
}

/// Build a synced, committed adopter of `STD-02` with `src/main.rs` tracked.
fn synced_adopter(temp: &TempRoot) -> (Runtime, PathBuf) {
    let canon = temp.path().join("canon");
    copy(Path::new(CANON), &canon);
    git(temp, &canon, &["init", "-q", "-b", "main"]);
    git(temp, &canon, &["add", "-A"]);
    git(temp, &canon, &["commit", "-qm", "canon v1"]);

    let adopter = temp.path().join("adopter");
    std::fs::create_dir_all(adopter.join("src")).unwrap();
    std::fs::write(
        adopter.join(config::FILE),
        format!(
            "[adopt]\ncanon = {:?}\nstandards = [\"STD-02\"]\n",
            canon.display().to_string()
        ),
    )
    .unwrap();
    std::fs::write(adopter.join("AGENTS.md"), "# Agents\n").unwrap();
    std::fs::write(adopter.join("src/main.rs"), "fn main() {}\n").unwrap();
    git(temp, &adopter, &["init", "-q", "-b", "main"]);

    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let synced = sync::exec(
        &runtime,
        &origin,
        sync::Command::Vendor {
            root: adopter.clone(),
            to: None,
            canon: Some(canon),
            mirrors: None,
            effect: sync::Effect::Write,
        },
    )
    .into_parts()
    .0;
    synced.unwrap();
    git(temp, &adopter, &["add", "-A"]);
    git(temp, &adopter, &["commit", "-qm", "adopt"]);
    (runtime, adopter)
}

fn certify_main(runtime: &Runtime, adopter: &Path) -> Result<Outcome, crate::Error> {
    let origin = Origin::new(Surface::CLI, None);
    certify::exec(
        runtime,
        &origin,
        Command::Certify {
            root: adopter.to_path_buf(),
            standard: "STD-02".to_owned(),
            paths: vec!["src/main.rs".to_owned()],
            open: Vec::new(),
            reader: "a-reader".to_owned(),
        },
    )
    .into_parts()
    .0
}

#[test]
fn certify_writes_ledger_when_stamped_paths_stay_unchanged() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);

    let first = certify_main(&runtime, &adopter).unwrap();
    assert!(matches!(first, Outcome::Certified { .. }));
    let ledger_path = adopter.join(format!("{}/STD-02{}", ledger::DIRECTORY, ledger::EXTENSION));
    let ledger_bytes = std::fs::read_to_string(&ledger_path).unwrap();
    assert!(ledger_bytes.contains("src/main.rs\t"), "{ledger_bytes}");

    let second = certify_main(&runtime, &adopter).unwrap();
    assert!(matches!(second, Outcome::Certified { .. }));
}

#[test]
fn certify_refuses_tracked_file_created_after_stamp_and_modified_before_commit() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    std::fs::remove_file(adopter.join("src/main.rs")).unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp(|root, paths| {
        if paths == ["src/main.rs"] {
            std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        } else if paths == ["canon.certified/STD-02.tsv"] {
            std::fs::write(root.join("src/main.rs"), "fn main() { updated(); }\n").unwrap();
        }
    });

    let error = certify_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert!(!adopter.join(ledger::DIRECTORY).exists());
}

#[test]
fn certify_refuses_tracked_file_created_between_stamp_and_read() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    std::fs::remove_file(adopter.join("src/main.rs")).unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp(|root, paths| {
        if paths == ["src/main.rs"] {
            std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        }
    });

    let error = certify_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert!(!adopter.join(ledger::DIRECTORY).exists());
}

#[test]
fn certify_refuses_tracked_file_created_before_read_and_removed_before_commit() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    std::fs::remove_file(adopter.join("src/main.rs")).unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp(|root, paths| {
        if paths == ["src/main.rs"] {
            std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        } else if paths == ["canon.certified/STD-02.tsv"] {
            std::fs::remove_file(root.join("src/main.rs")).unwrap();
        }
    });

    let error = certify_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert!(!adopter.join(ledger::DIRECTORY).exists());
}

#[test]
fn certify_refuses_declaration_created_between_stamp_and_read() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let declaration = std::fs::read(adopter.join(config::FILE)).unwrap();
    std::fs::remove_file(adopter.join(config::FILE)).unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp(move |root, paths| {
        if paths == [config::FILE] {
            std::fs::write(root.join(config::FILE), &declaration).unwrap();
        }
    });

    let error = certify_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert!(!adopter.join(ledger::DIRECTORY).exists());
}
