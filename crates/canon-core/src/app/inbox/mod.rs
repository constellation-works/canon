//! The `inbox` app: file, list, show, draft and resolve inbox items, and
//! write an item's drafted change (docs/design/canon/2_design.md §7).
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. Each command is one flow file: `file.rs` (`canon gap`), `read.rs`
//! (list and show), `draft.rs`, `resolve.rs` and `write.rs`
//! (`canon amend --item`, through the amend app); the rules they share are
//! the pure `rule.rs`. Items live in the store's inbox record; a stored row
//! the contract refuses is a bad record, listed beside the valid items and
//! refused by every command that names it (`item_bad`).

mod draft;

mod file;

mod read;

mod resolve;

mod rule;

mod write;

pub use rule::{Filter, NewItem, Oldest, Resolution, Unresolved};

use crate::app::amend::{Amended, Input};
use crate::composition::{Ctx, Runtime, State};
use canon_store::BadRecord;
use canon_store::contract::{Item, ItemId, StateName};
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

/// What the `inbox` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// File an item, assigning the next id (`canon gap`).
    File(NewItem),
    /// List the items a filter selects.
    List(Filter),
    /// Show one item.
    Show(ItemId),
    /// Attach a change to an open or drafted item, after the amend app's
    /// checks of its shape.
    Draft {
        /// The item.
        id: ItemId,
        /// The change.
        input: Input,
    },
    /// Record an item's outcome.
    Resolve {
        /// The item.
        id: ItemId,
        /// The outcome.
        resolution: Resolution,
    },
    /// Write a drafted item's change into the canon whose root is `dir`,
    /// through the amend app (`canon amend --item`). The item's state does
    /// not change: `resolve --applied` records the change once it lands.
    Write {
        /// The item.
        id: ItemId,
        /// The canon's root.
        dir: PathBuf,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::File(_) => Some(AuditMeta::new("gap")),
            Self::Draft { .. } => Some(AuditMeta::new("inbox draft")),
            Self::Resolve { .. } => Some(AuditMeta::new("inbox resolve")),
            Self::Write { .. } => Some(AuditMeta::new("amend")),
            Self::List(_) | Self::Show(_) => None,
        }
    }
}

/// What an `inbox` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The item filed, drafted or resolved, and the store it is in.
    Changed {
        /// The item as stored.
        item: Item,
        /// The database, so a surface can name where it went (STD-01 R30).
        path: PathBuf,
    },
    /// The items a listing selected.
    Listed(Listed),
    /// One item.
    Shown(Item),
    /// A drafted change written into the canon's working tree.
    Written {
        /// The item whose change it was.
        id: ItemId,
        /// What the amend app wrote.
        amended: Amended,
    },
}

impl Outcome {
    /// The id of the item the command acted on, for the audit log.
    /// Exhaustive (STD-02 R27).
    fn target(&self) -> Option<String> {
        match self {
            Self::Changed { item, .. } | Self::Shown(item) => Some(item.id.to_string()),
            // As plain `amend`: the standard written. The kit's audit line
            // has no detail field, so the item is in the command's notice.
            Self::Written { amended, .. } => Some(amended.standard.clone()),
            Self::Listed(_) => None,
        }
    }
}

/// The items a listing selected, with every bad row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The items, lowest id first.
    pub items: Vec<Item>,
    /// Stored rows isolated as bad (STD-02 R32), whatever the filter.
    pub bad: Vec<BadRecord>,
    /// The canon the listing was limited to, if any.
    pub canon: Option<String>,
    /// The database read, so a surface can say what was searched
    /// (STD-01 R16).
    pub path: PathBuf,
}

