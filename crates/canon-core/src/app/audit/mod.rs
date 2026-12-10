//! The `audit` app: count a repository's findings per rule
//! (docs/design/check-script/2_design.md §4). It runs the generated
//! `check.sh`, which runs the scripts selected for the repository, under the
//! containment `check` gives it, reads the finding lines the scripts print,
//! and reports for each rule with a script its findings, the files they are
//! in and the total `canon.baseline` records for it. Findings never fail it;
//! a script that could not run does. Not audited: it writes and stores
//! nothing, so a count is recomputed at every call and never goes stale.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `read.rs`; the pure part, `rule.rs`. Running the
//! script, with the integrity and freshness guards, is the `check` app's;
//! reading its findings (`scan`) is shared with `baseline`.

mod read;

mod rule;

pub(crate) use read::scan;

use crate::app::check::Error as CheckError;
use crate::composition::{Ctx, Runtime, State};
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

/// The most findings an outcome lists; the counts cover every finding.
pub const FINDINGS: usize = 200;

/// What the `audit` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Count the findings of the adopter at `root`.
    Audit {
        /// The adopting repository's root.
        root: PathBuf,
        /// Only these standards, each `STD-nn`; none means every adopted one.
        standards: Vec<String>,
    },
}

impl Command {
    /// What the audit log records: nothing, since `audit` writes nothing.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Audit { .. } => None,
        }
    }
}

/// One rule's count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// `STD-nn`.
    pub standard: String,
    /// The rule's number.
    pub number: u32,
    /// The findings the scripts printed for it.
    pub findings: usize,
    /// The distinct files they are in.
    pub files: usize,
    /// The findings `canon.baseline` tolerates for it, over every path.
    pub baseline: u64,
}

/// One finding, as a script printed it: `STD-nn §Rn <path>[:<line>]: <what>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// `STD-nn`.
    pub standard: String,
    /// The rule's number.
    pub rule: u32,
    /// The path, relative to the root, without its line.
    pub path: String,
    /// The 1-based line, when the script gave one.
    pub line: Option<u32>,
    /// What is wrong, empty when the script gave no reason.
    pub message: String,
}

/// What an `audit` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The scripts ran and their findings were counted.
    Audited(Audit),
}

/// The counts and the bounded list of findings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audit {
    /// The root, as given.
    pub root: PathBuf,
    /// The vendored directory, relative to the root.
    pub path: String,
    /// Each rule with a script or a finding, by standard and number.
    pub rules: Vec<Rule>,
    /// The findings of those rules, by standard, rule, path and line, at
    /// most [`FINDINGS`] of them.
    pub findings: Vec<Finding>,
    /// How many findings the rules hold, listed or not.
    pub total: usize,
    /// The list is cut: `total` is above [`FINDINGS`].
    pub cut: bool,
    /// The output was cut or its tail may be missing, so the counts are
    /// lower bounds.
    pub output_cut: bool,
    /// Something a script started may have outlived it.
    pub unswept: bool,
}

/// Why an `audit` did not count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A standard is not an id `STD-nn`.
    StandardInvalid(String),
    /// The repository does not adopt the standard.
    NotAdopted(String),
    /// The scripts could not run: `check.sh` exited other than 0 or 1, was
    /// stopped by a signal or its deadline, or was interrupted.
    CannotRun {
        /// The vendored directory.
        path: String,
        /// How it ended, with the first line it printed about it.
        why: String,
    },
    /// `check.sh` exited 1 and printed no finding, so no script ran: a
    /// vendored file differs from its checksum, or the instruction file
    /// lost its managed block.
    Failed {
        /// The vendored directory.
        path: String,
        /// The first failure it printed.
        detail: String,
    },
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::StandardInvalid(_) => "standard_id_invalid",
            Self::NotAdopted(_) => "standard_not_adopted",
            Self::CannotRun { .. } => "check_cannot_run",
            Self::Failed { .. } => "check_failed",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::StandardInvalid(given) => {
                format!("--standard {given:?} is not a standard id STD-nn")
            }
            Self::NotAdopted(id) => format!("this repository does not adopt {id}"),
            Self::CannotRun { path, why } => format!("{path}/check.sh could not run ({why})"),
            Self::Failed { path, detail } => {
                format!("{path}/check.sh failed before any script ran: {detail}")
            }
        }
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::StandardInvalid(_) | Self::CannotRun { .. } => Kind::Usage,
            Self::NotAdopted(_) | Self::Failed { .. } => Kind::Refused,
        }
    }
}

/// Why an `audit` command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The audit is refused.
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
    Resolve(#[from] crate::app::resolve::Error),
    /// `check.sh` cannot be run, as `check` refuses it: not synced, stale,
    /// a lock format this tool does not read, or a write while it ran.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// `canon.baseline` could not be read.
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
            Self::Check(err) => err.code(),
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Resolve(err) => err.kind(),
            Self::Check(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `audit` app's one translator into the workspace's error type
/// (STD-02 R12): a resolve, check or working-tree failure crosses as its
/// own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Resolve(resolve) => resolve.into(),
            Error::Check(check) => check.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `audit` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct AuditApp;

impl App for AuditApp {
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
            Command::Audit { root, standards } => read::audit(ctx, root, &standards),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `audit` command through the kit's chokepoint, for the client
/// `origin`.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<AuditApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
