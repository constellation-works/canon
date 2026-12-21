//! Store concurrency and private diagnostic storage invariants.
//! STD-04 R23: tests internal lock waits, fixed timestamps and diagnostic retention directly.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "unit tests inspect modes, create symlinks and verify saved diagnostic files"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;
use time::OffsetDateTime;

use crate::error::Error;
use crate::prune::{Step, install_probe};
use crate::{DIAGNOSTIC_RETENTION, Store};

/// What another process does to the oldest capture while it is pruned.
enum Meddling {
    /// Edits the file in place.
    Edit,
    /// Renames a file of its own over the capture.
    Replace,
    /// Writes through a descriptor it opened before the prune began.
    HeldWrite,
    /// Edits through a held descriptor, and saves a new file under the name.
    HeldWriteAndNewFile,
}

/// A write held by another thread until this is dropped, as
/// another process would hold it.
struct HeldElsewhere {
    release: Option<mpsc::SyncSender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for HeldElsewhere {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(thread) = self.thread.take() {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while !thread.is_finished() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "holder thread timed out"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            thread.join().unwrap();
        }
    }
}

/// A write transaction on the store at `root`, open in another thread.
fn hold_write_elsewhere(root: &Path) -> HeldElsewhere {
    let store = Store::open(root);
    held(move |taken, release| {
        store
            .write(|_tx| {
                taken.send(()).unwrap();
                let _ = release.recv_timeout(Duration::from_secs(30));
                Ok(())
            })
            .unwrap();
    })
}

fn held(
    hold: impl FnOnce(mpsc::SyncSender<()>, mpsc::Receiver<()>) + Send + 'static,
) -> HeldElsewhere {
    let (taken_tx, taken_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel::<()>(1);
    let thread = std::thread::spawn(move || hold(taken_tx, release_rx));
    taken_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    HeldElsewhere {
        release: Some(release_tx),
        thread: Some(thread),
    }
}

/// One write that changes nothing, as an app's write would begin; `ran`
/// records whether its closure was reached.
fn write(store: &Store, ran: &mut bool) -> Result<(), cw_base::Error> {
    store.write(|_tx| {
        *ran = true;
        Ok(())
    })
}

#[test]
fn a_write_refuses_when_another_writer_holds_the_lock_and_runs_nothing() {
    let dir = private_tempdir();
    let store = Store::open(dir.path()).with_lock_wait(Duration::from_millis(60));
    let held = hold_write_elsewhere(dir.path());
    let mut ran = false;
    let err = write(&store, &mut ran).unwrap_err();
    assert_eq!(err.code(), "store_locked", "got {err:?}");
    assert!(matches!(
        err.downcast_ref::<Error>(),
        Some(Error::Sqlite(cw_sqlite::Error::Locked { .. }))
    ));
    drop(held);
    assert!(!ran, "a refused write runs nothing");
}

/// A temporary directory that is owner-only whatever the umask, as a store
/// directory must be (STD-05 R9). The kit's temp root is `0700`.
fn private_tempdir() -> cw_testkit::TempRoot {
    cw_testkit::TempRoot::new("CANON").unwrap()
}

#[cfg(unix)]
#[test]
fn save_diagnostic_creates_owner_only_files_and_prunes_oldest_past_retention() {
    let temp = private_tempdir();
    let root = temp.path().join("data");
    let store = Store::open(&root);
    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();

    // Seed an unrelated file once the diagnostics directory exists so pruning
    // proves it only removes canon-written diagnostic logs (STD-03 R29).
    let first = store
        .save_diagnostic_at("inbox-backend", base, b"capture 0")
        .unwrap()
        .path;
    let dir_mode = std::fs::metadata(store.diagnostics_dir())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let file_mode = std::fs::metadata(&first).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700, "diagnostics dir must be owner-only");
    assert_eq!(file_mode, 0o600, "diagnostic file must be owner-only");
    assert_eq!(std::fs::read(&first).unwrap(), b"capture 0");

    let unrelated = store.diagnostics_dir().join("keep-notes.txt");
    std::fs::write(&unrelated, b"operator note").unwrap();
    std::fs::set_permissions(&unrelated, std::fs::Permissions::from_mode(0o600)).unwrap();

    let total = DIAGNOSTIC_RETENTION + 4;
    let mut paths = vec![first];
    for offset in 1..total {
        let when = base + time::Duration::seconds(i64::try_from(offset).unwrap());
        let saved = store
            .save_diagnostic_at("scribe", when, format!("capture {offset}").as_bytes())
            .unwrap();
        assert_eq!(saved.cleanup, Vec::<String>::new(), "save {offset}");
        paths.push(saved.path);
    }

    for stale in &paths[..4] {
        assert!(
            !stale.exists(),
            "oldest diagnostic should be pruned: {stale:?}"
        );
    }
    for kept in &paths[4..] {
        assert!(kept.exists(), "recent diagnostic should remain: {kept:?}");
    }
    assert!(unrelated.exists(), "unrelated file must never be pruned");
}

