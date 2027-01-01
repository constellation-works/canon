//! The `inbox` app: file, list, show, draft and resolve inbox items, and
//! write an item's drafted change (docs/design/0-canon/2_design.md §7).
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. Each command is one flow file: `file.rs` (`canon gap`), `read.rs`
//! (list and show), `draft.rs`, `resolve.rs` and `write.rs`
//! (`canon amend --item`, through the amend app); the rules they share are
//! the pure `rule.rs`. Items live in the store's inbox record; a stored row
//! the contract refuses is a bad record, listed beside the valid items and
//! refused by every command that names it (`item_bad`).

mod backend;
mod draft;
mod file;
mod host;
mod import;
mod read;
mod redact;
mod relay;
mod resolve;
mod rule;
mod scribe;
mod write;

use canon_store::BadRecord;
use canon_store::contract::{Item, ItemId, StateName};
use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::app::amend;
use crate::app::amend::{Amended, Input};
use crate::composition::{Ctx, Runtime, State};
use crate::script::Call;

pub use backend::BackendError;
pub use import::Scribe;
pub use relay::RelayError;
pub use rule::{Filter, NewItem, Oldest, Resolution, Unresolved};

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
    /// File each new scribe `standard` entry once, as a correction for the
    /// canon `canon` names or `dir` holds, and note its pickup.
    Import {
        /// Where the entries come from.
        from: Scribe,
        /// The canon, by name; `None` reads it from `dir`.
        canon: Option<String>,
        /// Where the canon's name is read from when `canon` is `None`.
        dir: PathBuf,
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
            Self::Import { .. } => Some(AuditMeta::new("inbox import")),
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
    /// What an import filed, found filed already and skipped.
    Imported(Imported),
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
            Self::Imported(imported) => Some(imported.canon.clone()),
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
    /// With a command backend configured, the unresolved items the built-in
    /// store still holds, which the backend never sees.
    pub shadowed: usize,
}

/// What `canon inbox import` did, entry by entry, in scribe's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    /// The canon the items were filed for.
    pub canon: String,
    /// The entries filed now.
    pub filed: Vec<Filed>,
    /// The entries an item already holds the source of, filed by an earlier
    /// run. Each one's pickup is attempted now: it is noted on the entry, or
    /// queued for the relay, and when the attempt fails `unnoted` says why.
    pub already: Vec<Linked>,
    /// The entries not filed, with why.
    pub skipped: Vec<Skipped>,
    /// The entries the owner can still cancel: neither filed nor picked up,
    /// so a later run reads them again.
    pub deferred: Vec<Deferred>,
    /// The bad rows the import passed over: gaps closed in the command
    /// backend's own record, which name no source. Any other bad row refuses
    /// the import ([`Error::ImportBlocked`]).
    pub bad: Vec<BadRecord>,
    /// The database written.
    pub path: PathBuf,
}

/// An import that could not go on: what it did before it stopped, and the
/// entry it could not file. Entries after that one were not read.
#[derive(Debug)]
pub struct Stopped {
    /// What the import did before it stopped.
    pub imported: Imported,
    /// The id of the entry it stopped at: not filed, unless `cause` is an
    /// unknown outcome, which leaves that open.
    pub entry: String,
    /// Why filing it failed.
    pub cause: Error,
}

/// An entry filed now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filed {
    /// The entry's id.
    pub entry: String,
    /// The item filed.
    pub item: Item,
    /// Why its pickup could not be noted or queued, or why its outcome is
    /// unknown; `None` when confirmed. A later run retries it, without filing
    /// it again, while the entry stays active and unpicked up.
    pub unnoted: Option<Unnoted>,
}

/// An entry an item already holds the source of, whose pickup was attempted
/// this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    /// The entry's id.
    pub entry: String,
    /// The item filed from it.
    pub id: ItemId,
    /// Why its pickup could not be noted or queued, or why its outcome is
    /// unknown; `None` when confirmed. A later run lists it under `already`
    /// again, with the same item, while the entry stays active and unpicked
    /// up.
    pub unnoted: Option<Unnoted>,
}

