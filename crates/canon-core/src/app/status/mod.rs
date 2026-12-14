//! The `status` app: one reading of a canon and its adopters at one canon
//! commit (design §10). A plain reading is read-only; reports are audited.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `read.rs`, which reads the canon and each
//! adopter's clone from git objects; `rule.rs` decides the pins' distance
//! and the upkeep count from what it read.

mod read;
mod report;
mod rule;

pub(crate) use read::{Located, UPKEEP, declaration, lint_at, locate, upkeep};
pub(crate) use rule::changes;

use crate::app::inbox::Unresolved;
use crate::composition::{Ctx, Runtime, State};
use crate::format::baseline::Total;
use crate::format::config;
use crate::format::lint::Report;
use crate::format::vendor::distance::Distance;
use crate::format::vendor::integrity::Integrity;
use crate::format::vendor::report::Script;
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

/// What the `status` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Read the canon whose repository root is `dir` at `rev`, and each
    /// adopter it declares from its clone `<clones>/<name>`.
    Read {
        /// The canon repository's root.
        dir: PathBuf,
        /// The revision to read the canon at; `None` for `HEAD`.
        rev: Option<String>,
        /// The directory holding the adopters' clones, one per name; `None`
        /// reads no adopter.
        clones: Option<PathBuf>,
        /// Closed task ids supplied by the caller for debt reviews.
        closed_tasks: std::collections::BTreeSet<String>,
        /// Optional destination for generated reports.
        report: Option<PathBuf>,
    },
}

impl Command {
    /// What the audit log records: nothing, since a reading changes no
    /// durable state (STD-01 R31). Exhaustive, so a new command decides
    /// (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Read { report, .. } => report.as_ref().map(|_| AuditMeta::new("status")),
        }
    }
}

/// One standard of the canon at the commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// Its version; `None` when its frontmatter has none the format reads.
    pub version: Option<u32>,
    /// The git tree id of its directory.
    pub tree: String,
}

/// Why an adopter was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// No directory of clones was given.
    NoClones,
    /// No git repository is at `<clones>/<name>`.
    NotCloned,
    /// The clone has no commit at the ref.
    RefUnavailable,
    /// Its `canon.toml` at the ref is missing, does not parse, or declares
    /// no `[adopt]` table.
    NotAdopting,
    /// Reading it failed, with the reader's error code: a name that is no
    /// plain path segment, an `[adopt] path` outside the repository, a
    /// `canon.toml` past the size cap, or `git` failing.
    Unreadable {
        /// The stable error code.
        code: &'static str,
    },
    /// Its `canon.toml` or `canon.lock` at the ref names a format this
    /// tool does not read. Nothing is taken from other data instead.
    FormatUnsupported {
        /// The one-line message, naming the file, the format found and the
        /// format this tool reads.
        message: String,
    },
}

impl Unread {
    /// The stable code of an adopter of a format this tool does not read.
    pub const FORMAT_UNSUPPORTED: &'static str = "format_unsupported";

    /// Its stable name.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NoClones => "no_clones",
            Self::NotCloned => "not_cloned",
            Self::RefUnavailable => "ref_unavailable",
            Self::NotAdopting => "not_adopting",
            Self::Unreadable { .. } | Self::FormatUnsupported { .. } => "unreadable",
        }
    }

    /// The error code of an unreadable adopter.
    #[must_use]
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Unreadable { code } => Some(code),
            Self::FormatUnsupported { .. } => Some(Self::FORMAT_UNSUPPORTED),
            Self::NoClones | Self::NotCloned | Self::RefUnavailable | Self::NotAdopting => None,
        }
    }

    /// The sentence saying why, when the code alone does not.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::FormatUnsupported { message } => Some(message),
            Self::NoClones
            | Self::NotCloned
            | Self::RefUnavailable
            | Self::NotAdopting
            | Self::Unreadable { .. } => None,
        }
    }
}

impl From<crate::git::Error> for Unread {
    fn from(err: crate::git::Error) -> Self {
        Self::Unreadable { code: err.code() }
    }
}

/// One pin of an adopter, against the canon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// `STD-nn`.
    pub id: String,
    /// The version pinned.
    pub pinned: u32,
    /// The canon's version; `None` when the canon lacks it or its version.
    pub canon: Option<u32>,
    /// How far the pin is from the canon.
    pub distance: Distance,
}

