//! A write that fails after its rename leaves the tree byte-identical: for
//! each directory sync an amend makes, the test fails that one sync, once,
//! after the rename before it landed, and checks that every file is back
//! (docs/design/0-canon/2_design.md §15). The sync failure is injected on this
//! thread (STD-04 R23); each run builds its own repository (STD-03 R20).
//! STD-04 R23: Canon::apply and Canon::write are crate-internal and require
//! thread-local worktree probes to interleave concurrent edits and inject
//! rollback failures.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up a repository with files and git; production code may not"
)]

use canon_store::Store;
use cw_app::{App, AuditMeta};
use cw_testkit::TempRoot;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use crate::app::amend::canon::{Canon, Step, open_for as open_canon_for};
use crate::app::amend::{self, Command, Error, Input};
use crate::worktree::{Mode, Worktree};
use crate::{Origin, Runtime, State, Surface};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The fixture canon.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// The format 2 fixture canon.
const CANON_TWO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon-two");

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

/// Per-test canon assertion callback stored across the `App` boundary.
type CanonCheck = Cell<Option<Box<dyn FnOnce(&Canon)>>>;

/// Per-test `before_compare` callback stored for thread-local dispatch.
type CompareProbe = Cell<Option<Box<dyn FnMut(&Path)>>>;

thread_local! {
    static CANON_CHECK: CanonCheck = const { Cell::new(None) };
    static COMPARE_PROBE: CompareProbe = const { Cell::new(None) };
}

/// Clears the injected failure, including when the test panics.
struct ClearSync;

impl Drop for ClearSync {
    fn drop(&mut self) {
        crate::worktree::fail_sync_at(None);
    }
}

/// Clears all thread-local probes, including when a test panics.
struct ClearProbes;

impl Drop for ClearProbes {
    fn drop(&mut self) {
        crate::worktree::fail_sync_at(None);
        crate::worktree::install_before_compare(None);
        crate::worktree::install_after_compare(|| {});
        crate::worktree::fail_undo_cleanup_when(None);
        crate::app::amend::canon::BEFORE_ROLLBACK_UNDO.with(|slot| slot.set(None));
        CANON_CHECK.with(|slot| slot.set(None));
        COMPARE_PROBE.with(|slot| slot.set(None));
    }
}

/// Minimal `App` wrapper for opening a locked [`Canon`] through `cw_app::exec`.
#[derive(Debug)]
struct CanonProbe;

impl App for CanonProbe {
    type State = State;
    type Command = PathBuf;
    type Outcome = ();
    type Error = Error;

    fn audit(_: &PathBuf) -> Option<AuditMeta> {
        None
    }

    fn run(ctx: &crate::composition::Ctx<'_>, dir: PathBuf) -> Result<(), Error> {
        let canon = open_canon_for(ctx, dir, None)?;
        let check = CANON_CHECK
            .with(Cell::take)
            .expect("with_canon installs CANON_CHECK");
        check(&canon);
        Ok(())
    }

    fn target(_: &()) -> Option<String> {
        None
    }
}

/// Dispatch `before_compare` to the per-test closure stored in `COMPARE_PROBE`.
fn dispatch_before_compare(full: &Path) {
    COMPARE_PROBE.with(|slot| {
        if let Some(mut probe) = slot.take() {
            probe(full);
            let replacement = slot.take();
            slot.set(replacement.or(Some(probe)));
        }
    });
}

/// Install a closure-backed `before_compare` probe on this thread.
fn set_before_compare(probe: impl FnMut(&Path) + 'static) {
    COMPARE_PROBE.with(|slot| slot.set(Some(Box::new(probe))));
    crate::worktree::install_before_compare(Some(dispatch_before_compare));
}

/// Install a closure-backed `BEFORE_ROLLBACK_UNDO` probe on this thread.
fn set_before_rollback_undo(probe: impl FnMut(&str) + 'static) {
    crate::app::amend::canon::BEFORE_ROLLBACK_UNDO.with(|slot| slot.set(Some(Box::new(probe))));
}

