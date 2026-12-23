//! The `amend` app: write one change across a standard's files in a canon's
//! working tree (docs/design/0-canon/2_design.md §4). Audited, since it
//! writes; it never commits.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The change and the checks of its shape are `change.rs` and
//! `shape.rs`; reading the canon, its version at `HEAD`, the lock and the
//! guarded writes are `canon.rs`; the flows are `edit.rs` (add, change,
//! retire, merge, editorial) and `create.rs`, and for a format 2 canon,
//! each over the in-memory `draft.rs`: `convert.rs`, `relocation.rs` (place,
//! transfer, split), `subgroup.rs` (subgroup, status), `own.rs` (a
//! standard's own principles), `principle.rs` (the canon principles),
//! `retire.rs` (retire-standard) and `renumber.rs`. The prose writers are
//! the pure `text/`, and `rules.toml` is written through `format::index`.

mod canon;
mod change;
mod convert;
mod create;
mod draft;
mod edit;
mod own;
mod principle;
mod relocation;
mod renumber;
mod retire;
mod seed;
mod shape;
mod subgroup;
mod text;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::{Path, PathBuf};

use crate::composition::{Ctx, Runtime, State};
use crate::format::foresight::FILE as FORESIGHT;
use crate::format::lint::Problem;
use crate::worktree::Worktree;

pub(crate) use canon::open as open_canon;
pub use change::Op;

/// What the `amend` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Write `change` into the canon whose `canon.toml` is in `dir`, the
    /// root of its git checkout.
    Apply {
        /// The canon's root.
        dir: PathBuf,
        /// The change.
        input: Input,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Apply { .. } => Some(AuditMeta::new("amend")),
        }
    }
}

/// Where the change comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// A JSON file.
    File(PathBuf),
    /// JSON already read, from standard input or a tool's argument.
    Json(Vec<u8>),
}

/// What an `amend` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The change was written; nothing was committed.
    Amended(Amended),
}

/// A change written to the working tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Amended {
    /// The canon's root, as given.
    pub dir: PathBuf,
    /// The standard, `STD-nn`.
    pub standard: String,
    /// What was done.
    pub op: Op,
    /// The rules the change wrote: the one rule of a rule op, every rule of
    /// a `create`, none for an editorial change of `binds` alone.
    pub rules: Vec<String>,
    /// The standard's directory, relative to the root.
    pub directory: String,
    /// The version at `HEAD`; `0` for a standard not committed yet.
    pub from_version: u32,
    /// The version the working tree now holds.
    pub to_version: u32,
    /// Whether the change joined a version the working tree already held
    /// uncommitted.
    pub pending: bool,
    /// Every file written, relative to the root, in file order.
    pub files: Vec<String>,
    /// Warnings the change was still written with.
    pub warnings: Vec<Warning>,
    /// What is owed once the change is reviewed.
    pub follow_up: Vec<String>,
    /// The other standards the change wrote, for an op that touches more
    /// than one.
    pub others: Vec<Other>,
}

/// A further standard a change wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    /// The standard, `STD-nn`.
    pub standard: String,
    /// Its directory, relative to the root.
    pub directory: String,
    /// Its version at `HEAD`.
    pub from_version: u32,
    /// The version the working tree now holds.
    pub to_version: u32,
}

/// A warning the change was written with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Warning {
    /// The standard has more live rules than its `[canon.budget]` line.
    OverBudget {
        /// Its live rules after the change.
        live: usize,
        /// Its line.
        line: u32,
    },
}

impl Warning {
    /// The stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::OverBudget { .. } => "over_budget",
        }
    }
}

/// Why an `amend` command wrote nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The change is refused; `code` says why (docs/reference.md lists them).
    #[error("{message}")]
    Refused {
        /// The stable code.
        code: &'static str,
        /// One line saying why.
        message: String,
    },
    /// The amended standard would not pass `lint`. A surface reads the
    /// problems back from the error to show them.
    #[error("{} would fail the canon lint, so nothing was written: {first}", unclean(.standard))]
    Unclean {
        /// `STD-nn`, or `foresight.toml`.
        standard: String,
        /// The first problem's message.
        first: String,
        /// Every error the lint found in the standard.
        problems: Vec<Problem>,
    },
    /// An inbox draft names a different canon from the loaded declaration.
    #[error("expected canon {expected}, found {actual}")]
    CanonMismatch {
        /// The canon named by the draft.
        expected: String,
        /// The canon in the loaded declaration.
        actual: String,
    },
    /// `dir` holds no `canon.toml`.
    #[error("{dir}: no canon.toml; amend writes into a canon's root", dir = dir.display())]
    NoConfig {
        /// The directory as given.
        dir: PathBuf,
    },
    /// The working tree could not be read or written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// `HEAD` could not be read.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The data directory's lock could not be taken.
    #[error(transparent)]
    Store(cw_base::Error),
    /// A write failed and putting back what this run wrote also failed:
    /// unlike every other failure, the tree may hold some of this run's
    /// bytes, at the paths in `remaining`.
    #[error(
        "amend failed while writing ({write}); restoring failed: {cleanup:?}; may differ: {remaining:?}"
    )]
    Rollback {
        /// The write failure that started the restore.
        write: crate::worktree::Error,
        /// Every failure while restoring.
        cleanup: Vec<crate::worktree::Error>,
        /// Paths that may hold this run's bytes, relative to the root.
        remaining: Vec<String>,
    },
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { code, .. } => code,
            Self::Unclean { .. } => "canon_invalid",
            Self::NoConfig { .. } => "canon_not_found",
            Self::CanonMismatch { .. } => "item_other_canon",
            Self::Worktree(err) => err.code(),
            Self::Rollback { .. } => "rollback_failed",
            Self::Git(err) => err.code(),
            Self::Store(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { code, .. } => match *code {
                "invalid_input" => Kind::Usage,
                "unknown_standard" | "unknown_rule" | "unknown_cluster" | "source_not_found"
                | "unknown_subgroup" | "unknown_principle" => Kind::NotFound,
                "concurrent_edit" => Kind::Busy,
                "format_unsupported" => Kind::Incompatible,
                _ => Kind::Refused,
            },
            Self::Unclean { .. } => Kind::Refused,
            Self::NoConfig { .. } => Kind::NotFound,
            Self::CanonMismatch { .. } => Kind::Refused,
            Self::Worktree(err) => err.kind(),
            Self::Rollback { .. } => Kind::Io,
            Self::Git(err) => err.kind(),
            Self::Store(err) => err.kind(),
        }
    }
}

