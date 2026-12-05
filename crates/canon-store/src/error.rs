//! Defines store errors; imports no sibling modules.
//!
//! The store's one error type.
//!
//! Callers branch on the variant (or on [`Error::code`]), never on the message
//! (STD-02 R10). `Display` carries only this layer's sentence; the underlying
//! cause stays on [`std::error::Error::source`], so a surface can print the
//! whole chain once without repeating it. The one translator into the
//! workspace's error type is the `From` impl at the end of this file
//! (STD-02 R12).

use cw_base::Kind;

/// Everything a [`crate::Store`] operation can fail with. Failures of an
/// app's own rules (an unknown id, an exhausted id space) are the app's
/// errors in `canon-core`, not variants here.
///
/// It never leaves the crate as itself: every public operation returns
/// `cw_base::Error`, translated by the `From` impl below, and a caller that
/// needs a variant gets it back with `downcast_ref::<Error>()`.
/// `#[non_exhaustive]`, so adding a variant is not a breaking change.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A file operation on the data directory or the database's own files
    /// failed or was refused. The kit's error carries a
    /// kind and no code: the store names the code ([`Error::code`]).
    #[error(transparent)]
    Fs(#[from] cw_fs::Error),
    /// Opening, migrating, reading or writing the database failed or
    /// was refused. The kit's error carries a kind and no code: the store
    /// names the code ([`Error::code`]).
    #[error(transparent)]
    Sqlite(#[from] cw_sqlite::Error),
    /// Serializing a record's field failed before anything was written.
    #[error("cannot encode {what}")]
    Encode {
        /// What was being serialized.
        what: &'static str,
        /// What the serializer rejected.
        #[source]
        source: serde_json::Error,
    },
    /// A record's timestamp could not be formatted as RFC 3339 before
    /// anything was written.
    #[error("cannot format a record's timestamp as RFC 3339")]
    Timestamp {
        /// What the formatter rejected.
        #[source]
        source: time::error::Format,
    },
}

impl Error {
    /// A stable `snake_case` code for this failure, for machine output
    /// (STD-01 R19). Adding a code is fine; changing one is a breaking change.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            // The kit's file failures get the store's codes here.
            Self::Fs(source) | Self::Sqlite(cw_sqlite::Error::File(source)) => fs_code(source),
            // The kit's database failures get the store's codes here.
            Self::Sqlite(cw_sqlite::Error::Missing { .. }) => "store_missing",
            Self::Sqlite(cw_sqlite::Error::WalUnavailable { .. }) => "store_wal_unavailable",
            Self::Sqlite(cw_sqlite::Error::Locked { .. }) => "store_locked",
            Self::Sqlite(cw_sqlite::Error::Corrupt { .. }) => "store_corrupt",
            Self::Sqlite(cw_sqlite::Error::CheckFailed { .. }) => "store_check_failed",
            // A newer version only in the log shares `Incompatible`'s code
            // and kind; only the kit's preflight, which the store does not
            // call, reports it.
            Self::Sqlite(
                cw_sqlite::Error::Incompatible { .. } | cw_sqlite::Error::Unsettled { .. },
            ) => "store_too_new",
            Self::Sqlite(cw_sqlite::Error::NotWal { .. }) => "store_not_wal",
            Self::Sqlite(cw_sqlite::Error::Migration { .. }) => "store_migration_failed",
            Self::Sqlite(cw_sqlite::Error::Sqlite { .. }) => "store_sqlite_error",
            Self::Encode { .. } | Self::Timestamp { .. } => "encode_error",
        }
    }

    /// How this failure is classified, for the workspace's error type.
    /// Exhaustive, so a new variant decides (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Fs(source) => source.kind(),
            Self::Sqlite(source) => source.kind(),
            Self::Encode { .. } | Self::Timestamp { .. } => Kind::Internal,
        }
    }
}

/// The store's one translator into the workspace's error type, the kit's
/// `cw_base::Error` (STD-02 R12).
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        Self::new(err.kind(), err.code(), err)
    }
}

/// `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The store's code for each of the kit's file errors, met on the data
/// directory or the database's own files.
fn fs_code(source: &cw_fs::Error) -> &'static str {
    match source {
        cw_fs::Error::Io { .. } => "io_error",
        cw_fs::Error::Locked { .. } => "store_locked",
        cw_fs::Error::Symlink { .. } => "store_symlink",
        cw_fs::Error::ForeignOwner { .. } => "store_foreign_owner",
        cw_fs::Error::Permissions { .. } => "store_permissions",
        cw_fs::Error::NotRegular { .. } => "store_not_regular",
        cw_fs::Error::TooLarge { .. } => "store_too_large",
        cw_fs::Error::Reentrant { .. } => "store_lock_reentrant",
    }
}
