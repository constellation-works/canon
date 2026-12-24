//! Regression coverage for `check`'s generation window: the declaration it
//! reports is read between the two stamps, not after them, synchronized
//! through the worktree's post-stamp probe.
//! STD-04 R23: the write lands between two steps of one run, unavailable via CLI.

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
use std::time::Duration;

use crate::app::check::{self, Command, Outcome};
use crate::app::sync;
use crate::format::config;
use crate::script::Ended;
use crate::worktree::{clear_after_stamp, install_after_stamp};
use crate::{Origin, Runtime, State, Surface};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The format 2 fixture canon, which has a `vocabulary.toml`.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon-two");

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

/// Run `git args` in `dir`, for at most a minute, requiring success.
fn git(temp: &TempRoot, dir: &Path, args: &[&str]) {
    let mut command = temp.command("git");
    command
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args);
    let ran = cw_supervise::Run::new(command, Duration::from_secs(60))
        .run()
        .unwrap();
    assert!(
        matches!(ran.end, cw_supervise::End::Exited(status) if status.success()),
        "git {args:?}: {:?} {}",
        ran.end,
        String::from_utf8_lossy(&ran.stderr.bytes)
    );
}

/// Build a synced format 2 adopter of `STD-02` that declares `rust`.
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
            "[adopt]\nformat = 2\nprofile = [\"rust\"]\ncanon = {:?}\nstandards = [\"STD-02\"]\n",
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
    sync::exec(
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
    .0
    .unwrap();
    (runtime, adopter)
}

#[test]
fn check_reports_the_declaration_of_the_generation_it_stamped() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let text = std::fs::read_to_string(adopter.join(config::FILE)).unwrap();
    let path = config::read(&text).unwrap().adopt.unwrap().path;
    let vocabulary = adopter.join(path).join("vocabulary.toml");

    let stamps = Rc::new(Cell::new(0_u32));
    let _clear = ClearAfterStamp;
    install_after_stamp({
        let (stamps, vocabulary) = (Rc::clone(&stamps), vocabulary.clone());
        move |_, paths| {
            // The generation stamp: before the script runs, then after it.
            if paths.len() > 2 && paths[0] == config::FILE {
                stamps.set(stamps.get() + 1);
                if stamps.get() == 2 {
                    std::fs::write(&vocabulary, "").unwrap();
                }
            }
        }
    });

    let outcome = check::exec(
        &runtime,
        &Origin::new(Surface::CLI, None),
        Command::Run {
            root: adopter,
            to: None,
            canon: None,
            base: None,
        },
    )
    .into_parts()
    .0
    .unwrap();

    assert_eq!(stamps.get(), 2);
    assert_eq!(std::fs::read_to_string(vocabulary).unwrap(), "");
    let Outcome::Checked {
        ended,
        lines,
        declaration,
        ..
    } = outcome
    else {
        panic!("not a checked outcome: {outcome:?}");
    };
    assert_eq!(ended, Ended::Exited(0), "{lines:?}");
    assert!(declaration.is_empty(), "{declaration:?}");
}