/// Why an `inbox` command changed nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// An input was refused before anything was read or written.
    #[error("{0}")]
    Invalid(String),
    /// No canon was named and none could be read from the directory.
    #[error(
        "{}: no canon.toml with [canon] or [adopt] and its canon.lock; name the canon with --canon",
        dir.display()
    )]
    CanonUnknown {
        /// The directory read.
        dir: PathBuf,
    },
    /// No item has this id. The message names the store searched, so a
    /// mis-resolved data directory is visible (STD-02 R26).
    #[error("no inbox item {id} in {}", path.display())]
    NotFound {
        /// The id looked up.
        id: ItemId,
        /// The database searched.
        path: PathBuf,
    },
    /// The item's stored row is refused by the contract.
    #[error("{0}; repair or remove the row before acting on it")]
    Bad(BadRecord),
    /// The item is in an end state: nothing changes it again.
    #[error("inbox item {id} is {state}; an applied, rejected or covered item does not change")]
    Closed {
        /// The item.
        id: ItemId,
        /// Its end state.
        state: StateName,
    },
    /// The command needs a drafted change and the item has none.
    #[error("inbox item {id} has no drafted change; attach one with canon inbox draft {id}")]
    NotDrafted {
        /// The item.
        id: ItemId,
    },
    /// `amend --item` named a canon other than the one the item is for.
    #[error(
        "inbox item {id} is for canon {item}, and {} holds canon {dir}; run amend --item in canon {item}'s root",
        path.display()
    )]
    OtherCanon {
        /// The item.
        id: ItemId,
        /// The canon it is for.
        item: String,
        /// The canon the directory holds.
        dir: String,
        /// The directory.
        path: PathBuf,
    },
    /// A correction's draft carries its quote, which never leaves the local
    /// store for a canon file.
    #[error(
        "inbox item {id}'s draft carries the correction's quote in its {field} field; the quote stays in the local store: restate the rule in your own words and draft again"
    )]
    QuoteInDraft {
        /// The item.
        id: ItemId,
        /// The draft's top-level field that holds it.
        field: String,
    },
    /// The directory's `canon.toml` or `canon.lock` does not parse: the
    /// code is the one `lint` gives it (`config_invalid`,
    /// `format_unsupported`) or `lock_invalid`.
    #[error("{message}")]
    Declaration {
        /// The stable code.
        code: &'static str,
        /// One line saying why.
        message: String,
    },
    /// The store already holds the largest possible id.
    #[error(
        "{} cannot allocate another item id: the maximum ({}) is in use",
        path.display(),
        ItemId::MAX
    )]
    IdExhausted {
        /// The database.
        path: PathBuf,
    },
    /// The amend app refused the change, or failed writing it.
    #[error(transparent)]
    Amend(#[from] crate::app::amend::Error),
    /// The directory's `canon.toml` or lock could not be read.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// The store refused or failed, already in the workspace's error type.
    #[error(transparent)]
    Store(#[from] cw_base::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid_input",
            Self::CanonUnknown { .. } => "canon_unknown",
            Self::NotFound { .. } => "item_not_found",
            Self::Bad(_) => "item_bad",
            Self::Closed { .. } => "item_closed",
            Self::NotDrafted { .. } => "item_not_drafted",
            Self::OtherCanon { .. } => "item_other_canon",
            Self::QuoteInDraft { .. } => "item_quote_in_draft",
            Self::Declaration { code, .. } => code,
            Self::IdExhausted { .. } => "item_id_exhausted",
            Self::Amend(err) => err.code(),
            Self::Worktree(err) => err.code(),
            Self::Store(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Invalid(_) => Kind::Usage,
            Self::CanonUnknown { .. } | Self::NotFound { .. } => Kind::NotFound,
            Self::Bad(_) => Kind::Corrupt,
            Self::Closed { .. }
            | Self::NotDrafted { .. }
            | Self::OtherCanon { .. }
            | Self::QuoteInDraft { .. }
            | Self::IdExhausted { .. } => Kind::Refused,
            Self::Declaration { code, .. } => match *code {
                "format_unsupported" => Kind::Incompatible,
                _ => Kind::Config,
            },
            Self::Amend(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
            Self::Store(err) => err.kind(),
        }
    }
}

/// The `inbox` app's one translator into the workspace's error type
/// (STD-02 R12): a store, amend or working-tree failure crosses as its own.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Store(store) => store,
            Error::Amend(amend) => amend.into(),
            Error::Worktree(read) => read.into(),
            err @ (Error::Invalid(_)
            | Error::CanonUnknown { .. }
            | Error::NotFound { .. }
            | Error::Bad(_)
            | Error::Closed { .. }
            | Error::NotDrafted { .. }
            | Error::OtherCanon { .. }
            | Error::QuoteInDraft { .. }
            | Error::Declaration { .. }
            | Error::IdExhausted { .. }) => {
                let kind = err.kind();
                let code = err.code();
                Self::new(kind, code, err)
            }
        }
    }
}

/// The `inbox` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct InboxApp;

impl App for InboxApp {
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
            Command::File(new) => file::file(ctx, new),
            Command::List(filter) => list(ctx, &filter).map(Outcome::Listed),
            Command::Show(id) => read::show(ctx, id),
            Command::Draft { id, input } => draft::draft(ctx, id, &input),
            Command::Resolve { id, resolution } => resolve::resolve(ctx, id, resolution),
            Command::Write { id, dir } => write::write(ctx, id, dir),
        }
    }

    fn target(outcome: &Outcome) -> Option<String> {
        outcome.target()
    }
}

/// The items `filter` selects, read inside another app's run (upkeep's):
/// the same read `canon inbox list` makes, with no audit record of its own.
///
/// It fails closed: a store or a declaration it cannot read is an error,
/// where `canon status` fails open and reports the inbox's code beside the
/// rest of its reading. A caller that must not fail on the inbox decides
/// that itself.
///
/// # Errors
///
/// As `canon inbox list`: the directory's `canon.toml` or lock, or the
/// store, cannot be read.
pub(crate) fn list(ctx: &Ctx<'_>, filter: &Filter) -> Result<Listed, Error> {
    read::list(ctx, filter)
}

/// The unresolved items of `canon` in the store, by kind, with the oldest:
/// what `canon status` reports. A store that does not exist reads as none.
///
/// # Errors
///
/// The store's error when it cannot be read.
pub fn unresolved(state: &State, canon: &str) -> Result<Unresolved, cw_base::Error> {
    let snapshot = state.store().read()?;
    Ok(rule::unresolved(snapshot.inbox().all()?, canon))
}

/// `at` as RFC 3339 in UTC, as the store keeps it and every surface shows
/// it.
#[must_use]
pub fn timestamp(at: time::OffsetDateTime) -> String {
    at.to_offset(time::UtcOffset::UTC)
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| at.unix_timestamp().to_string())
}

/// Run one `inbox` command through the kit's chokepoint, for the client
/// `origin`. A mutating command's audit record starts before it runs and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<InboxApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
