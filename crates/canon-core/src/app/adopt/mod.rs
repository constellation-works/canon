//! The `adopt` app: edit the standards an adopter's `[adopt]` declares in
//! its `canon.toml`, and list the ones its canon offers. A change is audited,
//! since it writes: the declaration, and the canon's mirror when there is
//! none yet. A listing only reads. Neither vendors anything: `sync` does that.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The flows are `declare.rs` and `list.rs`; both read the canon
//! through `canon.rs`, and `rule.rs` decides which ids it offers. The edit
//! itself is `format::adopt::change`, a pure function over the file's text,
//! which also refuses a change that would give the table a lint error.

mod canon;
mod declare;
mod list;
mod rule;

#[cfg(test)]
mod tests;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::{Path, PathBuf};

use crate::app::fetch;
use crate::app::sync::Refusal as CanonRefusal;
use crate::composition::{Ctx, Runtime, State};
use crate::format::adopt::Refusal;

pub use crate::format::adopt::{Change, Finding};

/// What the `adopt` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Add `ids` to, or remove them from, `[adopt] standards` in the
    /// `canon.toml` at `root`.
    Declare {
        /// The repository's root, where `canon.toml` is.
        root: PathBuf,
        /// Whether the ids are added or removed.
        change: Change,
        /// The standard ids, `STD-nn`; all change or none.
        ids: Vec<String>,
        /// The canon's URL, to start an `[adopt]` table when there is none.
        canon: Option<String>,
    },
    /// List the standards of the canon the repository at `root` adopts from.
    List {
        /// The repository's root, where `canon.toml` is.
        root: PathBuf,
        /// The canon's URL, read when `root` declares no `[adopt]` table.
        canon: Option<String>,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Declare { .. } => Some(AuditMeta::new("adopt")),
            Self::List { .. } => None,
        }
    }
}

/// Whether added ids were looked up in the canon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checked {
    /// A removal looks nothing up.
    NotNeeded,
    /// No mirror can hold the declared canon, such as a local path, so the
    /// ids were written unchecked.
    NoMirror,
    /// The canon has every id, at its default commit.
    Offered {
        /// The canon's URL, when this run fetched its first mirror.
        fetched: Option<String>,
    },
}

/// What profile detection found in the repository for a new format 2 table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detected {
    /// The profile keys whose `detect` globs match a file in the repository.
    Matched(Vec<String>),
    /// Walking the repository failed, so matching profile keys could not be
    /// determined.
    Unread {
        /// Why the repository could not be walked.
        reason: String,
    },
}

/// One standard a canon offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    /// `STD-nn`.
    pub id: String,
    /// Its version; `None` when its frontmatter has none the format reads.
    pub version: Option<u32>,
    /// Its title, when its frontmatter has one.
    pub title: Option<String>,
    /// Its status, as its frontmatter spells it, when it has one.
    pub status: Option<String>,
    /// Whether `[adopt] standards` lists it.
    pub declared: bool,
}

/// What an `adopt` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The declaration was rewritten.
    Declared {
        /// The root, as given.
        root: PathBuf,
        /// Whether the ids were added or removed.
        change: Change,
        /// The ids changed, in the order given.
        ids: Vec<String>,
        /// The declared standards afterwards, in their order in the file.
        standards: Vec<String>,
        /// Whether this run created `canon.toml`.
        created: bool,
        /// Whether the ids were looked up in the canon.
        checked: Checked,
        /// The lint warnings the change causes.
        warnings: Vec<Finding>,
        /// For a new format 2 table, what profile detection found in the
        /// repository; `None` for any other change.
        detected: Option<Detected>,
    },
    /// The canon's standards were listed; the repository was not written.
    Listed {
        /// The root, as given.
        root: PathBuf,
        /// The canon's URL.
        url: String,
        /// The canon's name.
        name: String,
        /// The commit read, the mirror's default.
        commit: String,
        /// Each standard the canon offers, in id order.
        standards: Vec<Offered>,
    },
}

/// Why an `adopt` command wrote nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The change is not one the declaration accepts; nothing was written.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// The canon lacks or retired an id to add, or cannot be read.
    #[error(
        "{root}: {message}{fetch}",
        root = root.display(),
        message = refusal.message(),
        fetch = fetched
            .as_ref()
            .map(|url| format!("; this run fetched the canon {url}"))
            .unwrap_or_default()
    )]
    Canon {
        /// The root, as given.
        root: PathBuf,
        /// Why, as `sync` says it.
        refusal: Box<CanonRefusal>,
        /// The canon's URL, when this run fetched its first mirror.
        fetched: Option<String>,
    },
    /// The canon has no mirror, and this command fetches none.
    #[error(
        "{root}: the canon {url} has no mirror yet; run {command}",
        root = root.display(),
        command = fetch_command(root, url)
    )]
    NotFetched {
        /// The root, as given.
        root: PathBuf,
        /// The canon's URL.
        url: String,
    },
    /// The canon's first mirror could not be fetched.
    #[error(transparent)]
    Fetch(#[from] fetch::Error),
    /// The canon's URL is refused, or its mirror could not be read.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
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
            Self::Canon { refusal, .. } => refusal.code(),
            Self::NotFetched { .. } => "canon_not_fetched",
            Self::Fetch(err) => err.code(),
            Self::Git(err) => err.code(),
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => match refusal {
                Refusal::Config(_) | Refusal::Unsupported(_) => Kind::Config,
                Refusal::Invalid(_) | Refusal::NoIds | Refusal::CanonUrlWithRemove => Kind::Usage,
                Refusal::NotDeclared
                | Refusal::Duplicate(_)
                | Refusal::NotAdopted(_)
                | Refusal::Lint(_) => Kind::Refused,
            },
            Self::Canon { refusal, .. } => refusal.kind(),
            Self::NotFetched { .. } => Kind::Refused,
            Self::Fetch(err) => err.kind(),
            Self::Git(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `adopt` app's one translator into the workspace's error type
/// (STD-02 R12): a fetch, git or working-tree failure crosses as its own
/// error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Fetch(fetch) => fetch.into(),
            Error::Git(git) => git.into(),
            Error::Worktree(write) => write.into(),
            Error::Refused { .. } | Error::Canon { .. } | Error::NotFetched { .. } => {
                Self::new(err.kind(), err.code(), err)
            }
        }
    }
}

/// The `adopt` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct AdoptApp;

impl App for AdoptApp {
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
            Command::Declare {
                root,
                change,
                ids,
                canon,
            } => declare::declare(ctx, root, change, ids, canon.as_deref()),
            Command::List { root, canon } => list::list(ctx, root, canon),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `adopt` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<AdoptApp>(runtime, origin, command)
}

/// The command that mirrors the canon at `url` for the repository at `root`,
/// to run where this one ran.
fn fetch_command(root: &Path, url: &str) -> String {
    let mut command = format!("canon fetch --canon-url {}", shell_quoted(url));
    if root != Path::new(".") {
        let root = root.display().to_string();
        command.push_str(" --dir ");
        command.push_str(&shell_quoted(&root));
    }
    command
}

/// `value` as one word of a shell command a reader can paste, whatever a
/// declaration put in it.
fn shell_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