/// Why an entry's pickup did not end in a confirmed note or queue entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unnoted {
    /// Scribe refused or failed before completing, or the relay could not
    /// queue the pickup note.
    NotNoted(String),
    /// The pickup may have run, so scribe or the relay spool may or may not
    /// hold its note: a CLI reply was lost or unreadable, or a relay write
    /// whose undo failed was left in place (STD-03 R31).
    OutcomeUnknown(String),
}

impl Unnoted {
    /// The explanation carried in JSON and downstream diagnostics.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::NotNoted(why) | Self::OutcomeUnknown(why) => why,
        }
    }
}

/// An entry not filed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The entry's id.
    pub entry: String,
    /// Why.
    pub reason: String,
}

/// An entry whose cancel window is still open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deferred {
    /// The entry's id.
    pub entry: String,
    /// When its cancel window ends, as scribe gives it.
    pub until: Option<String>,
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
    /// A correction's draft carries its quote into a canon file.
    #[error(
        "inbox item {id}'s draft carries the correction's quote in its {field} field; a quote cannot be copied into a canon file: restate the rule in your own words and draft again"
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
    /// The inbox holds bad rows whose source is unknown, so the import cannot
    /// tell which entries were filed: one filed from an entry may be among
    /// them.
    #[error(
        "{} holds {count} bad item(s); an import could file their entries again: resolve them first (inbox list)",
        path.display()
    )]
    ImportBlocked {
        /// How many.
        count: usize,
        /// The store or command.
        path: PathBuf,
    },
    /// An import stopped at an entry the inbox failed to file. Its code and
    /// kind are the cause's own.
    ///
    /// No `#[source]`: the format string already includes the cause.
    #[error(
        "inbox import stopped at scribe entry {}, after filing {}: {}",
        .0.entry,
        .0.imported.filed.len(),
        .0.cause
    )]
    ImportStopped(Box<Stopped>),
    /// The deployment's `config.toml` in the data directory does not parse.
    #[error("{}: {reason}", path.display())]
    HostConfig {
        /// The file.
        path: PathBuf,
        /// Why, in one line.
        reason: String,
    },
    /// The deployment's inbox command failed or refused.
    #[error(transparent)]
    Backend(BackendError),
    /// Scribe gave no usable answer.
    #[error("scribe: {0}")]
    Scribe(crate::script::CallError),
    /// The relay spool could not be read or written.
    ///
    /// No `#[from]` or `#[source]`: the format string already includes the
    /// `RelayError` (and any inner `source` it formats), so attaching a
    /// `source` chain would make `cw_cli::Sink::report` repeat segments.
    #[error("scribe relay: {0}")]
    Relay(RelayError),
    /// The amend app refused the change, or failed writing it.
    #[error(transparent)]
    Amend(#[from] amend::Error),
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
            Self::ImportBlocked { .. } => "inbox_import_blocked",
            Self::ImportStopped(stopped) => stopped.cause.code(),
            Self::HostConfig { .. } => "host_config_invalid",
            Self::Backend(err) => err.code(),
            Self::Scribe(err) if err.timed_out() => "scribe_timeout",
            Self::Scribe(_) => "scribe_failed",
            Self::Relay(RelayError::Stale { .. }) => "scribe_relay_stale",
            Self::Relay(_) => "scribe_relay_unavailable",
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
            | Self::IdExhausted { .. }
            | Self::ImportBlocked { .. } => Kind::Refused,
            Self::HostConfig { .. } => Kind::Config,
            Self::Scribe(_) | Self::Relay(_) => Kind::Io,
            Self::Backend(BackendError::Call(_) | BackendError::OutcomeUnknown { .. }) => Kind::Io,
            Self::Backend(BackendError::Refused { code, .. }) => match code.as_str() {
                "item_not_found" => Kind::NotFound,
                _ => Kind::Refused,
            },
            Self::Declaration { code, .. } => match *code {
                "format_unsupported" => Kind::Incompatible,
                _ => Kind::Config,
            },
            Self::Amend(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
            Self::Store(err) => err.kind(),
            Self::ImportStopped(stopped) => stopped.cause.kind(),
        }
    }
}