/// What an adopter's clone holds at its ref.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vendored {
    /// The declaration read at the same commit as the pins.
    pub adopt: Box<config::Adopt>,
    /// Declines and deviations that need review.
    pub findings: Vec<crate::format::lint::Problem>,
    /// Distance of the active principles, when the canon holds them.
    pub principles_distance: Option<&'static str>,
    /// Whether the vendored copy has a `canon.lock`; without one the pins
    /// are read from each standard's frontmatter and carry no tree.
    pub lock: bool,
    /// The canon commit `canon.lock` pins; `None` without a lock.
    pub locked: Option<String>,
    /// Whether that commit is on the canon's origin: reachable from one of
    /// the canon repository's `refs/remotes/origin/*`, as of its last fetch.
    /// `false` for a pin no published canon has, such as one synced from a
    /// local clone; `None` without a lock, when the canon repository has no
    /// such ref, when it cannot be asked, or when it is a shallow clone and
    /// no such ref reaches the commit in the history it holds.
    pub published: Option<bool>,
    /// Each pin, in id order.
    pub pins: Vec<Pin>,
    /// Whether the copy is intact, as its `check.sh` judges it.
    pub integrity: Integrity,
    /// Whether the instruction file holds the managed block.
    pub block: bool,
    /// The check scripts of its pinned standards that differ from the
    /// canon's, by path; none when they are the same.
    pub scripts: Vec<Script>,
    /// The total its `canon.baseline` at the ref records for each rule,
    /// in the file's order; none without the file. The error code when the
    /// file could not be read.
    pub baseline: Result<Vec<Total>, &'static str>,
}

/// What reading an adopter gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The adopter was read.
    Read(Vendored),
    /// It was not, and why.
    Unread(Unread),
}

/// One adopter as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adopter {
    /// Its name, as declared.
    pub name: String,
    /// Its clone, `<clones>/<name>`; `None` without a directory of clones,
    /// or for a name that is not one plain path segment.
    pub clone: Option<PathBuf>,
    /// The ref read in the clone.
    pub reference: String,
    /// The commit at the ref, when there is one.
    pub commit: Option<String>,
    /// When the clone last fetched the ref, RFC 3339 UTC (the ref's
    /// newest reflog entry); `None` when unknown. The reading fetches
    /// nothing, so it is as of this time.
    pub fetched: Option<String>,
    /// What reading it gave.
    pub reading: Reading,
}

/// Whether an upkeep pass is due (design §8.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upkeep {
    /// The normative changes between passes; `None` when no
    /// `[canon.upkeep]` is declared.
    pub every: Option<u32>,
    /// The normative changes since the last pass; `None` when they cannot
    /// be counted.
    pub changes: Option<u32>,
    /// The last commit that changed `UPKEEP.md`, the last pass.
    pub since: Option<String>,
    /// Why the changes cannot be counted: `shallow_clone`, a history that
    /// stops at a graft.
    pub unknown: Option<&'static str>,
}

impl Upkeep {
    /// Whether a pass is due; `None` when none is configured or the
    /// changes cannot be counted.
    #[must_use]
    pub fn due(&self) -> Option<bool> {
        self.every
            .zip(self.changes)
            .map(|(every, changes)| changes >= every)
    }
}

/// What a `status` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The canon and its adopters were read.
    Read {
        /// The canon repository's root, as given.
        dir: PathBuf,
        /// The full commit id read.
        commit: String,
        /// The canon's lint at the commit.
        report: Report,
        /// Each standard at the commit, in directory order.
        standards: Vec<Standard>,
        /// Each declared adopter, in declaration order.
        adopters: Vec<Adopter>,
        /// Whether an upkeep pass is due.
        upkeep: Upkeep,
        /// The canon's unresolved inbox items, or the store's error code
        /// when the inbox could not be read.
        inbox: Result<Unresolved, &'static str>,
    },
}

/// Why `status` could not read the canon. An adopter that cannot be read
/// is an [`Unread`] in the outcome, not an error.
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
    #[error("{}", .0.message_for(*.1))]
    Refused(config::Refusal, u32),
    /// A repository could not be read.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The report destination is inside a standard.
    #[error("{}: report destination is inside a standard directory", .0.display())]
    ReportInsideStandard(PathBuf),
    /// The report destination could not be written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoCanon { .. } => "canon_not_found",
            Self::Refused(refusal, _) => refusal.code(),
            Self::Git(err) => err.code(),
            Self::ReportInsideStandard(_) => "report_inside_standard",
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::NoCanon { .. } => Kind::NotFound,
            Self::Refused(..) => Kind::Refused,
            Self::Git(err) => err.kind(),
            Self::ReportInsideStandard(_) => Kind::Refused,
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `status` app's one translator into the workspace's error type
/// (STD-02 R12): a read failure crosses as the reader's own error, so its
/// typed form stays reachable.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::NoCanon { .. } | Error::Refused(..) | Error::ReportInsideStandard(_) => {
                Self::new(err.kind(), err.code(), err)
            }
            Error::Git(read) => read.into(),
            Error::Worktree(err) => err.into(),
        }
    }
}

/// The `status` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct StatusApp;

impl App for StatusApp {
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
            Command::Read {
                dir,
                rev,
                clones,
                closed_tasks,
                report,
            } => read::read(
                ctx,
                dir,
                rev.as_deref(),
                clones.as_deref(),
                closed_tasks,
                report.as_deref(),
            ),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `status` command through the kit's chokepoint, for the client
/// `origin`. Report writes are audited.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<StatusApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