/// Copy and commit the format 2 fixture with `STD-01` missing `INDEX.md` and
/// `STD-02`'s `INDEX.md` stale, then run `check` with its opened [`Canon`],
/// the original `STD-01` index bytes, the stale `STD-02` bytes, and the fresh
/// `STD-02` bytes.
fn with_multifile_index_fixture(
    check: impl FnOnce(&Canon, Vec<u8>, Vec<u8>, Vec<u8>) + 'static,
) -> (TempRoot, PathBuf, Vec<u8>) {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON_TWO), &dir);
    let std01_index = dir.join("standards/STD-01-commit-messages/INDEX.md");
    let fresh_std01 = std::fs::read(&std01_index).unwrap();
    std::fs::remove_file(&std01_index).unwrap();
    let std02_index = dir.join("standards/STD-02-todo-comments/INDEX.md");
    let fresh = std::fs::read_to_string(&std02_index).unwrap();
    let fresh_std02 = fresh.clone().into_bytes();
    let stale = fresh.replacen("- R1 · ", "- R1 · stale · ", 1);
    assert_ne!(stale, fresh);
    let stale_std02 = stale.into_bytes();
    std::fs::write(&std02_index, &stale_std02).unwrap();
    commit_fixture(&temp, &dir);
    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let _clear = ClearProbes;
    let returned_stale = stale_std02.clone();
    CANON_CHECK.with(|slot| {
        slot.set(Some(Box::new(move |canon| {
            check(canon, fresh_std01, stale_std02, fresh_std02);
        })));
    });
    let (outcome, _) = cw_app::exec::<CanonProbe>(&runtime, &origin, dir.clone()).into_parts();
    outcome.unwrap();
    (temp, dir, returned_stale)
}

/// Assert no staged `.tmp` or `.del` scratch files remain in `directory`.
fn assert_no_temp_files(directory: &Path) {
    let leftovers: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".canon-"))
        .collect();
    assert_eq!(leftovers, Vec::<String>::new());
}

/// Copy and commit the fixture canon at `dir`, then run `check` with its opened [`Canon`].
fn with_canon(setup: impl FnOnce(&Path), check: impl FnOnce(&Canon) + 'static) {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON), &dir);
    setup(&dir);
    commit_fixture(&temp, &dir);
    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    let _clear = ClearProbes;
    CANON_CHECK.with(|slot| slot.set(Some(Box::new(check))));
    let (outcome, _) = cw_app::exec::<CanonProbe>(&runtime, &origin, dir).into_parts();
    outcome.unwrap();
}

/// Whether `path` beneath `canon`'s root has any executable bit set.
fn is_executable(canon: &Canon, path: &str) -> bool {
    std::fs::metadata(canon.worktree.root().join(path))
        .unwrap()
        .permissions()
        .mode()
        & 0o111
        != 0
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

#[test]
fn apply_accepts_unchanged_inputs_and_preserves_create_exec_replace_delete_prune() {
    with_canon(
        |dir| {
            std::fs::create_dir_all(dir.join("standards/gone/sub")).unwrap();
            std::fs::write(dir.join("standards/gone/sub/leaf.txt"), b"bye\n").unwrap();
        },
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let steps = vec![
                Step {
                    path: "standards/extra/nested/tool.sh".to_owned(),
                    before: None,
                    after: Some(b"#!/bin/sh\n".to_vec()),
                    executable: true,
                },
                Step {
                    path: "standards/extra/note.txt".to_owned(),
                    before: None,
                    after: Some(b"note\n".to_vec()),
                    executable: false,
                },
                Step {
                    path: "standards/STD-02-todo-comments/why.md".to_owned(),
                    before: Some(why_before),
                    after: Some(b"updated why\n".to_vec()),
                    executable: false,
                },
                Step {
                    path: "standards/gone/sub/leaf.txt".to_owned(),
                    before: Some(b"bye\n".to_vec()),
                    after: None,
                    executable: false,
                },
            ];
            canon.apply(&steps).unwrap();

            assert_eq!(
                canon
                    .worktree
                    .read("standards/extra/nested/tool.sh")
                    .unwrap(),
                b"#!/bin/sh\n"
            );
            assert!(is_executable(canon, "standards/extra/nested/tool.sh"));
            assert_eq!(
                canon.worktree.read("standards/extra/note.txt").unwrap(),
                b"note\n"
            );
            assert!(!is_executable(canon, "standards/extra/note.txt"));
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                b"updated why\n"
            );
            assert!(
                !canon
                    .worktree
                    .exists("standards/gone/sub/leaf.txt")
                    .unwrap()
            );
            assert!(!canon.worktree.exists("standards/gone/sub").unwrap());
            assert!(!canon.worktree.exists("standards/gone").unwrap());
        },
    );
}

