//! The `lint` app: whether a canon follows the format, from its working tree
//! or from one commit. Read-only, so never audited (STD-01 R31).
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `canon.rs`; the lint itself is `format::lint`, a
//! pure function over the files this app reads.

mod canon;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::composition::{Ctx, Runtime, State};
use crate::format::lint::Report;

pub(crate) use canon::{adopter_problems, answers, missing};

/// What the `lint` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Lint the canon whose `canon.toml` is in `dir`: its working tree, or
    /// the commit `rev` names when one is given.
    Canon {
        /// The directory holding `canon.toml`; with `rev`, a repository's
        /// root.
        dir: PathBuf,
        /// The revision to read the canon at, instead of the working tree.
        rev: Option<String>,
    },
}

impl Command {
    /// What the audit log records: nothing, since a lint changes no durable
    /// state (STD-01 R31). Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Canon { .. } => None,
        }
    }
}

/// What an adopter-only `canon.toml` declared, when there is no `[canon]`
/// table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adopted {
    /// How many standards `[adopt] standards` lists.
    pub standards: usize,
    /// The `[adopt]` format version (1 when omitted).
    pub format: u32,
}

/// What a `lint` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The canon was read and linted.
    Linted {
        /// The directory the canon was read from.
        dir: PathBuf,
        /// The full commit id it was read at; `None` for the working tree.
        commit: Option<String>,
        /// Every standard and every problem found.
        report: Report,
        /// Present when `canon.toml` holds `[adopt]` and no `[canon]`.
        adopter: Option<Adopted>,
    },
}

/// Why a `lint` command could not read the canon. A canon that breaks the
/// format is an [`Outcome`] with problems, not an error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The directory holds no `canon.toml`, in its working tree or at the
    /// commit.
    #[error(
        "{dir}: holds no canon.toml{at}",
        dir = dir.display(),
        at = at_commit(commit.as_deref())
    )]
    NoConfig {
        /// The directory as given.
        dir: PathBuf,
        /// The commit it was read at; `None` for the working tree.
        commit: Option<String>,
    },
    /// The working tree could not be read.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// The commit could not be read.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoConfig { .. } => "canon_not_found",
            Self::Worktree(err) => err.code(),
            Self::Git(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::NoConfig { .. } => Kind::NotFound,
            Self::Worktree(err) => err.kind(),
            Self::Git(err) => err.kind(),
        }
    }
}

/// The `lint` app's one translator into the workspace's error type
/// (STD-02 R12): a read failure crosses as the reader's own error, so its
/// typed form stays reachable.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::NoConfig { .. } => Self::new(err.kind(), err.code(), err),
            Error::Worktree(read) => read.into(),
            Error::Git(read) => read.into(),
        }
    }
}

/// The `lint` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct LintApp;

impl App for LintApp {
    type State = State;
    type Command = Command;
    type Outcome = Outcome;
    type Error = Error;

    fn audit(command: &Command) -> Option<AuditMeta> {
        command.audit()
    }

    /// Dispatch only: the error translation is the chokepoint's.
    fn run(ctx: &Ctx<'_>, command: Command) -> Result<Outcome, Error> {
        match command {
            Command::Canon { dir, rev } => canon::canon(ctx, dir, rev),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `lint` command through the kit's chokepoint, for the client
/// `origin`. No `lint` command is audited.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<LintApp>(runtime, origin, command)
}

/// ` at <commit>`, or nothing for the working tree.
fn at_commit(commit: Option<&str>) -> String {
    commit.map_or_else(String::new, |commit| format!(" at {commit}"))
}
