//! Store concurrency and private diagnostic storage invariants.
//! STD-04 R23: tests internal lock waits, fixed timestamps and diagnostic retention directly.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "unit tests inspect modes, create symlinks and verify saved diagnostic files"
)]

use crate::error::Error;
use crate::{DIAGNOSTIC_RETENTION, Store};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;
use time::OffsetDateTime;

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
        .unwrap();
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
        paths.push(saved);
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