#[test]
fn write_accepts_unchanged_inputs_and_preserves_plain_create_and_replace() {
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let files = vec![
                (
                    "STD-02-todo-comments/NEW.md".to_owned(),
                    None,
                    b"new\n".to_vec(),
                ),
                (
                    "STD-02-todo-comments/why.md".to_owned(),
                    Some(why_before),
                    b"updated why\n".to_vec(),
                ),
            ];
            canon.write(&files).unwrap();

            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/NEW.md")
                    .unwrap(),
                b"new\n"
            );
            assert!(!is_executable(
                canon,
                "standards/STD-02-todo-comments/NEW.md"
            ));
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                b"updated why\n"
            );

            // Plain writes never create missing parent directories.
            let missing_parent = canon
                .write(&[("missing-dir/file.md".to_owned(), None, b"x".to_vec())])
                .unwrap_err();
            assert_eq!(missing_parent.code(), "file_not_found");
        },
    );
}

#[test]
fn apply_and_write_refuse_preflight_drift_before_writing() {
    // 1. Modified existing file on second entry: apply refuses without writing first entry.
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let checks_path = canon
                .worktree
                .root()
                .join("standards/STD-02-todo-comments/checks.md");
            std::fs::write(&checks_path, b"drifted checks\n").unwrap();

            let err = canon
                .apply(&[
                    Step {
                        path: "standards/STD-02-todo-comments/why.md".to_owned(),
                        before: Some(why_before.clone()),
                        after: Some(b"new why\n".to_vec()),
                        executable: false,
                    },
                    Step {
                        path: "standards/STD-02-todo-comments/checks.md".to_owned(),
                        before: Some(b"stale expected\n".to_vec()),
                        after: Some(b"new checks\n".to_vec()),
                        executable: false,
                    },
                ])
                .unwrap_err();
            assert_eq!(err.code(), "concurrent_edit");
            assert!(err.to_string().contains(
                "standards/STD-02-todo-comments/checks.md changed while the change was prepared"
            ));
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                why_before
            );
        },
    );

    // 2. Unexpected file when before is None, and deleted file when before is Some: write refuses.
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            std::fs::write(
                canon
                    .worktree
                    .root()
                    .join("standards/STD-02-todo-comments/NEW.md"),
                b"unexpected\n",
            )
            .unwrap();

            let err = canon
                .write(&[
                    (
                        "STD-02-todo-comments/why.md".to_owned(),
                        Some(why_before.clone()),
                        b"new why\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/NEW.md".to_owned(),
                        None,
                        b"ours\n".to_vec(),
                    ),
                ])
                .unwrap_err();
            assert_eq!(err.code(), "concurrent_edit");
            assert!(err.to_string().contains(
                "standards/STD-02-todo-comments/NEW.md changed while the change was prepared"
            ));
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                why_before
            );

            std::fs::remove_file(
                canon
                    .worktree
                    .root()
                    .join("standards/STD-02-todo-comments/checks.md"),
            )
            .unwrap();
            let deleted_err = canon
                .write(&[
                    (
                        "STD-02-todo-comments/why.md".to_owned(),
                        Some(why_before.clone()),
                        b"new why\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/checks.md".to_owned(),
                        Some(b"expected\n".to_vec()),
                        b"new checks\n".to_vec(),
                    ),
                ])
                .unwrap_err();
            assert_eq!(deleted_err.code(), "concurrent_edit");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                why_before
            );
        },
    );
}

