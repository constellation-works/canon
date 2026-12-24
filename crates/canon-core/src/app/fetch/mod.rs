//! The `fetch` app: fill or update the mirror of the canon an adopter
//! declares, or of one at a given URL when nothing is declared yet, under
//! `canons/` in the data directory. Audited, since it writes; the one command
//! that updates a mirror (design §5.2). `adopt` fills a missing one through
//! [`fill`]. `sync` also asks the canon's URL, only to confirm the commit it
//! pins is there.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `update.rs`. Reading the declaration lives here
//! too, as the lower app's, so `sync` reads it the same way.

mod update;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::composition::{Ctx, Runtime, State};
use crate::format::adopt::{self, Refusal as AdoptRefusal};
use crate::format::config::{self, Adopt};
use crate::git::mirror::validate_url;
use crate::worktree::{Error as WorktreeError, Worktree};

pub(crate) use update::fill;

/// What the `fetch` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Clone or update the mirror of the canon `canon.toml` at `root`
    /// declares, or of the one at `canon` when it declares none.
    Update {
        /// The adopting repository's root.
        root: PathBuf,
        /// The canon's URL, for a `root` without an `[adopt]` table; beside
        /// one it must be the declared URL.
        canon: Option<String>,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Update { .. } => Some(AuditMeta::new("fetch")),
        }
    }
}

/// What a `fetch` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The mirror was cloned or updated.
    Fetched {
        /// The canon's URL.
        url: String,
        /// The mirror's directory.
        mirror: PathBuf,
        /// Whether this run cloned it.
        cloned: bool,
        /// The commit a sync now vendors by default, when the remote has a
        /// default branch.
        commit: Option<String>,
    },
}

/// Why the declaration cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `canon.toml` is missing or has no `[adopt]` table.
    NotDeclared,
    /// `canon.toml` is not one the format reads.
    Config(config::Refusal),
    /// The `[adopt]` table breaks a rule `canon lint` checks: its first
    /// error's code and message.
    Declaration {
        /// The lint code.
        code: &'static str,
        /// The lint message.
        message: String,
    },
    /// The given URL is not the declared one.
    OtherCanon {
        /// The URL `canon.toml` declares.
        declared: String,
        /// The URL given.
        given: String,
    },
    /// No data directory holds the mirrors.
    NoDataDir,
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotDeclared => AdoptRefusal::NotDeclared.code(),
            Self::Config(refusal) => refusal.code(),
            Self::Declaration { code, .. } => code,
            Self::OtherCanon { .. } => "canon_url_conflict",
            Self::NoDataDir => "no_data_dir",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::NotDeclared => {
                "canon.toml declares no [adopt] table; run canon adopt <STD-nn> --canon-url <url>"
                    .to_owned()
            }
            Self::Config(refusal) => refusal.message_for(config::LATEST),
            Self::Declaration { message, .. } => format!("{message}; run canon lint"),
            Self::OtherCanon { declared, given } => {
                format!("canon.toml declares the canon {declared}, not {given}")
            }
            Self::NoDataDir => "no data directory holds the canon mirrors".to_owned(),
        }
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::NotDeclared => Kind::Refused,
            Self::OtherCanon { .. } => Kind::Usage,
            Self::Config(_) | Self::Declaration { .. } | Self::NoDataDir => Kind::Config,
        }
    }
}

/// Why a `fetch` command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The declaration cannot be read; nothing was fetched.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// `git` failed.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The working tree could not be read.
    #[error(transparent)]
    Worktree(#[from] WorktreeError),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { refusal, .. } => refusal.code(),
            Self::Git(err) => err.code(),
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Git(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `fetch` app's one translator into the workspace's error type
/// (STD-02 R12): a git or working-tree failure crosses as its own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Git(git) => git.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// A declaration as read: the file's text and its `[adopt]` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Declared {
    /// The bytes of `canon.toml`, as read.
    pub(crate) bytes: Vec<u8>,
    /// The table.
    pub(crate) adopt: Adopt,
}

/// The `fetch` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct FetchApp;

impl App for FetchApp {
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
            Command::Update { root, canon } => update::update(ctx, &root, canon),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `fetch` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<FetchApp>(runtime, origin, command)
}

/// Read the declaration in `canon.toml` at the root of `worktree`.
///
/// # Errors
///
/// A [`Refusal`] when there is no `[adopt]` table, the file is not one the
/// format reads, or the table breaks a rule `canon lint` checks; a
/// [`WorktreeError`] when the file cannot be read.
pub(crate) fn declared(worktree: &Worktree) -> Result<Result<Declared, Refusal>, WorktreeError> {
    let bytes = match worktree.read(config::FILE) {
        Ok(bytes) => bytes,
        Err(WorktreeError::NotFound { .. }) => return Ok(Err(Refusal::NotDeclared)),
        Err(err) => return Err(err),
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let invalid = config::Refusal::Invalid("is not valid UTF-8".to_owned());
        return Ok(Err(Refusal::Config(invalid)));
    };
    let parsed = match config::read(text) {
        Ok(parsed) => parsed,
        Err(refusal) => return Ok(Err(Refusal::Config(refusal))),
    };
    let Some(adopt) = parsed.adopt else {
        return Ok(Err(Refusal::NotDeclared));
    };
    if let Some(finding) = adopt::lint(&adopt)
        .into_iter()
        .find(|finding| !finding.warning)
    {
        return Ok(Err(Refusal::Declaration {
            code: finding.code,
            message: finding.message,
        }));
    }
    Ok(Ok(Declared { bytes, adopt }))
}

/// Why a `given` URL cannot stand beside the `declared` one: it names
/// another canon, and a command that read either would mislead the caller.
///
/// # Errors
///
/// [`crate::git::Error`] when either URL may not be shown.
pub(crate) fn conflict(
    declared: &str,
    given: Option<String>,
) -> Result<Option<Refusal>, crate::git::Error> {
    let Some(given) = given.filter(|given| given != declared) else {
        return Ok(None);
    };
    validate_url(&given)?;
    validate_url(declared)?;
    Ok(Some(Refusal::OtherCanon {
        declared: declared.to_owned(),
        given,
    }))
}
