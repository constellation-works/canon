//! The `init` app: start a canon in a repository, with its `canon.toml` and
//! the `_template/` a new standard starts from. Audited, since it writes.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `create.rs`; the template it writes ships in
//! `template/`.

mod create;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::composition::{Ctx, Runtime, State};

/// What the `init` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Write `canon.toml` with `[canon]` in `root`, and the template under
    /// the standards directory.
    Create {
        /// The repository's root, where `canon.toml` goes; created when
        /// missing.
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
            Self::Create { .. } => Some(AuditMeta::new("init")),
        }
    }
}

/// What an `init` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The canon was started.
    Created {
        /// The root it was written in, as given.
        root: PathBuf,
        /// The standards directory, beneath the root.
        path: String,
        /// Every file written, relative to the root, in the order written.
        files: Vec<String>,
    },
}

/// Why an `init` command could not finish.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A target was already present at precheck or claimed during publication.
    #[error("{root}: {path} already exists; init kept the existing entry", root = root.display())]
    Exists {
        /// The root as given.
        root: PathBuf,
        /// The entry that is there, relative to the root.
        path: String,
    },
    /// The name or the standards directory is not one the format accepts.
    #[error("{0}")]
    Invalid(String),
    /// The working tree could not be read or written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// The write failed, and undoing it failed (a check, removal or sync) or
    /// left something at a path a retry needs (such as an entry another writer
    /// changed, which it keeps).
    #[error("{write}{}", left(cleanup, remaining))]
    Rollback {
        /// The failure that started the rollback.
        write: Box<Error>,
        /// Each failure while undoing, in the order met; empty when only
        /// another writer's entries were kept.
        cleanup: Vec<crate::worktree::Error>,
        /// The entries to review before a retry, relative to the root.
        remaining: Vec<String>,
    },
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Exists { .. } => "canon_exists",
            Self::Invalid(_) => "config_invalid",
            Self::Worktree(err) => err.code(),
            Self::Rollback { write, cleanup, .. } if cleanup.is_empty() => write.code(),
            Self::Rollback { .. } => "rollback_failed",
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Exists { .. } | Self::Invalid(_) => Kind::Refused,
            Self::Worktree(err) => err.kind(),
            Self::Rollback { write, cleanup, .. } if cleanup.is_empty() => write.kind(),
            Self::Rollback { .. } => Kind::Io,
        }
    }
}

/// The `init` app's one translator into the workspace's error type
/// (STD-02 R12): a working-tree failure crosses as its own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Worktree(write) => write.into(),
            Error::Exists { .. } | Error::Invalid(_) | Error::Rollback { .. } => {
                Self::new(err.kind(), err.code(), err)
            }
        }
    }
}

/// The `init` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct InitApp;

impl App for InitApp {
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
            Command::Create { root, name, path } => create::create(ctx, root, &name, path),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// The end of [`Error::Rollback`]'s message: each rollback failure, then the
/// entries to review.
fn left(cleanup: &[crate::worktree::Error], remaining: &[String]) -> String {
    let mut text = String::new();
    if !cleanup.is_empty() {
        let failures: Vec<String> = cleanup.iter().map(ToString::to_string).collect();
        text = format!("; the rollback failed too: {}", failures.join("; "));
    }
    if !remaining.is_empty() {
        text.push_str("; review before retrying: ");
        text.push_str(&remaining.join(", "));
    }
    text
}

/// Run one `init` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as `unknown`, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<InitApp>(runtime, origin, command)
}