#[test]
fn apply_rolls_back_on_changed_excluding_current_and_on_sync_failure_including_current() {
    // Changed excludes the failing step (preserving peer's edit) and undoes prior steps + prunes.
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let checks_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/checks.md")
                .unwrap();
            let main_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/STD-02.md")
                .unwrap();

            set_before_compare(|full| {
                if full.ends_with("STD-02.md") {
                    std::fs::write(full, b"peer-main\n").unwrap();
                }
            });

            let steps = vec![
                Step {
                    path: "standards/created/sub/a.sh".to_owned(),
                    before: None,
                    after: Some(b"#!/bin/sh\n".to_vec()),
                    executable: true,
                },
                Step {
                    path: "standards/STD-02-todo-comments/why.md".to_owned(),
                    before: Some(why_before.clone()),
                    after: Some(b"why-2\n".to_vec()),
                    executable: false,
                },
                Step {
                    path: "standards/STD-02-todo-comments/checks.md".to_owned(),
                    before: Some(checks_before.clone()),
                    after: None,
                    executable: false,
                },
                Step {
                    path: "standards/STD-02-todo-comments/STD-02.md".to_owned(),
                    before: Some(main_before),
                    after: Some(b"main-2\n".to_vec()),
                    executable: false,
                },
            ];
            let err = canon.apply(&steps).unwrap_err();
            assert_eq!(err.code(), "concurrent_edit");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/STD-02.md")
                    .unwrap(),
                b"peer-main\n"
            );
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/checks.md")
                    .unwrap(),
                checks_before
            );
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                why_before
            );
            assert!(!canon.worktree.exists("standards/created/sub/a.sh").unwrap());
            assert!(!canon.worktree.exists("standards/created").unwrap());
        },
    );

    // Non-Changed/Exists error includes the failing step, restores deleted executable, and prunes.
    with_canon(
        |dir| {
            Worktree::new(dir.to_path_buf())
                .write(
                    "standards/exec.sh",
                    b"#!/bin/sh\nexit 0\n",
                    Mode::Executable,
                )
                .unwrap();
        },
        |canon| {
            let main_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/STD-02.md")
                .unwrap();
            crate::worktree::fail_sync_at(Some(3));

            let steps = vec![
                Step {
                    path: "standards/created/sub/a.txt".to_owned(),
                    before: None,
                    after: Some(b"created\n".to_vec()),
                    executable: false,
                },
                Step {
                    path: "standards/exec.sh".to_owned(),
                    before: Some(b"#!/bin/sh\nexit 0\n".to_vec()),
                    after: None,
                    executable: true,
                },
                Step {
                    path: "standards/STD-02-todo-comments/STD-02.md".to_owned(),
                    before: Some(main_before.clone()),
                    after: Some(b"main-2\n".to_vec()),
                    executable: false,
                },
            ];
            let err = canon.apply(&steps).unwrap_err();
            assert_eq!(err.code(), "io_failed");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/STD-02.md")
                    .unwrap(),
                main_before
            );
            assert_eq!(
                canon.worktree.read("standards/exec.sh").unwrap(),
                b"#!/bin/sh\nexit 0\n"
            );
            assert!(is_executable(canon, "standards/exec.sh"));
            assert!(!canon.worktree.exists("standards/created").unwrap());
        },
    );
}

#[test]
fn write_rolls_back_on_exists_excluding_current_and_on_sync_failure_without_pruning() {
    // Exists excludes current entry and rolls back earlier create
    // (remove_unchanged without prune) and replace.
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let taken = canon
                .worktree
                .root()
                .join("standards/STD-02-todo-comments/taken.md");
            let taken_clone = taken.clone();
            crate::worktree::install_after_compare(move || {
                std::fs::write(&taken_clone, b"peer-taken\n").unwrap();
            });

            let err = canon
                .write(&[
                    (
                        "STD-02-todo-comments/created.md".to_owned(),
                        None,
                        b"created\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/why.md".to_owned(),
                        Some(why_before.clone()),
                        b"why-2\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/taken.md".to_owned(),
                        None,
                        b"ours\n".to_vec(),
                    ),
                ])
                .unwrap_err();
            assert_eq!(err.code(), "path_exists");
            assert_eq!(std::fs::read(&taken).unwrap(), b"peer-taken\n");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                why_before
            );
            assert!(
                !canon
                    .worktree
                    .exists("standards/STD-02-todo-comments/created.md")
                    .unwrap()
            );
            assert!(
                canon
                    .worktree
                    .exists("standards/STD-02-todo-comments")
                    .unwrap()
            );
        },
    );

    // Sync failure on write includes the current entry; empty parent of created file is NOT pruned.
    with_canon(
        |dir| {
            std::fs::create_dir_all(dir.join("standards/empty-parent")).unwrap();
        },
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            crate::worktree::fail_sync_at(Some(2));

            let err = canon
                .write(&[
                    (
                        "empty-parent/created.md".to_owned(),
                        None,
                        b"created\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/why.md".to_owned(),
                        Some(why_before.clone()),
                        b"why-2\n".to_vec(),
                    ),
                ])
                .unwrap_err();
            assert_eq!(err.code(), "io_failed");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                why_before
            );
            assert!(
                !canon
                    .worktree
                    .exists("standards/empty-parent/created.md")
                    .unwrap()
            );
            assert!(canon.worktree.is_dir("standards/empty-parent").unwrap());
        },
    );
}

