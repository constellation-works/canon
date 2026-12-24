//! Opens store and coordinates I/O; imports diagnostic, driver, error and repository.
//!
//! The [`Store`] facade: one data directory, read as a snapshot, written in
//! one transaction.
//!
//! The records live in one SQLite database, `<root>/store.db`, with its `-wal`
//! and `-shm` beside it, set up by the driver (`crate::driver::sqlite`) and
//! reached through the kit's `cw_sqlite`. An observation reads strictly
//! ([`Store::read`]): a read-only connection whose index is read-only too, so
//! it creates, rebuilds and changes no file (STD-01 R31) and sees one
//! committed version; a database whose `-wal` or `-shm` is missing is refused
//! (`store_wal_unavailable`) rather than read around, and the next write
//! creates them. A write runs in one `IMMEDIATE`
//! transaction, so two concurrent writers never lose each other's records
//! (STD-03 R5, R6); a writer waits for another up to the lock wait. The
//! audit log in the same directory is the kit's (`cw_app`), not the
//! store's. New directories are created `0700` and new files `0600`
//! (STD-05 R8), and every read and write refuses a data directory or file
//! that is a symbolic link, owned by another user, or open to any group or
//! other permission bit (STD-05 R9).
//!
//! The store decides nothing about a record: which id comes next, which
//! records a listing returns and when a command is refused are an app's rules.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::diagnostic::{self, SavedDiagnostic};
use crate::driver::sqlite::{self, STORE_FILE};
use crate::error::{Error, Result};
use crate::repository::{Snapshot, Tx};

/// How long a writer waits for another writer before refusing (STD-03 R7).
const DEFAULT_LOCK_WAIT: Duration = Duration::from_secs(10);

/// The deployment's own settings in the data directory: the operator's
/// file, which the store reads and never writes.
pub const HOST_CONFIG: &str = "config.toml";

/// The most bytes of [`HOST_CONFIG`] read.
const HOST_CONFIG_CAP: u64 = 64 << 10;

/// A store rooted at one data directory.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
    lock_wait: Duration,
}

