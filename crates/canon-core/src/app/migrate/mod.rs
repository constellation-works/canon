//! The `migrate` app: give a canon in the layout that predates format 1 its
//! `canon.toml` and each standard its `rules.toml`, once. Audited, since it
//! writes.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The flow is `convert.rs`; what each `rules.toml` says is the pure
//! `rule.rs`, read from the standards' prose.

mod convert;

mod rule;

use crate::composition::{Ctx, Runtime, State};
use crate::format::lint::Report;
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

/// What the `migrate` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Write `canon.toml` with `[canon]` in `root`, and `rules.toml` in each
    /// standard under the standards directory.
    Convert {
        /// The repository's root, where `canon.toml` goes.
        root: PathBuf,
        /// The canon's name.
        name: String,
        /// The standards directory, beneath `root`; `None` for the format's
        /// default.
        path: Option<String>,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Convert { .. } => Some(AuditMeta::new("migrate")),
        }
    }
}

/// What a `migrate` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The canon was migrated: every file below was written.
    Migrated {
        /// The root, as given.
        root: PathBuf,
        /// The standards directory, beneath the root.
        path: String,
        /// Each standard and what its index records, in directory order.
        standards: Vec<Standard>,
        /// Every file written, relative to the root, in the order written.
        files: Vec<String>,
    },
}

/// One migrated standard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// Its directory, `STD-nn-<slug>`.
    pub directory: String,
    /// What its `rules.toml` records.
    pub counts: Counts,
}

/// How a standard's rules migrated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Every rule, live or retired.
    pub rules: usize,
    /// Retired rules.
    pub retired: usize,
    /// Rules whose check is `review`.
    pub review: usize,
    /// Rules whose check is `local`, partial ones included.
    pub local: usize,
    /// `local` rules whose gate covers part of the rule.
    pub partial: usize,
    /// Rules whose origin is `incident`.
    pub incident: usize,
    /// Rules whose origin is `direction`.
    pub direction: usize,
    /// Rules whose origin is `unrecorded`.
    pub unrecorded: usize,
    /// Rules whose `added` is `"unknown"`.
    pub undated: usize,
}

/// Why a `migrate` command wrote nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// `canon.toml` or a `rules.toml` is already there: the canon is
    /// already migrated, in whole or in part.
    #[error("{root}: {path} already exists; migrate writes nothing over it", root = root.display())]
    Exists {
        /// The root as given.
        root: PathBuf,
        /// The entry that is there, relative to the root.
        path: String,
    },
    /// The standards directory holds no standard.
    #[error("{root}: {path} holds no standard to migrate", root = root.display())]
    NoStandards {
        /// The root as given.
        root: PathBuf,
        /// The standards directory, beneath the root.
        path: String,
    },
    /// The migrated canon would not pass `lint`, so nothing was written.
    /// A surface reads the report back from the error to show the lint's
    /// rows.
    #[error(
        "{root}: after migration the canon would have {errors} lint error(s); nothing was written",
        root = root.display()
    )]
    Unclean {
        /// The root, as given.
        root: PathBuf,
        /// How many of the report's problems are errors.
        errors: usize,
        /// The lint of the canon as migrated.
        report: Report,
    },
    /// The name or the standards directory is not one the format accepts.
    #[error("{0}")]
    Invalid(String),
    /// The working tree could not be read or written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// A write failed and removing what this run left also failed, including
    /// a file just linked whose removal failed before it was recorded.
    #[error(
        "migration failed while writing ({write}); rollback failed: {cleanup:?}; may remain: {remaining:?}"
    )]
    Rollback {
        /// The write failure that started rollback. A failed create-undo
        /// contributes its post-link failure, not a cleanup failure.
        write: crate::worktree::Error,
        /// Every failure while removing files this run left behind.
        cleanup: Vec<crate::worktree::Error>,
        /// Paths that may still be present, relative to the root.
        remaining: Vec<String>,
    },
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Exists { .. } => "canon_exists",
            Self::NoStandards { .. } => "standards_missing",
            Self::Unclean { .. } => "migrate_unclean",
            Self::Invalid(_) => "config_invalid",
            Self::Worktree(err) => err.code(),
            Self::Rollback { cleanup, .. } => {
                cleanup.first().map_or("io_failed", |error| error.code())
            }
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Exists { .. } | Self::Unclean { .. } | Self::Invalid(_) => Kind::Refused,
            Self::NoStandards { .. } => Kind::NotFound,
            Self::Worktree(err) => err.kind(),
            Self::Rollback { cleanup, .. } => {
                cleanup.first().map_or(Kind::Io, |error| error.kind())
            }
        }
    }
}

/// The `migrate` app's one translator into the workspace's error type
/// (STD-02 R12): a working-tree failure crosses as its own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Worktree(write) => write.into(),
            err @ (Error::Exists { .. }
            | Error::NoStandards { .. }
            | Error::Unclean { .. }
            | Error::Invalid(_)
            | Error::Rollback { .. }) => {
                let kind = err.kind();
                let code = err.code();
                Self::new(kind, code, err)
            }
        }
    }
}

/// The `migrate` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct MigrateApp;

impl App for MigrateApp {
    type State = State;
    type Command = Command;
    type Outcome = Outcome;
    type Error = Error;

    fn audit(command: &Command) -> Option<AuditMeta> {
        command.audit()
    }

    /// Dispatch only: the audit record and the error translation are the
    /// chokepoint's.
    fn run(ctx: &Ctx<'_>, command: Command) -> Result<Outcome, Error> {
        match command {
            Command::Convert { root, name, path } => convert::convert(ctx, root, &name, path),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `migrate` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<MigrateApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
