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
use crate::prune::{READ_CAP, Step, fail_next_read, install_probe};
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
    /// Grows the file past the read cap through a held descriptor.
    Grow,
    /// Grows it so, and saves a new file under the name.
    GrowAndNewFile,
    /// Edits through a held descriptor, and the next read of the file fails.
    HeldWriteAndFailedRead,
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
    // reported beside the saved path; the save itself stands. It holds no
    // place in the count, so retention moves on to the next-oldest save,
    // at(1), which is the 20th newest, and removes it. The inbox reference
    // documents this order of removal.
    let temp = private_tempdir();
    let store = Store::open(temp.path().join("data"));
    let stuck = store
        .save_diagnostic_at("scribe", at(0), b"capture 0")
        .unwrap()
        .path;
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut cleanups = Vec::new();
    let mut saves = Vec::new();
    for offset in 1..=DIAGNOSTIC_RETENTION {
        let saved = store
            .save_diagnostic_at("scribe", at(offset), b"capture")
            .unwrap();
        assert!(saved.path.exists());
        saves.push(saved.path.clone());
        cleanups.extend(saved.cleanup);
    }
    assert!(stuck.exists());
    assert!(
        cleanups
            .iter()
            .any(|line| line.contains("could not verify")),
        "{cleanups:?}"
    );
    assert!(
        !saves[0].exists(),
        "the 20th newest save is removed in place of the kept file: {:?}",
        saves[0]
    );
    assert!(
        saves[1..].iter().all(|path| path.exists()),
        "every later save remains: {saves:?}"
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
fn retention_keeps_a_recorded_capture_grown_past_the_read_cap_as_changed() {
    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    let at = |offset: usize| base + time::Duration::seconds(i64::try_from(offset).unwrap());
    let temp = private_tempdir();
    let root = temp.path().join("data");
    let store = Store::open(&root);
    let oldest = store
        .save_diagnostic_at("scribe", at(0), b"capture 0")
        .unwrap()
        .path;
    for offset in 1..DIAGNOSTIC_RETENTION {
        store
            .save_diagnostic_at("scribe", at(offset), b"capture")
            .unwrap();
    }
    // Grown past the read cap by another program before retention reaches it,
    // so the read that verifies it returns too large rather than unequal.
    let grown = vec![b'+'; usize::try_from(READ_CAP + 1).unwrap()];
    plant(&oldest, &grown);
    let name = oldest.file_name().unwrap().to_str().unwrap().to_owned();
    let changed = format!("{name} changed since canon saved it; kept");

    let first = store
        .save_diagnostic_at("scribe", at(DIAGNOSTIC_RETENTION), b"fresh")
        .unwrap();
    let second = store
        .save_diagnostic_at("scribe", at(DIAGNOSTIC_RETENTION + 1), b"fresh again")
        .unwrap();

    // Not `assert!` on the bytes themselves, which would print megabytes.
    assert!(
        std::fs::read(&oldest).unwrap() == grown,
        "the grown file is preserved"
    );
    let reported: Vec<&String> = first
        .cleanup
        .iter()
        .filter(|line| line.contains("changed since canon saved it"))
        .collect();
    assert_eq!(reported, [&changed], "{:?}", first.cleanup);
    assert!(
        !first
            .cleanup
            .iter()
            .any(|line| line.contains("could not verify")),
        "{:?}",
        first.cleanup
    );
    let manifest = std::fs::read_to_string(root.join(".diagnostics.manifest")).unwrap();
    assert!(
        manifest
            .lines()
            .all(|line| line.split(' ').next() != Some(name.as_str())),
        "the grown file leaves the record:\n{manifest}"
    );
    // The second save neither re-checks nor names the file. The only line it
    // may carry is the aggregate count of kept files canon did not record.
    assert!(
        second
            .cleanup
            .iter()
            .all(|line| line.contains("did not record")),
        "{:?}",
        second.cleanup
    );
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
        (Step::Rechecked, Meddling::HeldWrite),
        (Step::Rechecked, Meddling::HeldWriteAndNewFile),
        (Step::Moved, Meddling::Grow),
        (Step::Verified, Meddling::Grow),
        (Step::Rechecked, Meddling::Grow),
        (Step::Rechecked, Meddling::GrowAndNewFile),
        (Step::Moved, Meddling::HeldWriteAndFailedRead),
        (Step::Verified, Meddling::HeldWriteAndFailedRead),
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
        let new_file = matches!(
            meddling,
            Meddling::HeldWriteAndNewFile | Meddling::GrowAndNewFile
        );
        let grown = vec![b'+'; usize::try_from(READ_CAP).unwrap()];
        let grows = matches!(meddling, Meddling::Grow | Meddling::GrowAndNewFile);
        let expected = if grows {
            [b"capture 0".as_slice(), &grown].concat()
        } else {
            b"capture 0, by hand".to_vec()
        };
        let report = if matches!(meddling, Meddling::HeldWriteAndFailedRead) {
            "could not verify: injected read failure; kept"
        } else {
            "changed since canon saved it; kept"
        };
        let mut held = std::fs::OpenOptions::new()
            .append(true)
            .open(&oldest)
            .unwrap();
        let target = oldest.clone();
        let spare = temp.path().join("spare");
        let mut meddled = false;
        install_probe(Some(Box::new(move |step, _| {
            // Once: a failed read sends retention on to the next capture.
            if step != when || std::mem::replace(&mut meddled, true) {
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
                Meddling::Grow => held.write_all(&grown).unwrap(),
                Meddling::GrowAndNewFile => {
                    held.write_all(&grown).unwrap();
                    plant(&target, b"a new note");
                }
                Meddling::HeldWriteAndFailedRead => {
                    held.write_all(b", by hand").unwrap();
                    fail_next_read();
                }
            }
        })));
        let saved = store
            .save_diagnostic_at("scribe", at(DIAGNOSTIC_RETENTION), b"fresh")
            .unwrap();
        install_probe(None);

        let aside = oldest.with_extension("log.pruning");
        let edited = if new_file { &aside } else { &oldest };
        // Not `assert_eq`, which would print megabytes.
        assert!(std::fs::read(edited).unwrap() == expected, "case {case}");
        if new_file {
            assert_eq!(std::fs::read(&oldest).unwrap(), b"a new note");
        } else {
            assert!(!aside.exists(), "case {case} leaves no second name");
        }
        assert_eq!(std::fs::read(&saved.path).unwrap(), b"fresh");
        let reason = saved
            .cleanup
            .iter()
            .find(|line| line.contains(report))
            .unwrap_or_else(|| panic!("case {case}: {:?}", saved.cleanup));
        assert_eq!(
            reason.contains(aside.to_str().unwrap()),
            new_file,
            "case {case}: {reason}"
        );
    }
}

#[cfg(unix)]
#[test]
fn retention_finishes_a_prune_that_was_interrupted_after_the_rename() {
    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    let at = |offset: usize| base + time::Duration::seconds(i64::try_from(offset).unwrap());
    for edited in [false, true] {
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
        let aside = oldest.with_extension("log.pruning");
        std::fs::rename(&oldest, &aside).unwrap();
        if edited {
            plant(&aside, b"by hand");
        }
        let saved = store
            .save_diagnostic_at("scribe", at(DIAGNOSTIC_RETENTION), b"fresh")
            .unwrap();
        assert!(!aside.exists());
        assert_eq!(oldest.exists(), edited);
        assert_eq!(saved.cleanup.is_empty(), !edited, "{:?}", saved.cleanup);
        if edited {
            assert_eq!(std::fs::read(&oldest).unwrap(), b"by hand");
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