impl Store {
    /// A store at `root`. Performs no I/O; the directory is created by the
    /// first write. The caller resolves `root` (STD-02 R3): this crate never
    /// reads the environment or the home directory.
    pub fn open(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            lock_wait: DEFAULT_LOCK_WAIT,
        }
    }

    /// Override how long a writer waits for another connection. Unit tests
    /// only: a production store waits [`DEFAULT_LOCK_WAIT`] (STD-03 R7).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_lock_wait(mut self, wait: Duration) -> Self {
        self.lock_wait = wait;
        self
    }

    /// The database, `<root>/store.db`. Public for the apps, which name it
    /// in an outcome and in their refusals.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.root.join(STORE_FILE)
    }

    /// The data directory. Public for the apps, which report it.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Everything the store holds, as one strict read-only connection sees
    /// it: for a command that observes and writes nothing (STD-01 R31). A
    /// missing data directory or database reads as an empty store. Takes no
    /// lock and creates, rebuilds or changes no file, not even a `-wal` or
    /// `-shm`.
    ///
    /// A database whose `-wal` or `-shm` is missing is refused with
    /// `store_wal_unavailable`: in a writable directory a writer may exist, so
    /// the main file alone is not trusted. The next write
    /// creates the files, after which this read works. The kit's writers keep
    /// both files after their last close, so a store this template wrote is
    /// readable until another tool removes them.
    ///
    /// Drop the snapshot before writing in the same process: SQLite maps the
    /// index once per process, so a write while a strict reader of the same
    /// database is open fails with `store_sqlite_error`.
    ///
    /// # Errors
    ///
    /// The store's typed [`Error`], translated into `cw_base::Error` here at
    /// the crate's boundary; `downcast_ref::<Error>()` gives it back.
    ///
    /// ```
    /// let temp = cw_testkit::TempRoot::new("CANON")?;
    /// let store = canon_store::Store::open(temp.path().join("data"));
    /// let snapshot = store.read()?;
    /// assert_eq!(snapshot.format(), None, "no database yet");
    /// assert!(!store.root().exists(), "a read creates nothing");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn read(&self) -> std::result::Result<Snapshot, cw_base::Error> {
        Ok(self.snapshot(Mode::Strict)?)
    }

    /// The same view as [`Store::read`], for the checks a write makes
    /// before it begins (STD-02 R34). It is an ordinary read: in a writable
    /// directory SQLite may create a missing `-wal` or `-shm` or rebuild the
    /// `-shm`, and it never refuses a database for lacking them, so a write
    /// can repair a store whose observation is refused. Only a command that
    /// writes may use it.
    ///
    /// # Errors
    ///
    /// As [`Store::read`], except `store_wal_unavailable`.
    pub fn read_before_write(&self) -> std::result::Result<Snapshot, cw_base::Error> {
        Ok(self.snapshot(Mode::Ordinary)?)
    }

    /// Change the store in one transaction: check the data directory and
    /// create it if needed, open the database (creating and migrating it
    /// when needed), begin an `IMMEDIATE` write transaction, run `apply`
    /// against it, and commit if `apply` succeeds. Nothing is written when
    /// `apply` fails: the transaction is rolled back.
    ///
    /// Checks a caller wants made before the directory or the database is
    /// created belong in its own read before this call (STD-02 R34).
    ///
    /// `apply` returns the workspace's error type too: a caller's own
    /// refusal inside the transaction crosses the store's boundary already
    /// translated, so nothing of another crate's typed error passes through
    /// the store.
    ///
    /// # Errors
    ///
    /// `apply`'s error as it returned it, or the store's typed [`Error`]
    /// translated into `cw_base::Error` here at the crate's boundary.
    pub fn write<T>(
        &self,
        apply: impl FnOnce(&mut Tx<'_>) -> std::result::Result<T, cw_base::Error>,
    ) -> std::result::Result<T, cw_base::Error> {
        self.prepare_root()?;
        let db = sqlite::open(&self.root, self.lock_wait);
        let path = db.path();
        db.write(|tx| apply(&mut Tx::new(tx, path)).map_err(Failed))
            .map_err(|Failed(err)| err)
    }

    /// Take the exclusive lock `name` in the data directory without
    /// waiting, creating the directory `0700` when absent: `None` while
    /// another process or thread holds it. The lock is the kit's advisory
    /// lock on `<root>/<name>.lock`, a file never deleted, so a holder that
    /// dies releases it (STD-03 R4). Released when the [`Hold`] drops.
    ///
    /// # Errors
    ///
    /// The store's typed [`Error`], translated: the data directory or the
    /// lock file is refused (a link, another user's, open to others), or
    /// cannot be created or locked.
    pub fn try_hold(&self, name: &str) -> std::result::Result<Option<Hold>, cw_base::Error> {
        self.prepare_root()?;
        let path = self.root.join(format!("{name}.lock"));
        match cw_fs::Lock::acquire(&path, name, Duration::ZERO) {
            Ok(lock) => Ok(Some(Hold { _lock: lock })),
            Err(cw_fs::Error::Locked { .. }) => Ok(None),
            Err(err) => Err(Error::Fs(err).into()),
        }
    }

    /// The deployment's settings, [`HOST_CONFIG`] in the data directory, as
    /// bytes: `None` when the directory or the file is absent. It names
    /// programs canon runs, so it is read only as the store reads its own
    /// files: a link, another user's file or one open to others is refused.
    /// Creates nothing.
    ///
    /// # Errors
    ///
    /// The store's typed [`Error`], translated: the directory or the file is
    /// refused, larger than 64 KiB, or cannot be read.
    pub fn host_config(&self) -> std::result::Result<Option<Vec<u8>>, cw_base::Error> {
        let path = self.host_config_path();
        if !cw_fs::inspect_dir(&self.root).map_err(Error::Fs)?
            || !cw_fs::inspect_file(&path).map_err(Error::Fs)?
        {
            return Ok(None);
        }
        let bytes = cw_fs::read(&path, cw_fs::Cap::bytes(HOST_CONFIG_CAP)).map_err(Error::Fs)?;
        Ok(Some(bytes))
    }

    /// Where [`HOST_CONFIG`] is: `<root>/config.toml`.
    #[must_use]
    pub fn host_config_path(&self) -> PathBuf {
        self.root.join(HOST_CONFIG)
    }

    /// Where truncated subprocess diagnostics are stored: `<root>/diagnostics`.
    /// Unit tests only.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn diagnostics_dir(&self) -> PathBuf {
        self.root.join(diagnostic::DIAGNOSTICS_DIR)
    }

    /// Persist a redacted diagnostic capture as an owner-only (`0600`) file
    /// inside `<root>/diagnostics` (`0700`), refusing symlinks, foreign owners,
    /// unsafe ancestry, or open modes, then prune the oldest files canon
    /// recorded past [`crate::DIAGNOSTIC_RETENTION`] whose contents still match.
    /// Retention problems come back in [`SavedDiagnostic::cleanup`], beside
    /// the saved path.
    ///
    /// # Errors
    ///
    /// The store's typed [`Error`], translated into `cw_base::Error` here at
    /// the crate's boundary, when the source tag is invalid, the destination is
    /// refused, the lock cannot be taken, or the file cannot be written.
    pub fn save_diagnostic(
        &self,
        source: &str,
        bytes: &[u8],
    ) -> std::result::Result<SavedDiagnostic, cw_base::Error> {
        Ok(diagnostic::save(
            &self.root,
            self.lock_wait,
            source,
            time::OffsetDateTime::now_utc(),
            bytes,
        )?)
    }

    /// Persist a diagnostic capture at an explicit timestamp, for deterministic
    /// unit tests of retention ordering.
    #[cfg(test)]
    pub(crate) fn save_diagnostic_at(
        &self,
        source: &str,
        now: time::OffsetDateTime,
        bytes: &[u8],
    ) -> std::result::Result<SavedDiagnostic, cw_base::Error> {
        Ok(diagnostic::save(
            &self.root,
            self.lock_wait,
            source,
            now,
            bytes,
        )?)
    }

    /// Check the data directory (a link, another user's, open to others)
    /// before anything is created in it, so a refused root gains nothing
    /// (STD-02 R34), and create it `0700` when absent.
    pub(crate) fn prepare_root(&self) -> Result<()> {
        if !cw_fs::inspect_dir(&self.root)? {
            cw_fs::create_private_dir(&self.root)?;
        }
        Ok(())
    }

    fn snapshot(&self, mode: Mode) -> Result<Snapshot> {
        let db = sqlite::open(&self.root, self.lock_wait);
        let path = db.path().to_path_buf();

        if !cw_fs::inspect_dir(&self.root)? {
            return Ok(Snapshot::new(None, path));
        }

        let reader = match mode {
            Mode::Strict => db.read_strict(),
            Mode::Ordinary => db.read(),
        };

        match reader {
            Ok(reader) => Ok(Snapshot::new(Some(reader), path)),
            Err(cw_sqlite::Error::Missing { .. }) => Ok(Snapshot::new(None, path)),
            // The kit asks for the log files before it reads a page, so a file
            // that is not a database is reported as lacking them: say which.
            Err(err @ cw_sqlite::Error::WalUnavailable { .. }) => {
                Err(sqlite::find_damage(&path).unwrap_or(err).into())
            }
            Err(err) => Err(err.into()),
        }
    }
}

/// An exclusive lock [`Store::try_hold`] took; released when dropped.
#[must_use = "the lock is released as soon as it is dropped"]
#[derive(Debug)]
pub struct Hold {
    _lock: cw_fs::Lock,
}

/// How a snapshot is opened.
#[derive(Clone, Copy)]
enum Mode {
    /// Creates and changes no file; refuses a database lacking its `-wal` or
    /// `-shm`.
    Strict,
    /// May create or rebuild the `-wal` and `-shm`; for a write's own checks.
    Ordinary,
}

/// A write's failure, whichever side it came from: the kit's database
/// error (converted by `cw_sqlite::Db::write`) or the workspace's error that
/// `apply` or the store's own refusal returned.
struct Failed(cw_base::Error);

impl From<Error> for Failed {
    fn from(err: Error) -> Self {
        Self(err.into())
    }
}

impl From<cw_sqlite::Error> for Failed {
    fn from(err: cw_sqlite::Error) -> Self {
        Self::from(Error::Sqlite(err))
    }
}
