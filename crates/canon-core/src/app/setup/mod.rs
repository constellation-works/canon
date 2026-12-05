//! The `setup` app: install the skill and plugin files the binary embeds
//! for Claude Code, Codex or Antigravity, at user scope, keeping a receipt in
//! the store, or remove what it installed. Audited, since it writes.
//!
//! It writes only the files it ships and never edits another program's
//! configuration: the MCP entry for Claude Code and Codex is a command the
//! outcome gives, and Antigravity's ships in its plugin directory. A file
//! someone changed since setup wrote it is preserved. It is not an MCP
//! tool: a client would choose what its own harness loads (4_decisions.md,
//! "The MCP surface").

mod flow;

mod payload;

mod provider;

mod rule;

pub use provider::{CLAUDE_CONFIG_DIR, CODEX_HOME, VARS};

use crate::composition::{Ctx, Runtime, State};
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

/// A provider setup installs for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Provider {
    /// Claude Code.
    Claude,
    /// Codex.
    Codex,
    /// Antigravity.
    Antigravity,
}

impl Provider {
    /// Every provider, in the order setup reports them.
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Antigravity];

    /// The name the command line and the receipt use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }

    /// The provider's own name, for messages.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
        }
    }
}

/// What the `setup` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Install for `providers`, or for each provider whose home exists when
    /// the list is empty.
    Install {
        /// The providers named, if any.
        providers: Vec<Provider>,
    },
    /// Remove what setup installed for `providers`, or for every provider
    /// the receipt names when the list is empty.
    Remove {
        /// The providers named, if any.
        providers: Vec<Provider>,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Install { .. } => Some(AuditMeta::new("setup")),
            Self::Remove { .. } => Some(AuditMeta::new("setup remove")),
        }
    }
}

/// What a `setup` command did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Whether it installed or removed.
    pub action: Action,
    /// One report per provider considered, in [`Provider::ALL`] order.
    pub providers: Vec<ProviderReport>,
    /// What is left for the user to do, one command or step per entry.
    pub next: Vec<String>,
}

/// Which way a `setup` command went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// `canon setup`.
    Install,
    /// `canon setup --remove`.
    Remove,
}

/// What setup did for one provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderReport {
    /// The provider.
    pub provider: Provider,
    /// The directory its files are under.
    pub root: PathBuf,
    /// Whether it was installed, removed or skipped.
    pub state: ProviderState,
    /// Why it was skipped.
    pub reason: Option<String>,
    /// Each file, in the order handled.
    pub files: Vec<FileReport>,
}

/// What became of a provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderState {
    /// Its files are installed.
    Installed,
    /// Setup's files were removed.
    Removed,
    /// Left alone, for the report's reason.
    Skipped,
}

/// What became of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileReport {
    /// The file, relative to the provider's root.
    pub path: String,
    /// What setup did.
    pub status: FileStatus,
    /// Why it was preserved.
    pub reason: Option<String>,
}

/// What setup did with one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    /// Written; nothing was there.
    Created,
    /// Already what ships.
    Unchanged,
    /// Replaced; it held what setup wrote last.
    Updated,
    /// Deleted; it held what setup wrote.
    Removed,
    /// Already gone.
    Absent,
    /// Left as it is, for the report's reason.
    Preserved,
}

impl FileStatus {
    /// The status as the payload names it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Unchanged => "unchanged",
            Self::Updated => "updated",
            Self::Removed => "removed",
            Self::Absent => "absent",
            Self::Preserved => "preserved",
        }
    }
}

/// Why a `setup` command changed nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No provider's home exists, and none was named.
    #[error("no provider found: none of Claude Code, Codex or Antigravity has its directory here")]
    NoProvider,
    /// Every provider that could install was refused.
    #[error("no provider can install: {0}")]
    Conflict(String),
    /// Another `setup` holds the receipt.
    #[error("another canon setup is running; run it again when it finishes")]
    Busy,
    /// A provider's files could not be read or written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// The store could not be read or written.
    #[error(transparent)]
    Store(#[from] cw_base::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoProvider => "no_provider",
            Self::Conflict(_) => "setup_conflict",
            Self::Busy => "concurrent_edit",
            Self::Worktree(err) => err.code(),
            Self::Store(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::NoProvider | Self::Conflict(_) | Self::Busy => Kind::Refused,
            Self::Worktree(err) => err.kind(),
            Self::Store(err) => err.kind(),
        }
    }
}

/// The `setup` app's one translator into the workspace's error type
/// (STD-02 R12).
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Worktree(write) => write.into(),
            Error::Store(store) => store,
            Error::NoProvider | Error::Conflict(_) | Error::Busy => {
                Self::new(err.kind(), err.code(), err)
            }
        }
    }
}

/// The `setup` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct SetupApp;

impl App for SetupApp {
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
            Command::Install { providers } => flow::install(ctx, &providers),
            Command::Remove { providers } => flow::remove(ctx, &providers),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `setup` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<SetupApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
