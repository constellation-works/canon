//! The inbox's rules, pure: what a new item must carry, which items a
//! filter selects, the next id, which transition is legal and what status
//! counts. No file, no store, no clock: the flows hand in what they read.

use canon_store::Stored;
use canon_store::contract::{
    Cite, Draft, Item, ItemId, Kind, Line, Pin, RuleRef, Said, State, StateName, Text,
};
use std::path::PathBuf;
use time::OffsetDateTime;

use super::Error;
use crate::format::config;
use crate::format::config::LATEST;

/// An item as a caller files it, before the store assigns its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewItem {
    /// The canon, by name; `None` reads it from `dir`.
    pub canon: Option<String>,
    /// Where the canon's name is read from when `canon` is `None`.
    pub dir: PathBuf,
    /// What it records.
    pub kind: Kind,
    /// The rule, as given: `STD-nn@v §Rn`, `STD-nn@v new` or `new`.
    pub rule: String,
    /// The repository it surfaced in.
    pub repo: Option<String>,
    /// Where in it: a task, a PR or `file:line`.
    pub at: Option<String>,
    /// What happened.
    pub text: String,
    /// For a correction, the owner's words.
    pub quote: Option<String>,
    /// For a correction, where they were said.
    pub source: Option<String>,
}

/// Which items a listing returns. It has no default: `dir` is always
/// the caller's, never the process's working directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    /// The canon, by name; `None` reads it from `dir`, and lists every
    /// canon's items when `dir` names none.
    pub canon: Option<String>,
    /// Where the canon's name is read from when `canon` is `None`; not
    /// read when `canon` names one.
    pub dir: PathBuf,
    /// Only this kind.
    pub kind: Option<Kind>,
    /// Only this state.
    pub state: Option<StateName>,
    /// Items in end states too; without it, a listing with no `state`
    /// returns only open and drafted items.
    pub all: bool,
}

/// An item's outcome, as `resolve` records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// The drafted change landed as this version: `STD-nn@v`.
    Applied(String),
    /// Decided against, for this reason.
    Rejected(String),
    /// This rule already says it: `STD-nn §Rn`.
    Covered(String),
}

/// What `canon status` reports of the inbox: unresolved items (open and
/// drafted) of one canon, by kind, with the oldest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unresolved {
    /// Unresolved gaps.
    pub gap: usize,
    /// Unresolved misses.
    pub miss: usize,
    /// Unresolved corrections.
    pub correction: usize,
    /// The unresolved item filed first.
    pub oldest: Option<Oldest>,
    /// Stored rows isolated as bad, of any canon: their canon cannot be
    /// trusted.
    pub bad: usize,
    /// With a command backend configured, the unresolved items of any canon
    /// the built-in store still holds, which the backend never sees.
    pub shadowed: usize,
}

/// The unresolved item filed first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Oldest {
    /// Its id.
    pub id: ItemId,
    /// Its kind.
    pub kind: Kind,
    /// When it was filed.
    pub filed: OffsetDateTime,
}

/// What a directory's `canon.toml` says about the canon it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Named {
    /// It hosts the canon with this name.
    Canon(String),
    /// It adopts a canon; its lock is under this directory.
    Adopter(String),
    /// Neither.
    Neither,
}