#[test]
fn apply_and_write_preserve_intervening_foreign_bytes_during_rollback() {
    // apply: intervening foreign bytes on a created file and at a deleted path are preserved.
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let checks_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/checks.md")
                .unwrap();
            let root = canon.worktree.root().to_path_buf();
            crate::worktree::install_after_compare(move || {
                std::fs::write(root.join("standards/created/a.txt"), b"foreign-a\n").unwrap();
                std::fs::write(
                    root.join("standards/STD-02-todo-comments/checks.md"),
                    b"foreign-checks\n",
                )
                .unwrap();
            });
            crate::worktree::fail_sync_at(Some(3));

            let err = canon
                .apply(&[
                    Step {
                        path: "standards/created/a.txt".to_owned(),
                        before: None,
                        after: Some(b"ours-a\n".to_vec()),
                        executable: false,
                    },
                    Step {
                        path: "standards/STD-02-todo-comments/checks.md".to_owned(),
                        before: Some(checks_before),
                        after: None,
                        executable: false,
                    },
                    Step {
                        path: "standards/STD-02-todo-comments/why.md".to_owned(),
                        before: Some(why_before.clone()),
                        after: Some(b"ours-why\n".to_vec()),
                        executable: false,
                    },
                ])
                .unwrap_err();
            assert_eq!(err.code(), "io_failed");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                why_before
            );
            assert_eq!(
                canon.worktree.read("standards/created/a.txt").unwrap(),
                b"foreign-a\n"
            );
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/checks.md")
                    .unwrap(),
                b"foreign-checks\n"
            );
        },
    );

    // write: intervening foreign bytes on both a created file and a replaced file are preserved.
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let main_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/STD-02.md")
                .unwrap();
            let root = canon.worktree.root().to_path_buf();
            set_before_compare(move |full| {
                let why = root.join("standards/STD-02-todo-comments/why.md");
                if full.ends_with("STD-02.md")
                    && std::fs::read(&why).ok().as_deref() == Some(b"ours-why\n".as_slice())
                {
                    std::fs::write(&why, b"foreign-why\n").unwrap();
                    std::fs::write(
                        root.join("standards/STD-02-todo-comments/NEW.md"),
                        b"foreign-new\n",
                    )
                    .unwrap();
                }
            });
            crate::worktree::fail_sync_at(Some(3));

            let err = canon
                .write(&[
                    (
                        "STD-02-todo-comments/NEW.md".to_owned(),
                        None,
                        b"ours-new\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/why.md".to_owned(),
                        Some(why_before),
                        b"ours-why\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/STD-02.md".to_owned(),
                        Some(main_before.clone()),
                        b"ours-main\n".to_vec(),
                    ),
                ])
                .unwrap_err();
            assert_eq!(err.code(), "io_failed");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/STD-02.md")
                    .unwrap(),
                main_before
            );
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/why.md")
                    .unwrap(),
                b"foreign-why\n"
            );
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/NEW.md")
                    .unwrap(),
                b"foreign-new\n"
            );
        },
    );
}

