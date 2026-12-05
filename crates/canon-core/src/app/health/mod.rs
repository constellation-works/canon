//! The `health` app: whether the canon is governing, as the readings of
//! design §10 at one canon commit. Read-only, so never audited (STD-01 R31).
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `read.rs`, which reads the canon and the
//! adopters' clones from git objects and the inbox from the store;
//! `rule.rs` counts what it read. A reading whose source is missing at run
//! time is [`Reading::Unavailable`] with a reason, never a zero.

mod read;

pub(crate) mod rule;

pub use crate::app::status::Unread;
use crate::composition::{Ctx, Runtime, State};
use crate::format::config;
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

/// What the `health` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Read the canon whose repository root is `dir` at `rev`, its inbox,
    /// and each adopter it declares from its clone `<clones>/<name>`.
    Read {
        /// The canon repository's root.
        dir: PathBuf,
        /// The revision to read the canon at; `None` for `HEAD`.
        rev: Option<String>,
        /// The directory holding the adopters' clones; `None` leaves the
        /// per-adopter coverage unavailable.
        clones: Option<PathBuf>,
    },
}

impl Command {
    /// What the audit log records: nothing, since a reading changes no
    /// durable state (STD-01 R31). Exhaustive (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Read { .. } => None,
        }
    }
}

/// A reading, or why its source is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading<T> {
    /// The source was read.
    Available(T),
    /// It was not: a stable code saying which source is missing and why.
    Unavailable(&'static str),
}

/// One standard's rules against its budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    /// `STD-nn`.
    pub id: String,
    /// Its live rules.
    pub live: u32,
    /// Its retired rules.
    pub retired: u32,
    /// Its line in `[canon.budget]`; `None` when it has none.
    pub budget: Option<u32>,
}

/// What enforces one standard's live rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    /// `STD-nn`.
    pub id: String,
    /// A script the canon ships.
    pub portable: u32,
    /// A local gate that covers the whole rule.
    pub local: u32,
    /// A local gate that covers part of it.
    pub partial: u32,
    /// A reviewer.
    pub review: u32,
}

/// What enforces the live rules an adopter adopted, by its own gates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gates {
    /// Portable rules: the script ships with the canon.
    pub portable: u32,
    /// Local rules with a gate in `[adopt.gates]`.
    pub gated: u32,
    /// Local rules with a gate, marked partial in the canon.
    pub partial: u32,
    /// Local rules with no gate.
    pub ungated: u32,
    /// Review rules.
    pub review: u32,
    /// Gate keys naming no live rule of the canon, as written.
    pub stale: Vec<String>,
}

/// One adopter's coverage, or why it was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adopter {
    /// Its name, as declared.
    pub name: String,
    /// Its gates, or why its clone was not read.
    pub gates: Result<Gates, Unread>,
}

/// The corrections filed per week, by the repository each surfaced in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Corrections {
    /// The ISO weeks of the window, oldest first: `2026-W49`.
    pub weeks: Vec<String>,
    /// One row per repository, in name order; `None` for an item filed
    /// with none.
    pub repos: Vec<Repo>,
}

/// One repository's corrections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    /// The repository, as filed; `None` for none.
    pub repo: Option<String>,
    /// Every correction filed, at any time.
    pub total: u32,
    /// Those filed in each week of the window, in its order.
    pub weeks: Vec<u32>,
}

/// The gaps and misses naming one rule, by state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filed {
    /// `STD-nn §Rn`, `STD-nn new`, or `new`.
    pub rule: String,
    /// `gap` or `miss`.
    pub kind: &'static str,
    /// Open.
    pub open: u32,
    /// Drafted.
    pub drafted: u32,
    /// Applied.
    pub applied: u32,
    /// Rejected.
    pub rejected: u32,
    /// Covered.
    pub covered: u32,
}

/// How long the applied items of one kind waited for their version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answered {
    /// `gap` or `miss`.
    pub kind: &'static str,
    /// Applied items whose version has a date.
    pub answered: u32,
    /// Applied items whose version has none at the commit.
    pub undated: u32,
    /// Applied items whose version is dated before they were filed: left
    /// out of the median and the maximum.
    pub early: u32,
    /// The median days from filing to the version's date.
    pub median_days: Option<i64>,
    /// The longest.
    pub max_days: Option<i64>,
}

/// The inbox's gaps and misses by rule, and the time to answer them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByRule {
    /// One row per rule and kind, in rule then kind order.
    pub rules: Vec<Filed>,
    /// One per kind: gap, then miss.
    pub answered: Vec<Answered>,
}