impl From<RelayError> for Error {
    fn from(err: RelayError) -> Self {
        Self::Relay(err)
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
            | Error::IdExhausted { .. }
            | Error::ImportBlocked { .. }
            | Error::ImportStopped(_)
            | Error::HostConfig { .. }
            | Error::Backend(_)
            | Error::Scribe(_)
            | Error::Relay(_)) => {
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
            Command::List(filter) => read::list(ctx, &filter).map(Outcome::Listed),
            Command::Show(id) => read::show(ctx, &id),
            Command::Draft { id, input } => draft::draft(ctx, &id, &input),
            Command::Resolve { id, resolution } => resolve::resolve(ctx, &id, &resolution),
            Command::Write { id, dir } => write::write(ctx, id, dir),
            Command::Import { from, canon, dir } => import::import(ctx, &from, canon, &dir),
        }
    }

    fn target(outcome: &Outcome) -> Option<String> {
        outcome.target()
    }
}

/// The unresolved items of `canon` in the deployment's inbox, by kind, with
/// the oldest: what `canon status` reports. A store that does not exist
/// reads as none.
///
/// # Errors
///
/// The store's or the command backend's error when it cannot be read.
pub(crate) fn unresolved(state: &State, canon: &str) -> Result<Unresolved, cw_base::Error> {
    let inbox = backend::Inbox::open(state, backend::Access::Read)?;
    let mut unresolved = rule::unresolved(inbox.all()?, canon);
    unresolved.shadowed = inbox.shadowed(state);
    Ok(unresolved)
}

/// Move the existing item `id` to the state `apply` decides, in one write:
/// what `draft` and `resolve` share.
///
/// A command backend is sent the changed item by `send`, with the state it
/// was read in, and there is no local fallback. The built-in store decides
/// the transition before it is created (STD-02 R34), refusing a missing,
/// bad or resolved item, then decides it again against the row the write
/// sees, in the same transaction as the `put`. `apply` runs on each read,
/// so it carries the action's own rule and error. The changed item passes
/// the redactor before it is sent or stored (STD-05 R13).
///
/// The changed item and where it lives, for the caller's trace.
fn transition(
    ctx: &Ctx<'_>,
    id: &ItemId,
    send: fn(&Call, &Item, &backend::Expect) -> Result<Item, Error>,
    apply: impl Fn(Item) -> Result<Item, Error>,
) -> Result<(Item, PathBuf), Error> {
    let redactor = redact::Redactor::from_env(ctx.state().env());
    let apply = |item| apply(item).and_then(|changed| redactor.item(changed));
    let inbox = backend::Inbox::open(ctx.state(), backend::Access::Write)?;
    if let Some(call) = inbox.command() {
        let (item, expect) = backend::for_write(call, id, inbox.path())?;
        return Ok((send(call, &apply(item)?, &expect)?, inbox.path()));
    }
    let store = ctx.state().store();
    {
        let snapshot = store.read_before_write()?;
        apply(rule::found(snapshot.inbox().get(id)?, id, store.path())?)?;
    }
    let item = store.write(|tx| {
        let item = rule::found(tx.inbox().get(id)?, id, store.path())
            .and_then(&apply)
            .map_err(cw_base::Error::from)?;
        tx.inbox().put(&item)?;
        Ok(item)
    })?;
    Ok((item, store.path()))
}

/// Item stamp at whole seconds, matching the RFC 3339 text the store keeps and every surface shows.
fn stamp(ctx: &Ctx<'_>) -> time::OffsetDateTime {
    let now = ctx.now();
    now.replace_nanosecond(0).unwrap_or(now)
}

/// `at` as RFC 3339 in UTC, as the store keeps it and every surface shows
/// it: the contract's item-time formatter.
#[must_use]
pub fn timestamp(at: time::OffsetDateTime) -> String {
    canon_store::contract::item_time(at)
}

/// Run one `inbox` command through the kit's chokepoint, for the client
/// `origin`. A mutating command's audit record starts before it runs and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<InboxApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