#[test]
fn apply_and_write_report_rollback_failures_and_remaining_paths_in_reverse_order() {
    // Rollback read failures (Link and NotRegular) on apply report paths in reverse order.
    with_canon(
        |_| {},
        |canon| {
            let main_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/STD-02.md")
                .unwrap();
            let root = canon.worktree.root().to_path_buf();
            crate::worktree::install_after_compare(move || {
                let first = root.join("standards/created/first.txt");
                let second = root.join("standards/created/second.txt");
                std::fs::remove_file(&first).unwrap();
                std::os::unix::fs::symlink("elsewhere", &first).unwrap();
                std::fs::remove_file(&second).unwrap();
                std::fs::create_dir(&second).unwrap();
            });
            crate::worktree::fail_sync_at(Some(3));

            let err = canon
                .apply(&[
                    Step {
                        path: "standards/created/first.txt".to_owned(),
                        before: None,
                        after: Some(b"first\n".to_vec()),
                        executable: false,
                    },
                    Step {
                        path: "standards/created/second.txt".to_owned(),
                        before: None,
                        after: Some(b"second\n".to_vec()),
                        executable: false,
                    },
                    Step {
                        path: "standards/STD-02-todo-comments/STD-02.md".to_owned(),
                        before: Some(main_before.clone()),
                        after: Some(b"main-2\n".to_vec()),
                        executable: false,
                    },
                ])
                .unwrap_err();
            assert_eq!(err.code(), "rollback_failed");
            let Error::Rollback {
                write,
                cleanup,
                remaining,
            } = err
            else {
                panic!("expected Error::Rollback, got {err:?}");
            };
            assert_eq!(write.code(), "io_failed");
            assert_eq!(
                remaining,
                vec![
                    "standards/created/second.txt",
                    "standards/created/first.txt",
                ]
            );
            assert_eq!(cleanup.len(), 2);
            assert_eq!(cleanup[0].code(), "path_not_regular");
            assert_eq!(cleanup[1].code(), "path_link");
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/STD-02.md")
                    .unwrap(),
                main_before
            );
        },
    );

    // Undo-write failures during write rollback report cleanup and remaining in reverse order.
    with_canon(
        |_| {},
        |canon| {
            let why_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/why.md")
                .unwrap();
            let main_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/STD-02.md")
                .unwrap();
            set_before_compare(|full| {
                if full.ends_with("STD-02.md")
                    && std::fs::read(full).ok().as_deref() == Some(b"main-2\n".as_slice())
                {
                    std::fs::write(full, b"peer-main-undo\n").unwrap();
                } else if full.ends_with("why.md")
                    && std::fs::read(full).ok().as_deref() == Some(b"why-2\n".as_slice())
                {
                    std::fs::write(full, b"peer-why-undo\n").unwrap();
                }
            });
            crate::worktree::fail_sync_at(Some(2));

            let err = canon
                .write(&[
                    (
                        "STD-02-todo-comments/why.md".to_owned(),
                        Some(why_before),
                        b"why-2\n".to_vec(),
                    ),
                    (
                        "STD-02-todo-comments/STD-02.md".to_owned(),
                        Some(main_before),
                        b"main-2\n".to_vec(),
                    ),
                ])
                .unwrap_err();
            assert_eq!(err.code(), "rollback_failed");
            let Error::Rollback {
                write,
                cleanup,
                remaining,
            } = err
            else {
                panic!("expected Error::Rollback, got {err:?}");
            };
            assert_eq!(write.code(), "io_failed");
            assert_eq!(
                remaining,
                vec![
                    "standards/STD-02-todo-comments/STD-02.md",
                    "standards/STD-02-todo-comments/why.md",
                ]
            );
            assert_eq!(cleanup.len(), 2);
            assert_eq!(cleanup[0].code(), "concurrent_edit");
            assert_eq!(cleanup[1].code(), "concurrent_edit");
        },
    );
}

#[test]
fn concurrent_edit_after_rollback_byte_check_survives_undo_of_new_index() {
    let (_temp, dir, stale_std02) =
        with_multifile_index_fixture(|canon, fresh_std01, stale_std02, fresh_std02| {
            let target_dir = canon.worktree.root().to_path_buf();
            set_before_rollback_undo(move |path| {
                if path == "standards/STD-01-commit-messages/INDEX.md" {
                    let full = target_dir.join(path);
                    let staged = full.with_extension("foreign");
                    std::fs::write(&staged, b"foreign-index\n").unwrap();
                    std::fs::rename(&staged, &full).unwrap();
                }
            });
            crate::worktree::fail_sync_at(Some(2));

            let err = canon
                .write(&[
                    (
                        "STD-01-commit-messages/INDEX.md".to_owned(),
                        None,
                        fresh_std01,
                    ),
                    (
                        "STD-02-todo-comments/INDEX.md".to_owned(),
                        Some(stale_std02),
                        fresh_std02,
                    ),
                ])
                .unwrap_err();
            let err: cw_base::Error = err.into();
            assert_eq!(err.code(), "rollback_failed", "{err}");
            let message = err.to_string();
            assert!(
                message.contains("Changed { path: \"standards/STD-01-commit-messages/INDEX.md\" }"),
                "{message}"
            );
            assert!(
                message.contains("may differ: [\"standards/STD-01-commit-messages/INDEX.md\"]"),
                "{message}"
            );
        });
    assert_eq!(
        std::fs::read(dir.join("standards/STD-01-commit-messages/INDEX.md")).unwrap(),
        b"foreign-index\n"
    );
    assert_eq!(
        std::fs::read(dir.join("standards/STD-02-todo-comments/INDEX.md")).unwrap(),
        stale_std02
    );
    assert_no_temp_files(&dir.join("standards/STD-01-commit-messages"));
    assert_no_temp_files(&dir.join("standards/STD-02-todo-comments"));
}

