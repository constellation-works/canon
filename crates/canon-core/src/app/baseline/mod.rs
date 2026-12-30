//! The `baseline` app: rewrite an adopter's `canon.baseline` from a fresh
//! run of its scripts (docs/design/check-script/2_design.md §5, "The
//! ratchet"). Audited, since it writes. Each entry becomes the lower of its
//! count and the findings the scripts print now, and an entry at zero is
//! removed, so a plain run adds and raises nothing. Asked to admit one rule
//! that has an `[[adopt.deviation]]`, it records that rule's current counts
//! instead.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `write.rs`; the pure part, `rule.rs`. Running the
//! scripts and reading their findings is the `check` app's; the file's text
//! is `format::baseline`'s.

mod rule;
mod write;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::app::check;
use crate::app::fetch::Refusal as Declaration;
use crate::composition::{Ctx, Runtime, State};

/// What the `baseline` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Rewrite the `canon.baseline` of the adopter at `root`.
    Baseline {
        /// The adopting repository's root.
        root: PathBuf,
        /// The rule whose current counts are recorded, `STD-nn §Rn`; `None`
        /// only lowers.
        admit: Option<String>,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Baseline { .. } => Some(AuditMeta::new("baseline")),
        }
    }
}

/// One entry the file holds after the write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The rule, `STD-nn §Rn`.
    pub rule: String,
    /// The path, relative to the root.
    pub path: String,
    /// The findings the path may keep.
    pub count: u64,
    /// The count the file held before; `None` for an entry the admitted
    /// rule added.
    pub was: Option<u64>,
}

/// One entry the write removed: the path has no finding of its rule left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    /// The rule, `STD-nn §Rn`.
    pub rule: String,
    /// The path, relative to the root.
    pub path: String,
    /// The count the file held.
    pub was: u64,
}

/// What a `baseline` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The file holds the lowered counts, and the admitted rule's current
    /// ones.
    Written {
        /// The root, as given.
        root: PathBuf,
        /// The file, relative to the root.
        file: String,
        /// The rule admitted, `STD-nn §Rn`, when one was.
        admitted: Option<String>,
        /// Each entry the file holds, in the file's order.
        entries: Vec<Line>,
        /// Each entry removed, in the file's order.
        removed: Vec<Removed>,
        /// Whether the file changed: written, created or removed.
        changed: bool,
        /// Something a script started may have outlived it.
        unswept: bool,
    },
}

/// Why a `baseline` wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `--admit` is not `STD-nn §Rn`.
    RuleInvalid(String),
    /// `canon.toml` has no `[[adopt.deviation]]` on the admitted rule.
    NoDeviation(String),
    /// The declaration cannot be read.
    Declaration(Declaration),
    /// The baseline cannot be read: a malformed line, a repeated key, or
    /// bytes that are not UTF-8.
    BaselineInvalid(String),
    /// A counted path cannot be represented in the baseline file.
    PathUnrepresentable(String),
    /// The scripts printed past the output cap or ended while something held
    /// their output, so the counts are lower bounds.
    OutputCut {
        /// The vendored directory.
        path: String,
    },
    /// Another operation holds the repository's worktree lock.
    Busy {
        /// Process reported as holding the lock, if available.
        holder: Option<u32>,
    },
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::RuleInvalid(_) => "rule_invalid",
            Self::NoDeviation(_) => "deviation_missing",
            Self::Declaration(refusal) => refusal.code(),
            Self::BaselineInvalid(_) => "baseline_invalid",
            Self::PathUnrepresentable(_) => "baseline_path_unrepresentable",
            Self::OutputCut { .. } => "check_output_cut",
            Self::Busy { .. } => "concurrent_edit",
        }
    }

    /// A one-line message; each says nothing was written.
    #[must_use]
    pub fn message(&self) -> String {
        let said = match self {
            Self::RuleInvalid(given) => {
                format!("--admit {given:?} is not a rule STD-nn §Rn, such as 'STD-12 §R13'")
            }
            Self::NoDeviation(rule) => format!(
                "canon.toml has no [[adopt.deviation]] on {rule}, and only a rule with one may \
                 have baseline entries"
            ),
            Self::Declaration(refusal) => refusal.message(),
            Self::BaselineInvalid(why) => format!("{why}; fix canon.baseline by hand"),
            Self::PathUnrepresentable(path) => format!(
                "finding path {path:?} cannot be represented in canon.baseline; rename the path or fix the check output and run baseline again"
            ),
            Self::OutputCut { path } => format!(
                "{path}/check.sh printed past the output cap or ended while something held its \
                 output, so the counts are lower bounds"
            ),
            Self::Busy { holder } => {
                let identity = holder
                    .map(|pid| format!(" (pid {pid})"))
                    .unwrap_or_default();
                format!(
                    "another operation holds this repository's worktree lock{identity}; wait \
                     for it to finish and run baseline again"
                )
            }
        };
        format!("{said}; nothing was written")
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::RuleInvalid(_) => Kind::Usage,
            Self::NoDeviation(_) | Self::OutputCut { .. } | Self::PathUnrepresentable(_) => {
                Kind::Refused
            }
            Self::Declaration(refusal) => refusal.kind(),
            Self::BaselineInvalid(_) => Kind::Corrupt,
            Self::Busy { .. } => Kind::Busy,
        }
    }
}

/// Why a `baseline` command failed; nothing was written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The rewrite is refused.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// The scripts did not run to a count, as `check` refuses it.
    #[error(transparent)]
    Check(#[from] check::Error),
    /// The working tree could not be read or written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { refusal, .. } => refusal.code(),
            Self::Check(err) => err.code(),
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Check(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `baseline` app's one translator into the workspace's error type
/// (STD-02 R12): a check or working-tree failure crosses as its own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Check(check) => check.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `baseline` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct BaselineApp;

impl App for BaselineApp {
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
            Command::Baseline { root, admit } => write::baseline(ctx, root, admit.as_deref()),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `baseline` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<BaselineApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