/// The `.log` files now in the diagnostics directory.
fn logs(store: &Store) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(store.diagnostics_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".log"))
        .collect();
    names.sort();
    names
}

/// Write `bytes` at `path` as an owner-only file, as an operator would.
fn plant(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[cfg(unix)]
#[test]
fn retention_removes_only_unchanged_files_canon_recorded_and_reports_the_rest() {
    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    let at = |offset: usize| base + time::Duration::seconds(i64::try_from(offset).unwrap());

    // An unrelated owner-only note whose name matches the diagnostic scheme
    // and sorts before every save is never canon's to delete.
    let temp = private_tempdir();
    let store = Store::open(temp.path().join("data"));
    let first = store
        .save_diagnostic_at("scribe", at(0), b"capture 0")
        .unwrap()
        .path;
    let note = store
        .diagnostics_dir()
        .join("20200101T000000-000000000Z-scribe-123-0000.log");
    plant(&note, b"operator note");
    let mut last = None;
    for offset in 1..=DIAGNOSTIC_RETENTION + 2 {
        last = Some(
            store
                .save_diagnostic_at("scribe", at(offset), b"capture")
                .unwrap(),
        );
    }
    let last = last.unwrap();
    assert_eq!(std::fs::read(&note).unwrap(), b"operator note");
    assert!(!first.exists(), "the oldest recorded save is pruned");
    assert!(
        last.cleanup
            .iter()
            .any(|line| line.contains("did not record")),
        "{:?}",
        last.cleanup
    );
    assert_eq!(
        logs(&store).len(),
        DIAGNOSTIC_RETENTION + 1,
        "20 saves and the note"
    );

    // A recorded file edited since it was saved is kept and reported, and it
    // leaves the record instead of blocking retention.
    let temp = private_tempdir();
    let store = Store::open(temp.path().join("data"));
    let edited = store
        .save_diagnostic_at("scribe", at(0), b"capture 0")
        .unwrap()
        .path;
    plant(&edited, b"capture 0, annotated by hand");
    let mut cleanups = Vec::new();
    for offset in 1..=DIAGNOSTIC_RETENTION {
        cleanups.extend(
            store
                .save_diagnostic_at("scribe", at(offset), b"capture")
                .unwrap()
                .cleanup,
        );
    }
    assert_eq!(
        std::fs::read(&edited).unwrap(),
        b"capture 0, annotated by hand"
    );
    assert!(
        cleanups
            .iter()
            .any(|line| line.contains("changed since canon saved it")),
        "{cleanups:?}"
    );

    // After a clock rollback the fresh save sorts first; it is never the
    // file pruned, and the newest 20 recorded saves remain.
    let temp = private_tempdir();
    let store = Store::open(temp.path().join("data"));
    for offset in 10..10 + DIAGNOSTIC_RETENTION {
        store
            .save_diagnostic_at("scribe", at(offset), b"capture")
            .unwrap();
    }
    let rolled_back = store
        .save_diagnostic_at("scribe", at(0), b"rolled back")
        .unwrap();
    assert!(rolled_back.path.exists());
    assert_eq!(rolled_back.cleanup, Vec::<String>::new());
    assert_eq!(logs(&store).len(), DIAGNOSTIC_RETENTION);

    // A recorded file that cannot be verified is kept and the failure is
    // reported beside the saved path; the save itself stands.
    let temp = private_tempdir();
    let store = Store::open(temp.path().join("data"));
    let stuck = store
        .save_diagnostic_at("scribe", at(0), b"capture 0")
        .unwrap()
        .path;
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut cleanups = Vec::new();
    for offset in 1..=DIAGNOSTIC_RETENTION {
        let saved = store
            .save_diagnostic_at("scribe", at(offset), b"capture")
            .unwrap();
        assert!(saved.path.exists());
        cleanups.extend(saved.cleanup);
    }
    assert!(stuck.exists());
    assert!(
        cleanups
            .iter()
            .any(|line| line.contains("could not verify")),
        "{cleanups:?}"
    );

    // A record that cannot be trusted proves no ownership: nothing is pruned
    // and the problem is reported.
    let temp = private_tempdir();
    let root = temp.path().join("data");
    let store = Store::open(&root);
    for offset in 0..DIAGNOSTIC_RETENTION {
        store
            .save_diagnostic_at("scribe", at(offset), b"capture")
            .unwrap();
    }
    plant(&root.join(".diagnostics.manifest"), b"not a record\n");
    let saved = store
        .save_diagnostic_at("scribe", at(99), b"capture")
        .unwrap();
    assert!(saved.path.exists());
    assert!(
        saved.cleanup.iter().any(|line| line.contains("malformed")),
        "{:?}",
        saved.cleanup
    );
    assert_eq!(logs(&store).len(), DIAGNOSTIC_RETENTION + 1);
}

#[cfg(unix)]
#[test]
fn retention_preserves_a_capture_changed_while_it_is_being_pruned() {
    use std::io::Write as _;

    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    let at = |offset: usize| base + time::Duration::seconds(i64::try_from(offset).unwrap());
    let cases = [
        (Step::Checked, Meddling::Edit),
        (Step::Checked, Meddling::Replace),
        (Step::Moved, Meddling::HeldWrite),
        (Step::Moved, Meddling::HeldWriteAndNewFile),
        (Step::Verified, Meddling::HeldWrite),
        (Step::Verified, Meddling::HeldWriteAndNewFile),
    ];
    for (case, (when, meddling)) in cases.into_iter().enumerate() {
        let temp = private_tempdir();
        let store = Store::open(temp.path().join("data"));
        let oldest = store
            .save_diagnostic_at("scribe", at(0), b"capture 0")
            .unwrap()
            .path;
        for offset in 1..DIAGNOSTIC_RETENTION {
            store
                .save_diagnostic_at("scribe", at(offset), b"capture")
                .unwrap();
        }
        let new_file = matches!(meddling, Meddling::HeldWriteAndNewFile);
        let mut held = std::fs::OpenOptions::new()
            .append(true)
            .open(&oldest)
            .unwrap();
        let target = oldest.clone();
        let spare = temp.path().join("spare");
        install_probe(Some(Box::new(move |step, _| {
            if step != when {
                return;
            }
            match meddling {
                Meddling::Edit => plant(&target, b"capture 0, by hand"),
                Meddling::Replace => {
                    plant(&spare, b"capture 0, by hand");
                    std::fs::rename(&spare, &target).unwrap();
                }
                Meddling::HeldWrite => held.write_all(b", by hand").unwrap(),
                Meddling::HeldWriteAndNewFile => {
                    held.write_all(b", by hand").unwrap();
                    plant(&target, b"a new note");
                }
            }
        })));
        let saved = store
            .save_diagnostic_at("scribe", at(DIAGNOSTIC_RETENTION), b"fresh")
            .unwrap();
        install_probe(None);

        let aside = oldest.with_extension("log.pruning");
        let edited = if new_file { &aside } else { &oldest };
        assert_eq!(
            std::fs::read(edited).unwrap(),
            b"capture 0, by hand",
            "case {case}"
        );
        if new_file {
            assert_eq!(std::fs::read(&oldest).unwrap(), b"a new note");
        } else {
            assert!(!aside.exists(), "case {case} leaves no second name");
        }
        assert!(
            !oldest.with_extension("log.pruning.d").exists(),
            "case {case} leaves no private directory"
        );
        assert_eq!(std::fs::read(&saved.path).unwrap(), b"fresh");
        let reason = saved
            .cleanup
            .iter()
            .find(|line| line.contains("changed since canon saved it; kept"))
            .unwrap_or_else(|| panic!("case {case}: {:?}", saved.cleanup));
        assert_eq!(
            reason.contains(aside.to_str().unwrap()),
            new_file,
            "case {case}: {reason}"
        );
    }
}

/// The path below `dir` and contents of every file that is not an ordinary
/// `capture`, sorted.
fn contents_below(dir: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let bytes = std::fs::read_to_string(&path).unwrap();
            if bytes != "capture" {
                let name = path.strip_prefix(dir).unwrap().to_str().unwrap();
                found.push((name.to_owned(), bytes));
            }
        }
    }
    found.sort();
    found
}