#[test]
fn multifile_write_failure_without_concurrent_edit_removes_created_index_and_restores_others() {
    let (_temp, dir, stale_std02) =
        with_multifile_index_fixture(|canon, fresh_std01, stale_std02, fresh_std02| {
            crate::worktree::fail_sync_at(Some(2));

            let err = canon
                .write(&[
                    (
                        "STD-01-commit-messages/INDEX.md".to_owned(),
                        None,
                        fresh_std01,
                    ),
                    (
                        "STD-02-todo-comments/INDEX.md".to_owned(),
                        Some(stale_std02),
                        fresh_std02,
                    ),
                ])
                .unwrap_err();
            let err: cw_base::Error = err.into();
            assert_eq!(err.code(), "io_failed", "{err}");
        });
    assert!(
        !dir.join("standards/STD-01-commit-messages/INDEX.md")
            .exists()
    );
    assert_eq!(
        std::fs::read(dir.join("standards/STD-02-todo-comments/INDEX.md")).unwrap(),
        stale_std02
    );
    assert_no_temp_files(&dir.join("standards/STD-01-commit-messages"));
    assert_no_temp_files(&dir.join("standards/STD-02-todo-comments"));
}

#[test]
fn deletion_after_rollback_byte_check_treats_new_index_as_rolled_back() {
    let (_temp, dir, stale_std02) =
        with_multifile_index_fixture(|canon, fresh_std01, stale_std02, fresh_std02| {
            let target_dir = canon.worktree.root().to_path_buf();
            set_before_rollback_undo(move |path| {
                if path == "standards/STD-01-commit-messages/INDEX.md" {
                    std::fs::remove_file(target_dir.join(path)).unwrap();
                }
            });
            crate::worktree::fail_sync_at(Some(2));

            let err = canon
                .write(&[
                    (
                        "STD-01-commit-messages/INDEX.md".to_owned(),
                        None,
                        fresh_std01,
                    ),
                    (
                        "STD-02-todo-comments/INDEX.md".to_owned(),
                        Some(stale_std02),
                        fresh_std02,
                    ),
                ])
                .unwrap_err();
            let err: cw_base::Error = err.into();
            assert_eq!(err.code(), "io_failed", "{err}");
        });
    assert!(
        !dir.join("standards/STD-01-commit-messages/INDEX.md")
            .exists()
    );
    assert_eq!(
        std::fs::read(dir.join("standards/STD-02-todo-comments/INDEX.md")).unwrap(),
        stale_std02
    );
    assert_no_temp_files(&dir.join("standards/STD-01-commit-messages"));
    assert_no_temp_files(&dir.join("standards/STD-02-todo-comments"));
}

#[test]
fn deletion_after_rollback_byte_check_treats_applied_new_file_as_rolled_back() {
    with_canon(
        |_| {},
        |canon| {
            let main_before = canon
                .worktree
                .read("standards/STD-02-todo-comments/STD-02.md")
                .unwrap();
            let root = canon.worktree.root().to_path_buf();
            set_before_rollback_undo(move |path| {
                if path == "standards/created/sub/a.txt" {
                    std::fs::remove_file(root.join(path)).unwrap();
                }
            });
            crate::worktree::fail_sync_at(Some(2));

            let err = canon
                .apply(&[
                    Step {
                        path: "standards/created/sub/a.txt".to_owned(),
                        before: None,
                        after: Some(b"created\n".to_vec()),
                        executable: false,
                    },
                    Step {
                        path: "standards/STD-02-todo-comments/STD-02.md".to_owned(),
                        before: Some(main_before.clone()),
                        after: Some(b"main-2\n".to_vec()),
                        executable: false,
                    },
                ])
                .unwrap_err();
            assert_eq!(err.code(), "io_failed", "{err}");
            assert!(!canon.worktree.exists("standards/created").unwrap());
            assert_eq!(
                canon
                    .worktree
                    .read("standards/STD-02-todo-comments/STD-02.md")
                    .unwrap(),
                main_before
            );
        },
    );
}
