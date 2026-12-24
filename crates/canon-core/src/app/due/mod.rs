//! The `due` app: say how much of an adopter each standard's certification
//! ledger covers, and pick the batch of files a reader still owes
//! (docs/design/certification-ledger/2_design.md §3, §4 and §6). Not
//! audited: it writes nothing. Each file's rule set comes from the `resolve`
//! app, as `certify` takes it, so a sweep reads what a row records.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `read.rs`; the pure part, `rule.rs`. The ledger's
//! text is `format::ledger`'s.

mod read;
mod rule;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::app::resolve;
use crate::app::resolve::Line;
use crate::composition::{Ctx, Runtime, State};

/// The most files a batch holds when the caller names no bound.
pub const LIMIT: usize = 6;

/// The most lines a batch holds when the caller names no bound.
pub const LINES: usize = 1500;

/// What the `due` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Count each standard's ledger at `root` and pick a batch of due files.
    Due {
        /// The adopting repository's root.
        root: PathBuf,
        /// Only these standards, each `STD-nn`; none means every adopted one.
        standards: Vec<String>,
        /// The most files the batch holds; at least 1.
        limit: usize,
        /// The most lines the batch holds, but for a lone longer file; at
        /// least 1.
        lines: usize,
        /// Globs whose paths stay out of the batch.
        skip: Vec<String>,
    },
}

impl Command {
    /// What the audit log records: nothing, since `due` writes nothing.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Due { .. } => None,
        }
    }
}

/// Why a file is due for a standard (2_design.md §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The ledger has no row for the path.
    NoRow,
    /// The file's blob id is not the row's.
    Content,
    /// The row's version is above the pinned version.
    Version,
    /// A rule of the file's rule set was added or changed after the row's
    /// version; only those rules are due.
    Rules,
}

impl Reason {
    /// The name the output spells it with.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoRow => "no_row",
            Self::Content => "content",
            Self::Version => "version",
            Self::Rules => "rules",
        }
    }
}

/// One standard's reading of its ledger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// The pinned version.
    pub version: u32,
    /// Tracked regular files outside the vendored directory that the
    /// standard binds with a rule set that is not empty.
    pub bound: usize,
    /// Those whose row holds and is clean.
    pub clean: usize,
    /// Those whose row holds and is open.
    pub open: usize,
    /// Those due.
    pub due: usize,
    /// The rules of the rule sets of the batch's files for this standard,
    /// by number, each with the adopter's deviation on it.
    pub rules: Vec<Line>,
}

/// What one file of the batch owes one standard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owed {
    /// `STD-nn`.
    pub standard: String,
    /// Why the file is due.
    pub reason: Reason,
    /// The rules to read, by number: the whole rule set, or for
    /// [`Reason::Rules`] those added or changed since the row.
    pub rules: Vec<u32>,
}

/// One file of the batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// The file, relative to the root.
    pub path: String,
    /// Its line count in the working tree.
    pub lines: usize,
    /// The day, UTC, of the last commit that changed it; `None` in a
    /// shallow clone or when no commit has.
    pub changed: Option<String>,
    /// What it owes each standard it is due for, by standard.
    pub standards: Vec<Owed>,
}

/// What a `due` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The ledgers were read and a batch picked.
    Due(Due),
}

/// The totals and the batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    /// The root, as given.
    pub root: PathBuf,
    /// Whether the clone is shallow, so the batch is ordered by path alone.
    pub shallow: bool,
    /// The file bound the batch was picked under.
    pub limit: usize,
    /// The line bound the batch was picked under.
    pub lines: usize,
    /// Each standard read, by number.
    pub standards: Vec<Standard>,
    /// The batch, in reading order.
    pub batch: Vec<File>,
}

/// Why a `due` read nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file bound is 0.
    Limit,
    /// The line bound is 0.
    Lines,
    /// A `--skip` glob is empty.
    Skip,
    /// A standard is not an id `STD-nn`.
    StandardInvalid(String),
    /// The repository does not adopt the standard.
    NotAdopted(String),
    /// The standard's vendored copy cannot be read whole.
    Vendored {
        /// The code `resolve` gives the problem.
        code: &'static str,
        /// Its message.
        message: String,
    },
    /// A ledger file cannot be parsed; the message names the line.
    Ledger(String),
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Limit => "limit_invalid",
            Self::Lines => "lines_invalid",
            Self::Skip => "skip_invalid",
            Self::StandardInvalid(_) => "standard_id_invalid",
            Self::NotAdopted(_) => "standard_not_adopted",
            Self::Vendored { code, .. } => code,
            Self::Ledger(_) => "ledger_invalid",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Limit => "--limit is 0; a batch holds at least one file".to_owned(),
            Self::Lines => "--lines is 0; a batch holds at least one line".to_owned(),
            Self::Skip => "--skip is empty; pass a glob such as 'crates/store/**'".to_owned(),
            Self::StandardInvalid(given) => {
                format!("--standard {given:?} is not a standard id STD-nn")
            }
            Self::NotAdopted(id) => format!("this repository does not adopt {id}"),
            Self::Vendored { message, .. } => message.clone(),
            Self::Ledger(message) => format!("{message}; fix the ledger file by hand"),
        }
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Limit | Self::Lines | Self::Skip | Self::StandardInvalid(_) => Kind::Usage,
            Self::NotAdopted(_) | Self::Vendored { .. } => Kind::Refused,
            Self::Ledger(_) => Kind::Corrupt,
        }
    }
}

/// Why a `due` command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The read is refused.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// The declaration or the vendored copy cannot be read, as `resolve`
    /// refuses it.
    #[error(transparent)]
    Resolve(#[from] resolve::Error),
    /// Listing the tracked files, hashing them or walking the history failed.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The working tree could not be read.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { refusal, .. } => refusal.code(),
            Self::Resolve(err) => err.code(),
            Self::Git(err) => err.code(),
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Resolve(err) => err.kind(),
            Self::Git(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `due` app's one translator into the workspace's error type
/// (STD-02 R12): a resolve, git or working-tree failure crosses as its own
/// error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Resolve(resolve) => resolve.into(),
            Error::Git(git) => git.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `due` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct DueApp;

impl App for DueApp {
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
            Command::Due {
                root,
                standards,
                limit,
                lines,
                skip,
            } => read::due(
                ctx,
                root,
                &read::Ask {
                    standards: &standards,
                    limit,
                    lines,
                    skip: &skip,
                },
            ),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `due` command through the kit's chokepoint, for the client
/// `origin`.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<DueApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