/// A store whose next save prunes `capture 0`, and that capture's path.
fn store_at_retention(root: &Path, base: OffsetDateTime) -> (Store, std::path::PathBuf) {
    let store = Store::open(root);
    let oldest = store
        .save_diagnostic_at("scribe", base, b"capture 0")
        .unwrap()
        .path;
    for offset in 1..DIAGNOSTIC_RETENTION {
        let when = base + time::Duration::seconds(i64::try_from(offset).unwrap());
        store
            .save_diagnostic_at("scribe", when, b"capture")
            .unwrap();
    }
    (store, oldest)
}

#[cfg(unix)]
#[test]
fn retention_preserves_another_file_that_takes_a_private_name() {
    /// The acts, the suffix each surviving file is found under with its
    /// contents, and the report.
    type Case = (
        &'static [(Step, Act)],
        &'static [(&'static str, &'static str)],
        &'static str,
    );
    /// What is done at a step: `Aside` and `Own` create a file at the
    /// `.pruning` and the original name, `Private` puts one over the name
    /// canon acts on next, and `Edit` edits the file there.
    #[derive(Clone, Copy)]
    enum Act {
        Aside,
        Own,
        Private,
        Edit,
    }
    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    let last = base + time::Duration::days(1);
    let cases: [Case; 7] = [
        (
            &[(Step::Checked, Act::Aside)],
            &[(".pruning", "aside note")],
            "did not record",
        ),
        (
            &[(Step::Claimed, Act::Aside)],
            &[(".pruning", "aside note")],
            "did not record",
        ),
        (
            &[(Step::Claimed, Act::Private)],
            &[("", "capture 0"), (".pruning.d/", "private note")],
            "both kept",
        ),
        (
            &[(Step::Moved, Act::Private)],
            &[("", "private note")],
            "changed since canon saved it; kept",
        ),
        (
            &[(Step::Verified, Act::Private)],
            &[("", "private note")],
            "changed since canon saved it; kept",
        ),
        (
            &[(Step::Verified, Act::Own), (Step::Verified, Act::Private)],
            &[("", "own note"), (".pruning", "private note")],
            "changed since canon saved it; kept as",
        ),
        (
            &[(Step::Moved, Act::Edit), (Step::PutBack, Act::Private)],
            &[("", "edited"), (".pruning.d/", "private note")],
            "changed since canon saved it; kept",
        ),
    ];
    for (case, (acts, survivors, report)) in cases.into_iter().enumerate() {
        let temp = private_tempdir();
        let (store, oldest) = store_at_retention(&temp.path().join("data"), base);
        let name = oldest.file_name().unwrap().to_str().unwrap().to_owned();
        let spare = temp.path().join("spare");
        install_probe(Some(Box::new(move |step, at| {
            // A capture that is kept makes the next oldest one a candidate.
            if !at.to_str().unwrap().starts_with(oldest.to_str().unwrap()) {
                return;
            }
            for (_, act) in acts.iter().filter(|(when, _)| *when == step) {
                match act {
                    Act::Aside => plant(&oldest.with_extension("log.pruning"), b"aside note"),
                    Act::Own => plant(&oldest, b"own note"),
                    Act::Private => {
                        plant(&spare, b"private note");
                        std::fs::rename(&spare, at).unwrap();
                    }
                    Act::Edit => plant(at, b"edited"),
                }
            }
        })));
        let saved = store
            .save_diagnostic_at("scribe", last, b"capture")
            .unwrap();
        install_probe(None);

        let expected: Vec<(String, String)> = survivors
            .iter()
            .map(|(suffix, bytes)| {
                let inner = if suffix.ends_with('/') { &name } else { "" };
                (format!("{name}{suffix}{inner}"), (*bytes).to_owned())
            })
            .collect();
        assert_eq!(
            contents_below(store.diagnostics_dir().as_ref()),
            expected,
            "case {case}"
        );
        assert!(
            saved.cleanup.iter().any(|line| line.contains(report)),
            "case {case}: {:?}",
            saved.cleanup
        );

        // Nothing a later save does loses a file that survived this one.
        let later = store
            .save_diagnostic_at("scribe", last + time::Duration::DAY, b"capture")
            .unwrap();
        let kept: Vec<String> = contents_below(store.diagnostics_dir().as_ref())
            .into_iter()
            .map(|(_, bytes)| bytes)
            .collect();
        for (_, bytes) in expected {
            assert!(kept.contains(&bytes), "case {case}: {bytes} in {kept:?}");
        }
        assert!(!later.cleanup.is_empty(), "case {case} is still reported");
    }
}

