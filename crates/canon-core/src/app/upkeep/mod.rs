//! The `upkeep` app: the candidates of an upkeep pass, a kept rule, and
//! the line that closes a pass (docs/design/0-canon/2_design.md §8.2). A pass
//! reads and decides nothing; `keep` and `close` write the canon's working
//! tree and are audited.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The flows are `read.rs` (read the canon at one commit from git
//! objects), `keep.rs` and `close.rs` (write under amend's lock, through
//! its guarded write); the pure decisions are `rule.rs`.

mod close;

mod keep;

mod read;

mod rule;

use crate::composition::{Ctx, Runtime, State};
use crate::format::config;
use crate::format::index::{Check, Origin as RuleOrigin};
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

pub use crate::app::status::Unread;

/// What the `upkeep` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Compute the candidates of the canon whose repository root is `dir`,
    /// at `rev`.
    Pass {
        /// The canon repository's root.
        dir: PathBuf,
        /// The revision to read the canon at; `None` for `HEAD`.
        rev: Option<String>,
        /// The directory holding the adopters' clones, one per name; `None`
        /// reads no adopter.
        clones: Option<PathBuf>,
    },
    /// Record that the owner keeps a rule, in the working tree.
    Keep {
        /// The canon's root.
        dir: PathBuf,
        /// The rule, `STD-nn §Rn`.
        rule: String,
        /// Why it is kept.
        reason: String,
    },
    /// Append the line that closes a pass to `UPKEEP.md`, in the working
    /// tree.
    Close {
        /// The canon's root.
        dir: PathBuf,
    },
}

impl Command {
    /// What the audit log records: nothing for a pass, which changes no
    /// durable state (STD-01 R31), and the command for a write. Exhaustive,
    /// so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Pass { .. } => None,
            Self::Keep { .. } => Some(AuditMeta::new("upkeep keep")),
            Self::Close { .. } => Some(AuditMeta::new("upkeep close")),
        }
    }
}

/// What an `upkeep` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The candidates of a pass.
    Passed(Pass),
    /// A rule was kept.
    Kept(Kept),
    /// A pass was closed.
    Closed(Closed),
}

/// The candidates of one pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    /// The canon's root, as given.
    pub dir: PathBuf,
    /// The canon commit read.
    pub commit: String,
    /// The commit of the last pass: the last that changed `UPKEEP.md`.
    pub since: Option<String>,
    /// The normative changes since; `None` in a shallow clone.
    pub changes: Option<u32>,
    /// Each declared adopter that could not be read, and why; the pass
    /// still counts the others.
    pub unread: Vec<(String, Unread)>,
    /// The inbox rows that could not be read, left out of the signals, as
    /// `inbox list` reports them.
    pub inbox_bad: usize,
    /// Each candidate kind, in the design's order.
    pub kinds: Vec<Selection>,
}

/// A kind of candidate (design §8.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateKind {
    /// `review` rules with no signal since the last pass.
    Unused,
    /// `seeded` or `unrecorded` rules with no signal ever.
    Unproven,
    /// Rules with deviations in two or more adopters, or two or more open
    /// gaps.
    Contested,
    /// Pairs of live rules whose wording overlaps, or that are cited
    /// together most of the time.
    Overlapping,
    /// `review` rules with misses.
    Missed,
}

impl CandidateKind {
    /// Every kind, in the design's order.
    pub const ALL: [Self; 5] = [
        Self::Unused,
        Self::Unproven,
        Self::Contested,
        Self::Overlapping,
        Self::Missed,
    ];

    /// Its stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unused => "unused",
            Self::Unproven => "unproven",
            Self::Contested => "contested",
            Self::Overlapping => "overlapping",
            Self::Missed => "missed",
        }
    }
}

/// A source of evidence a kind reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// The inbox of gaps, misses and corrections.
    Inbox,
    /// The adopters' clones: their trees, commit messages and deviations.
    Adopters,
}

impl Source {
    /// Its stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Adopters => "adopters",
        }
    }
}

/// One kind's candidates, or why it was not computed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The kind.
    pub kind: CandidateKind,
    /// Whether it was computed: never when a source it needs is absent, so
    /// an absent source never reads as no candidates.
    pub computed: bool,
    /// The sources it needs that are absent. For a computed kind, the
    /// sources of a criterion that was left out.
    pub missing: Vec<Source>,
    /// The candidates; empty when not computed.
    pub candidates: Vec<Candidate>,
}

/// One candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Candidate {
    /// One rule.
    Rule(RuleRef),
    /// Two rules that overlap.
    Pair {
        /// The first rule, in canon order.
        first: RuleRef,
        /// The second.
        second: RuleRef,
        /// What they share.
        by: By,
        /// Words both hold, or commit messages citing both.
        shared: u32,
        /// Words either holds, or commit messages citing either.
        union: u32,
    },
}

/// What two overlapping rules share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// Their wording.
    Wording,
    /// The commit messages that cite them.
    Citation,
}

impl By {
    /// Its stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wording => "wording",
            Self::Citation => "citation",
        }
    }
}

