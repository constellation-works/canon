//! The `foresight` app: each shipped foresight question with the canon's
//! answer to it. Read-only, so never audited (STD-01 R31).
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `list.rs`; the questions are `crate::format::foresight::question`
//! and the file's parse is `format::foresight`.

mod list;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::composition::{Ctx, Runtime, State};
use crate::format::foresight::Answer;
use crate::format::foresight::question::Question;

/// What the `foresight` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// List every shipped question with the answer the canon in `dir` gives
    /// it, from its working tree.
    List {
        /// The directory holding `canon.toml`; `foresight.toml` is in the
        /// directory its `[canon] path` names.
        dir: PathBuf,
    },
}

impl Command {
    /// What the audit log records: nothing, since a listing changes no
    /// durable state (STD-01 R31). Exhaustive, so a new command decides
    /// (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::List { .. } => None,
        }
    }
}

/// What a `foresight` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Every shipped question, in shipped order, with its answer.
    Listed {
        /// The directory the canon was read from.
        dir: PathBuf,
        /// Each question and the answer `foresight.toml` gives it; `None`
        /// when it gives none.
        questions: Vec<(Question, Option<Answer>)>,
    },
}

/// Why a `foresight` command listed nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The directory holds no `canon.toml`.
    #[error("{dir}: holds no canon.toml", dir = dir.display())]
    NoConfig {
        /// The directory as given.
        dir: PathBuf,
    },
    /// `canon.toml` declares no `[canon]`: the repository only adopts.
    #[error("{dir}: canon.toml declares no [canon] table", dir = dir.display())]
    NoCanon {
        /// The directory as given.
        dir: PathBuf,
    },
    /// `[canon] path` names no directory beneath the root.
    #[error("canon.toml: path {path:?} names no directory beneath the canon root")]
    NoStandards {
        /// The path as declared.
        path: String,
    },
    /// `canon.toml` is not UTF-8 or does not parse; `code` is the lint's.
    #[error("{message}")]
    Config {
        /// `config_invalid` or `format_unsupported`.
        code: &'static str,
        /// What is wrong with it.
        message: String,
    },
    /// `foresight.toml` is malformed; the message says how.
    #[error("{0}")]
    Invalid(String),
    /// The working tree could not be read.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoConfig { .. } | Self::NoCanon { .. } => "canon_not_found",
            Self::NoStandards { .. } => "layout_missing",
            Self::Config { code, .. } => code,
            Self::Invalid(_) => "foresight_invalid",
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::NoConfig { .. } | Self::NoCanon { .. } | Self::NoStandards { .. } => {
                Kind::NotFound
            }
            Self::Config { .. } | Self::Invalid(_) => Kind::Config,
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `foresight` app's one translator into the workspace's error type
/// (STD-02 R12): a read failure crosses as the reader's own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::NoConfig { .. }
            | Error::NoCanon { .. }
            | Error::NoStandards { .. }
            | Error::Config { .. }
            | Error::Invalid(_) => Self::new(err.kind(), err.code(), err),
            Error::Worktree(read) => read.into(),
        }
    }
}

/// The `foresight` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct ForesightApp;

impl App for ForesightApp {
    type State = State;
    type Command = Command;
    type Outcome = Outcome;
    type Error = Error;

    fn audit(command: &Command) -> Option<AuditMeta> {
        command.audit()
    }

    /// Dispatch only: the error translation is the chokepoint's.
    fn run(_ctx: &Ctx<'_>, command: Command) -> Result<Outcome, Error> {
        match command {
            Command::List { dir } => list::list(dir),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `foresight` command through the kit's chokepoint, for the client
/// `origin`. No `foresight` command is audited.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<ForesightApp>(runtime, origin, command)
}
