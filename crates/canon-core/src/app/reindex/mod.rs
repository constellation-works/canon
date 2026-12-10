//! The `reindex` app: rewrite the generated `INDEX.md` of a format 2 canon's
//! standards from their current rules (a format 1 canon has none), without
//! an amend, a version bump or a changelog entry. Audited, since it writes;
//! it never commits.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The flow is `write.rs`. The app opens the canon through the
//! `amend` app's reader, so it takes the same per-canon lock, refuses with
//! the same errors and writes through the same guarded, restoring write.

mod write;

use crate::app::amend;
use crate::composition::{Ctx, Runtime, State};
use cw_app::{App, AuditMeta, Finished, Origin};
use std::path::PathBuf;

/// The one error type of the app: the `amend` app's, which opens the canon.
pub type Error = amend::Error;

/// What the `reindex` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Rewrite the `INDEX.md` of one standard, or of every standard when
    /// `standard` is `None`, in the canon whose `canon.toml` is in `dir`.
    Write {
        /// The canon's root, a git checkout.
        dir: PathBuf,
        /// `STD-nn`, or `None` for every standard.
        standard: Option<String>,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Write { .. } => Some(AuditMeta::new("reindex")),
        }
    }
}

/// What a `reindex` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The indexes were read and every stale one was rewritten; nothing was
    /// committed.
    Reindexed {
        /// The canon's root, as given.
        dir: PathBuf,
        /// Each standard looked at, in id order.
        standards: Vec<Standard>,
        /// Every file written, relative to the root, in the order written.
        files: Vec<String>,
    },
}

/// What happened to one standard's `INDEX.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The file was missing, did not open with the generator line, was
    /// written by an older generator, or differed from a fresh generation,
    /// and was written.
    Written,
    /// The file already said what a fresh generation says.
    Current,
    /// The file was written by a newer generator number, which this tool
    /// does not compare, so it was left as it was.
    Left,
    /// The canon is format 1, which has no generated `INDEX.md`.
    None,
}

impl Status {
    /// The stable token in output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Current => "current",
            Self::Left => "left",
            Self::None => "none",
        }
    }
}

/// One standard looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// Its directory, beneath the standards directory.
    pub directory: String,
    /// What happened to its `INDEX.md`.
    pub status: Status,
}

/// The `reindex` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct ReindexApp;

impl App for ReindexApp {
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
            Command::Write { dir, standard } => write::write(ctx, dir, standard.as_deref()),
        }
    }

    fn target(outcome: &Outcome) -> Option<String> {
        match outcome {
            Outcome::Reindexed { standards, .. } => match standards.as_slice() {
                [only] => Some(only.id.clone()),
                _ => None,
            },
        }
    }
}

/// Run one `reindex` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<ReindexApp>(runtime, origin, command)
}
