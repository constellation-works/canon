//! The `check` app: run the adopter's `<path>/check.sh` and report each
//! pin's distance from the canon when the canon is reachable (design §5.3).
//! Not audited: it writes nothing. The script it runs is the file in the
//! adopter's working tree, expected to be the copy a sync generated; the
//! launcher does not verify that. It only refuses a path that leaves the
//! root or crosses a link, then runs whatever is there, so the caller must
//! trust that script and the checkout. The integrity checks happen inside
//! the script before it runs any canon check.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `run.rs`. Reading the canon is the `sync` app's
//! (the lower app); running the script is the core's `script` module.

mod run;

pub(crate) use run::execute;

use crate::app::fetch::Refusal as Declaration;
use crate::app::sync::Refusal as CanonRefusal;
use crate::composition::{Ctx, Runtime, State};
use crate::format::vendor::distance::Distance;
use crate::format::vendor::lock::Unreadable;
use crate::script::Ended;
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

/// What the `check` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Run the `check.sh` that `canon.toml` at `root` places.
    Run {
        /// The adopting repository's root.
        root: PathBuf,
        /// The canon commit to measure the pins against; `None` for the
        /// mirror's `origin/HEAD`, or the local clone's `HEAD`.
        to: Option<String>,
        /// A local clone of the canon to read instead of the mirror.
        canon: Option<PathBuf>,
    },
}

impl Command {
    /// What the audit log records: nothing, as a check writes nothing.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Run { .. } => None,
        }
    }
}

/// One pin, measured against the canon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// The version `canon.lock` pins.
    pub pinned: u32,
    /// The version at the canon commit, when it has the standard.
    pub current: Option<u32>,
    /// How far apart they are.
    pub distance: Distance,
}

/// The canon commit the pins were measured against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canon {
    /// The canon's URL, as declared.
    pub url: String,
    /// The full commit id.
    pub commit: String,
}

/// What a `check` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `check.sh` ran. Whether it passed is its exit, which the surface
    /// turns into the command's.
    Checked {
        /// The root, as given.
        root: PathBuf,
        /// The vendored directory, relative to the root.
        path: String,
        /// How the script ended.
        ended: Ended,
        /// What it printed, stdout and stderr merged, one entry per line.
        lines: Vec<String>,
        /// It printed past the output cap.
        truncated: bool,
        /// Its output may be missing a tail: a pipe was still held open.
        incomplete: bool,
        /// Something it started may have outlived it.
        unswept: bool,
        /// The canon commit measured against; `None` when no canon is
        /// reachable.
        canon: Option<Canon>,
        /// Each pin in `canon.lock`, measured; empty without a canon or readable pins.
        standards: Vec<Standard>,
        /// Why the pins could not be measured, when the lock could not be
        /// read or an implicitly selected canon was unreachable.
        unreachable: Option<String>,
    },
}

/// Why a check did not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The declaration cannot be read.
    Declaration(Declaration),
    /// The vendored directory has no `check.sh`.
    NotSynced {
        /// The vendored directory.
        path: String,
    },
    /// The vendored `canon.lock` names a format this tool does not read;
    /// nothing was run or measured.
    LockFormat(i64),
    /// The generated list belongs to another profile or decline list.
    ChecksStale,
    /// The pins changed while the canon was being measured.
    Changed,
    /// A write replaced part of the vendor generation while `check.sh`
    /// ran, so its result may describe two generations; it is not reported.
    Superseded {
        /// The first path, in order, found changed.
        path: String,
    },
    /// A canon commit was asked for and the canon has no mirror.
    NotFetched {
        /// The canon's URL.
        url: String,
    },
    /// The canon at the commit cannot be read.
    Canon(CanonRefusal),
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Declaration(refusal) => refusal.code(),
            Self::NotSynced { .. } => "check_cannot_run",
            Self::ChecksStale => "checks_stale",
            Self::LockFormat(_) => "format_unsupported",
            Self::Changed | Self::Superseded { .. } => "concurrent_edit",
            Self::NotFetched { .. } => "canon_not_fetched",
            Self::Canon(refusal) => refusal.code(),
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Declaration(refusal) => refusal.message(),
            Self::NotSynced { path } => {
                format!("{path}/check.sh does not exist; run canon sync first")
            }
            Self::ChecksStale => {
                "check.sh was generated for another profile or decline list; run canon sync".into()
            }
            Self::LockFormat(found) => Unreadable::FormatUnsupported(*found).message(),
            Self::Changed => {
                "the vendored pins changed during check; run canon check again".to_owned()
            }
            Self::Superseded { path } => format!(
                "{path} changed while check.sh ran, so its result may mix two vendor \
                 generations and is not reported; run canon check again"
            ),
            Self::NotFetched { url } => {
                format!("the canon {url} has no mirror yet; run canon fetch, or pass --canon <dir>")
            }
            Self::Canon(refusal) => refusal.message(),
        }
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Declaration(refusal) => refusal.kind(),
            Self::NotSynced { .. } => Kind::Usage,
            Self::LockFormat(_) | Self::ChecksStale => Kind::Refused,
            Self::Changed | Self::Superseded { .. } => Kind::Busy,
            Self::NotFetched { .. } => Kind::NotFound,
            Self::Canon(refusal) => refusal.kind(),
        }
    }
}

/// Why a `check` command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The check is refused: nothing ran, or, for
    /// [`Refusal::Superseded`], the script ran across a write and its result
    /// is withheld.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// Reading the canon from git failed.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The working tree could not be read.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// `check.sh` could not be started.
    #[error(transparent)]
    Script(#[from] crate::script::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { refusal, .. } => refusal.code(),
            Self::Git(err) => err.code(),
            Self::Worktree(err) => err.code(),
            Self::Script(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Git(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
            Self::Script(err) => err.kind(),
        }
    }
}

/// The `check` app's one translator into the workspace's error type
/// (STD-02 R12): a git, working-tree or script failure crosses as its own
/// error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Git(git) => git.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Script(script) => script.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `check` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct CheckApp;

impl App for CheckApp {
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
            Command::Run { root, to, canon } => {
                run::check(ctx, &root, to.as_deref(), canon.as_deref())
            }
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `check` command through the kit's chokepoint, for the client
/// `origin`.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<CheckApp>(runtime, origin, command)
}