/// A live rule a candidate names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleRef {
    /// `STD-nn`.
    pub standard: String,
    /// The rule number.
    pub number: u32,
    /// What enforces it.
    pub check: Check,
    /// Why it exists.
    pub origin: RuleOrigin,
}

/// A rule kept in the working tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The canon's root, as given.
    pub dir: PathBuf,
    /// `STD-nn`.
    pub standard: String,
    /// The rule number.
    pub number: u32,
    /// The date written, `YYYY-MM-DD`.
    pub date: String,
    /// The reason written.
    pub reason: String,
    /// Whether the rule was already kept, and is kept again.
    pub replaced: bool,
    /// The file written, relative to the root.
    pub file: String,
}

/// A pass closed in the working tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    /// The canon's root, as given.
    pub dir: PathBuf,
    /// The file appended to, relative to the root.
    pub file: String,
    /// The line appended, without its newline.
    pub line: String,
    /// What the line counts.
    pub counts: Counts,
}

/// What a closed pass counts since the last one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Normative changes: the standards' version bumps.
    pub changes: u32,
    /// Rules retired without a merge.
    pub retired: u32,
    /// Rules retired into another.
    pub merged: u32,
    /// `review` rules given a gate (`portable` or `local`).
    pub gated: u32,
    /// Rules newly kept, or kept again.
    pub kept: u32,
}

/// Why an `upkeep` command answered nothing or wrote nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The command is refused; `code` says why (docs/reference.md lists them).
    #[error("{message}")]
    Refused {
        /// The stable code.
        code: &'static str,
        /// One line saying why.
        message: String,
    },
    /// The repository holds no canon at the commit.
    #[error("{dir}: holds no canon at {commit}", dir = dir.display())]
    NoCanon {
        /// The directory as given.
        dir: PathBuf,
        /// The commit read.
        commit: String,
    },
    /// `canon.toml` could not be read.
    #[error("{}", .0.message())]
    Config(config::Refusal),
    /// Opening or writing the working tree failed, as amend's would.
    #[error(transparent)]
    Canon(crate::app::amend::Error),
    /// The repository could not be read.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The inbox could not be read, as `canon inbox list` would fail.
    #[error(transparent)]
    Inbox(#[from] crate::app::inbox::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { code, .. } => code,
            Self::NoCanon { .. } => "canon_not_found",
            Self::Config(refusal) => refusal.code(),
            Self::Canon(err) => err.code(),
            Self::Git(err) => err.code(),
            Self::Inbox(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { code, .. } => match *code {
                "invalid_input" => Kind::Usage,
                "unknown_standard" | "unknown_rule" => Kind::NotFound,
                _ => Kind::Refused,
            },
            Self::NoCanon { .. } => Kind::NotFound,
            Self::Config(_) => Kind::Refused,
            Self::Canon(err) => err.kind(),
            Self::Git(err) => err.kind(),
            Self::Inbox(err) => err.kind(),
        }
    }
}

impl From<crate::app::status::Error> for Error {
    fn from(err: crate::app::status::Error) -> Self {
        use crate::app::status::Error as Status;
        match err {
            Status::NoCanon { dir, commit } => Self::NoCanon { dir, commit },
            Status::Refused(refusal, _) => Self::Config(refusal),
            Status::Git(read) => Self::Git(read),
            other @ (Status::ReportInsideStandard(_) | Status::Worktree(_)) => Self::Refused {
                code: other.code(),
                message: other.to_string(),
            },
        }
    }
}

impl From<crate::app::amend::Error> for Error {
    fn from(err: crate::app::amend::Error) -> Self {
        Self::Canon(err)
    }
}

/// The `upkeep` app's one translator into the workspace's error type
/// (STD-02 R12): a read or write failure crosses as its reader's own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Git(read) => read.into(),
            Error::Canon(canon) => canon.into(),
            Error::Inbox(inbox) => inbox.into(),
            err @ (Error::Refused { .. } | Error::NoCanon { .. } | Error::Config(_)) => {
                let kind = err.kind();
                let code = err.code();
                Self::new(kind, code, err)
            }
        }
    }
}

/// The `upkeep` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct UpkeepApp;

impl App for UpkeepApp {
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
            Command::Pass { dir, rev, clones } => {
                read::pass(ctx, dir, rev.as_deref(), clones.as_deref()).map(Outcome::Passed)
            }
            Command::Keep { dir, rule, reason } => {
                keep::keep(ctx, dir, &rule, &reason).map(Outcome::Kept)
            }
            Command::Close { dir } => close::close(ctx, dir).map(Outcome::Closed),
        }
    }

    fn target(outcome: &Outcome) -> Option<String> {
        match outcome {
            Outcome::Passed(_) => None,
            Outcome::Kept(kept) => Some(format!("{} §R{}", kept.standard, kept.number)),
            Outcome::Closed(_) => Some("UPKEEP.md".to_owned()),
        }
    }
}

/// Run one `upkeep` command through the kit's chokepoint, for the client
/// `origin`.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<UpkeepApp>(runtime, origin, command)
}

/// The refusal `code`, saying `message`.
fn refused(code: &'static str, message: String) -> Error {
    Error::Refused { code, message }
}

#[cfg(test)]
mod tests;
