//! Regression coverage for `baseline` with absent paths at initial stamp and
//! ordinary unchanged paths, synchronized deterministically through the
//! worktree's post-stamp probe: the generation stamp `check`'s scan takes
//! after reading the baseline and again after the scripts ran is where a
//! test edits the tree.
//! STD-04 R23: stamp-race interleaving needs the post-stamp probe unavailable via CLI.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture repositories and files; production code may not"
)]

use canon_store::Store;
use cw_testkit::TempRoot;
use std::cell::Cell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::app::baseline::{self, Command, Outcome};
use crate::app::sync;
use crate::format::{baseline as file, config};
use crate::worktree::{clear_after_stamp, install_after_stamp};
use crate::{Kind, Origin, Runtime, State, Surface};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The fixture canon.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// A baseline entry the scripts' one finding no longer backs in full, so the
/// rewrite lowers it.
const LOWER: &str = "STD-02 §R1\t2\tsrc/main.rs\n";

/// A baseline entry no script finding backs, so the rewrite removes it.
const STALE: &str = "STD-02 §R1\t1\tsrc/main.rs\n";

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

/// The vendored directory the adopter declares, relative to its root.
fn vendored(adopter: &Path) -> String {
    let text = std::fs::read_to_string(adopter.join(config::FILE)).unwrap();
    config::read(&text).unwrap().adopt.unwrap().path
}

fn baseline_main(runtime: &Runtime, adopter: &Path) -> Result<Outcome, crate::Error> {
    let origin = Origin::new(Surface::CLI, None);
    baseline::exec(
        runtime,
        &origin,
        Command::Baseline {
            root: adopter.to_path_buf(),
            admit: None,
        },
    )
    .into_parts()
    .0
}

/// Whether `paths` is the stamp the scan takes of the vendor generation.
fn is_generation(paths: &[&str]) -> bool {
    paths.len() > 2 && paths[0] == config::FILE
}

/// A probe that runs `act` at the scan's second generation stamp, after the
/// scripts ran and before the baseline compares its stamps.
fn after_scripts(act: impl Fn(&Path) + 'static) -> impl FnMut(&Path, &[&str]) + 'static {
    let seen = Rc::new(Cell::new(0_u32));
    move |root, paths| {
        if is_generation(paths) {
            seen.set(seen.get() + 1);
            if seen.get() == 2 {
                act(root);
            }
        }
    }
}

#[test]
fn baseline_refuses_baseline_created_before_read_and_removed_before_commit_with_equal_bytes() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);

    let _clear = ClearAfterStamp;
    install_after_stamp({
        let mut later = after_scripts(|root| std::fs::remove_file(root.join(file::FILE)).unwrap());
        move |root, paths| {
            if paths == [file::FILE] {
                std::fs::write(root.join(file::FILE), "").unwrap();
            }
            later(root, paths);
        }
    });

    let error = baseline_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert!(!adopter.join(file::FILE).exists());
}

#[test]
fn baseline_refuses_baseline_created_before_read_and_removed_before_commit_with_other_bytes() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    std::fs::write(adopter.join("src/main.rs"), "// TODO fix\n").unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp({
        let mut later = after_scripts(|root| std::fs::remove_file(root.join(file::FILE)).unwrap());
        move |root, paths| {
            if paths == [file::FILE] {
                std::fs::write(root.join(file::FILE), LOWER).unwrap();
            }
            later(root, paths);
        }
    });

    let error = baseline_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert!(!adopter.join(file::FILE).exists());
}

#[test]
fn baseline_refuses_declaration_created_before_read_and_removed_before_commit() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let declaration = std::fs::read(adopter.join(config::FILE)).unwrap();
    std::fs::remove_file(adopter.join(config::FILE)).unwrap();
    std::fs::write(adopter.join(file::FILE), STALE).unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp({
        let mut later =
            after_scripts(|root| std::fs::remove_file(root.join(config::FILE)).unwrap());
        move |root, paths| {
            if paths == [config::FILE] {
                std::fs::write(root.join(config::FILE), &declaration).unwrap();
            }
            later(root, paths);
        }
    });

    let error = baseline_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert_eq!(
        std::fs::read_to_string(adopter.join(file::FILE)).unwrap(),
        STALE
    );
}

#[test]
fn baseline_refuses_declaration_removed_after_read_before_scan_as_concurrent_edit() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let path = vendored(&adopter);
    let declaration = std::fs::read(adopter.join(config::FILE)).unwrap();
    std::fs::remove_file(adopter.join(config::FILE)).unwrap();
    std::fs::write(adopter.join(file::FILE), STALE).unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp(move |root, paths| {
        if paths == [config::FILE] {
            std::fs::write(root.join(config::FILE), &declaration).unwrap();
        } else if paths == [path.as_str()] {
            std::fs::remove_file(root.join(config::FILE)).unwrap();
        }
    });

    let error = baseline_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert_eq!(
        std::fs::read_to_string(adopter.join(file::FILE)).unwrap(),
        STALE
    );
}

#[test]
fn baseline_refuses_missing_declaration_as_not_declared() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    std::fs::remove_file(adopter.join(config::FILE)).unwrap();
    std::fs::write(adopter.join(file::FILE), STALE).unwrap();

    let error = baseline_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "adopt_not_declared");
    assert_eq!(error.kind(), Kind::Refused);
    assert_eq!(
        std::fs::read_to_string(adopter.join(file::FILE)).unwrap(),
        STALE
    );
}

#[test]
fn baseline_refuses_vendored_directory_created_before_read_and_removed_before_commit() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let path = vendored(&adopter);
    let aside = temp.path().join("aside");
    std::fs::rename(adopter.join(&path), &aside).unwrap();
    std::fs::write(adopter.join(file::FILE), STALE).unwrap();

    let _clear = ClearAfterStamp;
    install_after_stamp({
        let (back, away) = (aside.clone(), aside);
        let mut later = after_scripts({
            let path = path.clone();
            move |root| std::fs::rename(root.join(&path), &away).unwrap()
        });
        move |root, paths| {
            if paths == [path.as_str()] {
                std::fs::rename(&back, root.join(paths[0])).unwrap();
            }
            later(root, paths);
        }
    });

    let error = baseline_main(&runtime, &adopter).unwrap_err();
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), Kind::Busy);
    assert_eq!(
        std::fs::read_to_string(adopter.join(file::FILE)).unwrap(),
        STALE
    );
}

#[test]
fn baseline_refuses_entries_changed_after_scripts() {
    for (path, action) in [
        (config::FILE, "change"),
        (config::FILE, "remove"),
        (file::FILE, "create"),
        (file::FILE, "change"),
        (file::FILE, "remove"),
    ] {
        let temp = TempRoot::new("CANON").unwrap();
        let (runtime, adopter) = synced_adopter(&temp);
        if path == file::FILE && action != "create" {
            std::fs::write(adopter.join(path), STALE).unwrap();
        }
        let _clear = ClearAfterStamp;
        install_after_stamp(after_scripts(move |root| {
            let target = root.join(path);
            if action == "remove" {
                std::fs::remove_file(target).unwrap();
            } else {
                std::fs::write(target, "changed\n").unwrap();
            }
        }));
        let error = baseline_main(&runtime, &adopter).unwrap_err();
        assert_eq!(error.code(), "concurrent_edit", "{path} {action}: {error}");
    }
}