/// The `amend` app's one translator into the workspace's error type
/// (STD-02 R12): a read or write failure crosses as its reader's own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Worktree(read) => read.into(),
            Error::Git(read) => read.into(),
            Error::Store(store) => store,
            err @ (Error::Refused { .. }
            | Error::Unclean { .. }
            | Error::NoConfig { .. }
            | Error::CanonMismatch { .. }
            | Error::Rollback { .. }) => {
                let kind = err.kind();
                let code = err.code();
                Self::new(kind, code, err)
            }
        }
    }
}

/// The `amend` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct AmendApp;

impl App for AmendApp {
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
            Command::Apply { dir, input } => Ok(Outcome::Amended(apply(ctx, dir, &input, None)?)),
        }
    }

    fn target(outcome: &Outcome) -> Option<String> {
        match outcome {
            Outcome::Amended(amended) => Some(amended.standard.clone()),
        }
    }
}

/// What [`Error::Unclean`] says would fail: the amended standard, or
/// `foresight.toml`, which `amend` does not write.
fn unclean(standard: &str) -> String {
    if standard == FORESIGHT {
        standard.to_owned()
    } else {
        format!("the amended {standard}")
    }
}

/// Read `input` and write the change into the canon whose root is `dir`:
/// the whole of an `amend`, for the inbox app's `amend --item`, which
/// audits it as `amend` itself.
pub(crate) fn apply(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    input: &Input,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let change = change::read(input)?;
    let op = change.op()?;
    shape::of(&change, op)?;
    let owns_principle = change.principle.is_some();
    match (op, &change.from) {
        (Op::Create, Some(from)) => seed::seed(ctx, dir, &change, from, expected),
        (Op::Create, None) => create::create(ctx, dir, &change, expected),
        (Op::Add | Op::Change | Op::Retire, _) if owns_principle => {
            own::principle(ctx, dir, op, &change, expected)
        }
        (Op::Add | Op::Change | Op::Retire | Op::Merge | Op::Editorial, _) => {
            edit::edit(ctx, dir, op, &change, expected)
        }
        (Op::Convert, _) => convert::convert(ctx, dir, &change, expected),
        (Op::Place, _) => relocation::place(ctx, dir, &change, expected),
        (Op::Transfer, _) => relocation::transfer(ctx, dir, &change, expected),
        (Op::Split, _) => relocation::split(ctx, dir, &change, expected),
        (Op::Subgroup, _) => subgroup::create(ctx, dir, &change, expected),
        (Op::Status, _) => subgroup::status(ctx, dir, &change, expected),
        (Op::Principle, _) => principle::amend(ctx, dir, &change, expected),
        (Op::Renumber, _) => renumber::renumber(ctx, dir, &change, expected),
        (Op::RetireStandard, _) => retire::retire(ctx, dir, &change, expected),
    }
}

/// Read `input` and run the checks a change passes before any canon is
/// read: it parses as amend's fields, names one op, and has that op's
/// shape. Returns the change as the JSON it was given, for the inbox to
/// keep as a draft.
///
/// # Errors
///
/// `invalid_input` when the change fails a check; the working tree's error
/// when its file cannot be read.
pub(crate) fn checked(input: &Input) -> Result<serde_json::Value, Error> {
    let bytes = change::bytes(input)?;
    let change = change::parse(&bytes)?;
    let op = change.op()?;
    shape::of(&change, op)?;
    change::value(&bytes)
}

/// The name of the lock an amend of the canon in `dir` holds in the data
/// directory while it reads and writes; a second amend of the same canon
/// meanwhile is refused as `concurrent_edit` and writes nothing.
///
/// # Errors
///
/// The working tree's error when `dir` cannot be resolved.
pub fn lock_name(dir: &Path) -> Result<String, Error> {
    canon::lock_name(&Worktree::new(dir.to_path_buf()))
}

/// Run one `amend` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<AmendApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