/// The rule changes of one month.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Month {
    /// `YYYY-MM`.
    pub month: String,
    /// Rules added.
    pub added: u32,
    /// Normative changes, each version of a rule once.
    pub changed: u32,
    /// Rules retired into another.
    pub merged: u32,
    /// Rules retired otherwise.
    pub retired: u32,
}

/// The rule changes per month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    /// From the earliest dated change to the current month, zero-filled.
    pub months: Vec<Month>,
    /// Rules added on an `"unknown"` date.
    pub unknown_added: u32,
    /// Dates in the rules or their history that are not a calendar
    /// `YYYY-MM-DD`, counted in no month.
    pub undated: u32,
}

/// The counts of the last closed pass, from its `UPKEEP.md` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// The version bumps it counted.
    pub changes: u32,
    /// Rules retired.
    pub retired: u32,
    /// Rules merged.
    pub merged: u32,
    /// Review rules gated.
    pub gated: u32,
    /// Rules kept.
    pub kept: u32,
}

/// Upkeep: the changes since the last pass, and its result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upkeep {
    /// `status`'s reading: the changes since the last pass and whether
    /// one is due.
    pub due: crate::app::status::Upkeep,
    /// The last pass's line.
    pub last: Reading<Pass>,
}

/// The foresight questions and how many the canon answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foresight {
    /// The questions shipped, merged ones left out.
    pub questions: u32,
    /// Those with an answer.
    pub answered: u32,
    /// The ids of the rest, in listed order.
    pub unanswered: Vec<String>,
}

/// Every reading of design §10 at one commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    /// The canon repository's root, as given.
    pub dir: PathBuf,
    /// The full commit id read.
    pub commit: String,
    /// Live and retired rules per standard, against the budget.
    pub rules: Vec<Count>,
    /// Check coverage per standard.
    pub checks: Vec<Checks>,
    /// Check coverage per adopter; unavailable without `--clones`.
    pub adopters: Reading<Vec<Adopter>>,
    /// The live rules by origin, in the format's order.
    pub origins: Vec<(&'static str, u32)>,
    /// The inbox rows that could not be read, when the inbox was.
    pub inbox_bad: Option<usize>,
    /// Corrections per week, per repository.
    pub corrections: Reading<Corrections>,
    /// Gaps and misses by rule, and the time to answer.
    pub by_rule: Reading<ByRule>,
    /// Rules added, changed, merged and retired per month.
    pub changes: Reading<Changes>,
    /// Upkeep.
    pub upkeep: Upkeep,
    /// Foresight questions unanswered.
    pub foresight: Reading<Foresight>,
}

/// What a `health` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The readings.
    Read(Box<Health>),
}

/// Why `health` could not read the canon. A reading whose source is
/// missing is [`Reading::Unavailable`], not an error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The commit holds no `canon.toml`, or one with no `[canon]` table.
    #[error("{dir}: holds no canon at {commit}", dir = dir.display())]
    NoCanon {
        /// The directory as given.
        dir: PathBuf,
        /// The commit read.
        commit: String,
    },
    /// The canon's `canon.toml` at the commit cannot be read.
    #[error("{}", .0.message())]
    Refused(config::Refusal),
    /// The repository could not be read.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoCanon { .. } => "canon_not_found",
            Self::Refused(refusal) => refusal.code(),
            Self::Git(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::NoCanon { .. } => Kind::NotFound,
            Self::Refused(_) => Kind::Refused,
            Self::Git(err) => err.kind(),
        }
    }
}

impl From<crate::app::status::Error> for Error {
    fn from(err: crate::app::status::Error) -> Self {
        use crate::app::status::Error as Status;
        match err {
            Status::NoCanon { dir, commit } => Self::NoCanon { dir, commit },
            Status::Refused(refusal) => Self::Refused(refusal),
            Status::Git(read) => Self::Git(read),
        }
    }
}

/// The `health` app's one translator into the workspace's error type
/// (STD-02 R12): a read failure crosses as the reader's own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::NoCanon { .. } | Error::Refused(_) => Self::new(err.kind(), err.code(), err),
            Error::Git(read) => read.into(),
        }
    }
}

/// The `health` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct HealthApp;

impl App for HealthApp {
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
            Command::Read { dir, rev, clones } => {
                read::read(ctx, dir, rev.as_deref(), clones.as_deref())
                    .map(|health| Outcome::Read(Box::new(health)))
            }
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `health` command through the kit's chokepoint, for the client
/// `origin`. No `health` command is audited.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<HealthApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