/// The item `new` describes, with `id`, filed at `now` for `canon`, or why
/// it is refused: every field checked through the contract types, a
/// correction's quote and source both present, and neither on another kind,
/// and a miss naming a rule (a miss is a violated rule, so not `new`).
pub(super) fn item(
    new: NewItem,
    canon: &str,
    id: ItemId,
    now: OffsetDateTime,
) -> Result<Item, Error> {
    let invalid = |err: canon_store::contract::InboxError| Error::Invalid(err.to_string());
    let rule: RuleRef = new.rule.parse().map_err(invalid)?;
    if new.kind == Kind::Miss && !matches!(rule, RuleRef::Rule { .. }) {
        return Err(Error::Invalid(String::from(
            "a miss is a violated rule: name it as STD-nn@version §Rn, not new",
        )));
    }
    let said = match (new.kind, new.quote, new.source) {
        (Kind::Correction, Some(quote), Some(source)) => Some(Said {
            quote: Text::new("quote", quote).map_err(invalid)?,
            source: Line::new("source", &source).map_err(invalid)?,
        }),
        (Kind::Correction, _, _) => {
            return Err(Error::Invalid(String::from(
                "a correction carries the owner's words and where they were said: pass --quote and --source",
            )));
        }
        (Kind::Gap | Kind::Miss, None, None) => None,
        (Kind::Gap | Kind::Miss, _, _) => {
            return Err(Error::Invalid(String::from(
                "--quote and --source belong to a correction: pass --correction",
            )));
        }
    };
    let line = |field, value: Option<String>| {
        value
            .map(|value| Line::new(field, &value))
            .transpose()
            .map_err(invalid)
    };
    Ok(Item {
        id,
        canon: Line::new("canon", canon).map_err(invalid)?,
        kind: new.kind,
        rule,
        repo: line("repo", new.repo)?,
        at: line("at", new.at)?,
        text: Text::new("text", new.text).map_err(invalid)?,
        said,
        draft: None,
        state: State::Open,
        filed: now,
        updated: now,
    })
}

/// The id after the highest stored row, bad rows included, so no id is
/// reused; `None` when the id space is spent.
pub(super) fn next_id(last_row: Option<i64>) -> Option<ItemId> {
    match last_row {
        None => Some(ItemId::FIRST),
        Some(last) => {
            let last = u64::try_from(last).unwrap_or(0);
            ItemId::try_from(last.checked_add(1)?).ok()
        }
    }
}

/// The valid item a stored row holds, or why a command refuses it.
pub(super) fn found(stored: Option<Stored>, id: &ItemId, path: PathBuf) -> Result<Item, Error> {
    match stored {
        Some(Ok(item)) => Ok(item),
        Some(Err(bad)) => Err(Error::Bad(bad)),
        None => Err(Error::NotFound {
            id: id.clone(),
            path,
        }),
    }
}

/// Whether `item` is a gap that names no source: no scribe entry was filed
/// as it, so an import that passes over it files nothing twice.
pub(super) fn sourceless_gap(item: &Item) -> bool {
    item.kind == Kind::Gap && item.said.is_none()
}

/// `item` with `draft` attached at `now`: legal while it is open or
/// drafted, so a draft can be replaced until the item is resolved.
pub(super) fn drafted(mut item: Item, draft: Draft, now: OffsetDateTime) -> Result<Item, Error> {
    open(&item)?;
    quote_free(&item, &draft)?;
    item.draft = Some(draft);
    item.state = State::Drafted;
    item.updated = now;
    Ok(item)
}

/// `item` resolved as `resolution` at `now`. Applied needs a drafted
/// change; rejected and covered are legal from open or drafted; an end
/// state never changes.
pub(super) fn resolved(
    mut item: Item,
    resolution: Resolution,
    now: OffsetDateTime,
) -> Result<Item, Error> {
    open(&item)?;
    let invalid = |err: canon_store::contract::InboxError| Error::Invalid(err.to_string());
    item.state = match resolution {
        Resolution::Applied(pin) => {
            let pin: Pin = pin.parse().map_err(invalid)?;
            if item.state != State::Drafted {
                return Err(Error::NotDrafted { id: item.id });
            }
            State::Applied(pin)
        }
        Resolution::Rejected(reason) => {
            State::Rejected(Text::new("reason", reason).map_err(invalid)?)
        }
        Resolution::Covered(cite) => {
            let cite: Cite = cite.parse().map_err(invalid)?;
            State::Covered(cite)
        }
    };
    item.updated = now;
    Ok(item)
}