#[cfg(unix)]
#[test]
fn retention_finishes_a_prune_that_was_interrupted() {
    use std::os::unix::fs::DirBuilderExt as _;

    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    // Where the interrupted prune left the capture: at the name earlier
    // versions used, inside the private directory, or not yet moved there.
    for left in ["aside", "moved", "claimed"] {
        for edited in [false, true] {
            let temp = private_tempdir();
            let (store, oldest) = store_at_retention(&temp.path().join("data"), base);
            let aside = oldest.with_extension("log.pruning");
            let claim = oldest.with_extension("log.pruning.d");
            let capture = match left {
                "aside" => aside.clone(),
                "moved" => claim.join(oldest.file_name().unwrap()),
                _ => oldest.clone(),
            };
            if left != "aside" {
                std::fs::DirBuilder::new()
                    .mode(0o700)
                    .create(&claim)
                    .unwrap();
            }
            std::fs::rename(&oldest, &capture).unwrap();
            if edited {
                plant(&capture, b"by hand");
            }
            let saved = store
                .save_diagnostic_at("scribe", base + time::Duration::DAY, b"fresh")
                .unwrap();
            assert!(!aside.exists(), "{left}");
            assert!(!claim.exists(), "{left}");
            assert_eq!(oldest.exists(), edited, "{left}");
            assert_eq!(saved.cleanup.is_empty(), !edited, "{:?}", saved.cleanup);
            if edited {
                assert_eq!(std::fs::read(&oldest).unwrap(), b"by hand", "{left}");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn save_diagnostic_refuses_unsafe_destinations_and_invalid_sources() {
    let temp = private_tempdir();
    let root = temp.path().join("data");
    let store = Store::open(&root);

    for bad_source in ["", "../escape", "inbox/backend", "UPPER", "-lead", "trail-"] {
        let err = store.save_diagnostic(bad_source, b"stderr").unwrap_err();
        assert_eq!(err.code(), "io_error", "bad source {bad_source:?}: {err}");
    }

    // Symlink at diagnostics directory must be refused without writing through it.
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let outside = temp.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&outside, store.diagnostics_dir()).unwrap();
    let err = store
        .save_diagnostic("inbox-backend", b"secret")
        .unwrap_err();
    assert_eq!(err.code(), "store_symlink", "{err}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    std::fs::remove_file(store.diagnostics_dir()).unwrap();

    // Group/world-open diagnostics directory must be refused.
    std::fs::create_dir(store.diagnostics_dir()).unwrap();
    std::fs::set_permissions(
        store.diagnostics_dir(),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let err = store
        .save_diagnostic("inbox-backend", b"secret")
        .unwrap_err();
    assert_eq!(err.code(), "store_permissions", "{err}");
    assert_eq!(
        std::fs::read_dir(store.diagnostics_dir()).unwrap().count(),
        0
    );
    std::fs::remove_dir(store.diagnostics_dir()).unwrap();

    // Regular file occupying the diagnostics directory path must be refused.
    std::fs::write(store.diagnostics_dir(), b"not a dir").unwrap();
    std::fs::set_permissions(
        store.diagnostics_dir(),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let err = store
        .save_diagnostic("inbox-backend", b"secret")
        .unwrap_err();
    assert_eq!(err.code(), "io_error", "{err}");

    // Symlinked data root itself must be refused without writing through it.
    let link_root = temp.path().join("linked-root");
    std::os::unix::fs::symlink(&outside, &link_root).unwrap();
    let err = Store::open(&link_root)
        .save_diagnostic("inbox-backend", b"secret")
        .unwrap_err();
    assert_eq!(err.code(), "store_symlink", "{err}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}