/// The drafted change of `item`, for `amend --item`: refused once the item
/// is resolved, when it has none, or when it carries the item's quote.
pub(super) fn draft_of(item: &Item) -> Result<&Draft, Error> {
    open(item)?;
    let draft = item.draft.as_ref().ok_or_else(|| Error::NotDrafted {
        id: item.id.clone(),
    })?;
    quote_free(item, draft)?;
    Ok(draft)
}

/// Whether `filter`, limited to `canon`, selects `item`.
pub(super) fn selects(filter: &Filter, canon: Option<&str>, item: &Item) -> bool {
    let state = match filter.state {
        Some(state) => item.state.name() == state,
        None => filter.all || !item.state.is_end(),
    };
    state
        && filter.kind.is_none_or(|kind| item.kind == kind)
        && canon.is_none_or(|canon| item.canon.as_str() == canon)
}

/// What status reports of `rows` for `canon`.
pub(super) fn unresolved(rows: Vec<Stored>, canon: &str) -> Unresolved {
    let mut out = Unresolved::default();
    for row in rows {
        let item = match row {
            Ok(item) => item,
            Err(_) => {
                out.bad += 1;
                continue;
            }
        };
        if item.canon.as_str() != canon || item.state.is_end() {
            continue;
        }
        match item.kind {
            Kind::Gap => out.gap += 1,
            Kind::Miss => out.miss += 1,
            Kind::Correction => out.correction += 1,
        }
        let older = out
            .oldest
            .as_ref()
            .is_none_or(|oldest| (item.filed, &item.id) < (oldest.filed, &oldest.id));
        if older {
            out.oldest = Some(Oldest {
                id: item.id.clone(),
                kind: item.kind,
                filed: item.filed,
            });
        }
    }
    out
}

/// The canon's name in `canon.toml` text: `[canon] name`, or `None` when it
/// hosts no canon. With `[adopt]` and no `[canon]`, the vendored copy's
/// directory, where the lock that names the canon is.
pub(super) fn named(config: &str) -> Result<Named, Error> {
    let config = config::read(config).map_err(|refusal| Error::Declaration {
        code: refusal.code(),
        message: refusal.message_for(LATEST),
    })?;
    Ok(match (config.canon, config.adopt) {
        (Some(canon), _) => Named::Canon(canon.name),
        (None, Some(adopt)) => Named::Adopter(adopt.path),
        (None, None) => Named::Neither,
    })
}

fn open(item: &Item) -> Result<(), Error> {
    if item.state.is_end() {
        return Err(Error::Closed {
            id: item.id.clone(),
            state: item.state.name(),
        });
    }
    Ok(())
}

/// Refuse a draft that carries a correction's quote into a canon file. The
/// built-in backend stores the quote with its item locally; a configured
/// command backend receives it with the item on add, draft and resolve. This
/// guard only controls what the draft can copy into `why.md`, the changelog,
/// refs or `rules.toml`. Case and runs of whitespace are ignored when comparing.
fn quote_free(item: &Item, draft: &Draft) -> Result<(), Error> {
    let Some(said) = &item.said else {
        return Ok(());
    };
    let quote = folded(said.quote.as_str());
    if quote.is_empty() {
        return Ok(());
    }
    let field = draft
        .as_map()
        .iter()
        .find(|(key, value)| folded(key).contains(&quote) || holds(value, &quote));
    match field {
        Some((field, _)) => Err(Error::QuoteInDraft {
            id: item.id.clone(),
            field: field.clone(),
        }),
        None => Ok(()),
    }
}

/// Whether any string in `value`, a key or a leaf, holds `quote`, folded.
fn holds(value: &serde_json::Value, quote: &str) -> bool {
    match value {
        serde_json::Value::String(text) => folded(text).contains(quote),
        serde_json::Value::Array(values) => values.iter().any(|value| holds(value, quote)),
        serde_json::Value::Object(map) => map
            .iter()
            .any(|(key, value)| folded(key).contains(quote) || holds(value, quote)),
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {
            false
        }
    }
}

/// `text` lowercased, with each run of whitespace as one space and none at
/// either end.
fn folded(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
