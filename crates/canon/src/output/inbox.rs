//! The inbox payloads and their human views: one item as detail text, a
//! listing as a table the kit's sink renders in table mode and as
//! tab-separated lines otherwise.

use canon_core::app::inbox::{Unnoted, timestamp};
use canon_core::contract::Item;
use canon_core::{BadRecord, RecordLocator};
use cw_cli::{Cell, Column, Role, Table};
use serde::Serialize;
use serde_json::Value;
use std::fmt::Write as _;

/// One inbox item as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxItem {
    /// The id, a decimal string.
    pub(crate) id: String,
    /// The canon it is for.
    pub(crate) canon: String,
    /// `gap`, `miss` or `correction`.
    pub(crate) kind: &'static str,
    /// `STD-nn@v §Rn`, `STD-nn@v new` or `new`.
    pub(crate) rule: String,
    /// The repository it surfaced in; `null` when not given.
    pub(crate) repo: Option<String>,
    /// Where in it; `null` when not given.
    pub(crate) at: Option<String>,
    /// What happened.
    pub(crate) text: String,
    /// A correction's quote; else `null`.
    pub(crate) quote: Option<String>,
    /// Where a correction's quote was said; else `null`.
    pub(crate) source: Option<String>,
    /// `open`, `drafted`, `applied`, `rejected` or `covered`.
    pub(crate) state: &'static str,
    /// An end state's outcome: `STD-nn@v`, the reason, or `STD-nn §Rn`;
    /// else `null`.
    pub(crate) outcome: Option<String>,
    /// The drafted change, an amend input; `null` when none.
    pub(crate) draft: Option<Value>,
    /// When it was filed, RFC 3339 UTC.
    pub(crate) filed: String,
    /// When it last changed, RFC 3339 UTC.
    pub(crate) updated: String,
}

impl From<&Item> for InboxItem {
    fn from(item: &Item) -> Self {
        Self {
            id: item.id.to_string(),
            canon: item.canon.to_string(),
            kind: item.kind.as_str(),
            rule: item.rule.to_string(),
            repo: item.repo.as_ref().map(ToString::to_string),
            at: item.at.as_ref().map(ToString::to_string),
            text: item.text.as_str().to_owned(),
            quote: item
                .said
                .as_ref()
                .map(|said| said.quote.as_str().to_owned()),
            source: item.said.as_ref().map(|said| said.source.to_string()),
            state: item.state.name().as_str(),
            outcome: item.state.outcome(),
            draft: item
                .draft
                .as_ref()
                .map(|draft| Value::Object(draft.as_map().clone())),
            filed: timestamp(item.filed),
            updated: timestamp(item.updated),
        }
    }
}

/// A listing of the inbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxListPayload {
    /// The canon the listing was limited to; `null` for every canon.
    pub(crate) canon: Option<String>,
    /// The items selected, lowest id first.
    pub(crate) items: Vec<InboxItem>,
    /// Stored rows isolated as bad, whatever the filter.
    pub(crate) bad: Vec<InboxBad>,
}

/// A stored row the contract refuses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxBad {
    /// The row's id, as stored.
    pub(crate) id: String,
    /// Why it is refused.
    pub(crate) reason: String,
}

impl From<&BadRecord> for InboxBad {
    fn from(bad: &BadRecord) -> Self {
        let id = match &bad.locator {
            RecordLocator::Id(id) => id.to_string(),
            RecordLocator::Row(row) => row.to_string(),
        };
        Self {
            id,
            reason: bad.reason.to_string(),
        }
    }
}

/// What `inbox import` did, entry by entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxImportPayload {
    /// The canon the items were filed for.
    pub(crate) canon: String,
    /// The entries filed now, each with its item.
    pub(crate) filed: Vec<InboxImported>,
    /// The entries an item already holds the source of, filed by an earlier
    /// run; each one's pickup is attempted now.
    pub(crate) already: Vec<InboxLinked>,
    /// The entries not filed, with why.
    pub(crate) skipped: Vec<InboxSkipped>,
    /// The entries the owner can still cancel, left for a later run.
    pub(crate) deferred: Vec<InboxDeferred>,
}

/// An entry filed now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxImported {
    /// The scribe entry's id.
    pub(crate) entry: String,
    /// The item filed from it.
    pub(crate) item: InboxItem,
    /// Why its pickup could not be noted or queued, or why its outcome is
    /// unknown; `null` when confirmed.
    pub(crate) unnoted: Option<InboxUnnoted>,
}

/// An entry an item already holds the source of, whose pickup was attempted
/// this run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxLinked {
    /// The scribe entry's id.
    pub(crate) entry: String,
    /// The item's id.
    pub(crate) id: String,
    /// Why its pickup could not be noted or queued, or why its outcome is
    /// unknown; `null` when confirmed. A later run lists it under `already`
    /// again, with the same item, while the entry stays active and unpicked
    /// up.
    pub(crate) unnoted: Option<InboxUnnoted>,
}

/// Why an entry's pickup did not end in a confirmed note or queue entry.
/// Serializes as its message string so `--json` preserves the `unnoted`
/// string contract while human views classify from the variant
/// (STD-01 R6, STD-02 R10, R27).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InboxUnnoted {
    /// Scribe refused or failed, or the relay could not queue the note.
    NotNoted(String),
    /// The pickup may have run, so scribe or the relay spool may or may not
    /// hold its note: a CLI reply was lost or unreadable, or a relay write
    /// whose undo failed was left in place (STD-03 R31).
    OutcomeUnknown(String),
}

impl From<Unnoted> for InboxUnnoted {
    fn from(value: Unnoted) -> Self {
        match value {
            Unnoted::NotNoted(why) => Self::NotNoted(why),
            Unnoted::OutcomeUnknown(why) => Self::OutcomeUnknown(why),
        }
    }
}

impl Serialize for InboxUnnoted {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = match self {
            Self::NotNoted(why) | Self::OutcomeUnknown(why) => why,
        };
        serializer.serialize_str(text)
    }
}

/// An entry not filed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxSkipped {
    /// The scribe entry's id.
    pub(crate) entry: String,
    /// Why.
    pub(crate) reason: String,
}

/// An entry whose cancel window is still open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxDeferred {
    /// The scribe entry's id.
    pub(crate) entry: String,
    /// When its cancel window ends, as scribe gives it; `null` when it
    /// does not say.
    pub(crate) until: Option<String>,
}

/// One row per entry, `ENTRY  ITEM  RESULT`.
pub(super) fn import_table(imported: &InboxImportPayload) -> Table {
    let mut table = Table::new([
        Column::new("ENTRY"),
        Column::new("ITEM"),
        Column::new("RESULT").truncatable(),
    ]);
    let noted = |unnoted: &Option<InboxUnnoted>, done: &str| match unnoted {
        None => Cell::new(done.to_owned()),
        Some(InboxUnnoted::NotNoted(why)) => {
            Cell::new(format!("{done}; pickup not noted: {why}")).role(Role::Warn)
        }
        Some(InboxUnnoted::OutcomeUnknown(why)) => {
            Cell::new(format!("{done}; {why}")).role(Role::Warn)
        }
    };
    for filed in &imported.filed {
        table.push([
            Cell::new(filed.entry.clone()),
            Cell::new(filed.item.id.clone()),
            noted(&filed.unnoted, "filed"),
        ]);
    }
    for linked in &imported.already {
        table.push([
            Cell::new(linked.entry.clone()),
            Cell::new(linked.id.clone()),
            noted(&linked.unnoted, "filed before"),
        ]);
    }
    for skipped in &imported.skipped {
        table.push([
            Cell::new(skipped.entry.clone()),
            Cell::new("-"),
            Cell::new(format!("skipped: {}", skipped.reason)).role(Role::Warn),
        ]);
    }
    for deferred in &imported.deferred {
        let until = deferred
            .until
            .as_ref()
            .map_or_else(String::new, |until| format!(" until {until}"));
        table.push([
            Cell::new(deferred.entry.clone()),
            Cell::new("-"),
            Cell::new(format!("deferred: the owner can cancel it{until}")),
        ]);
    }
    table
}

/// One row per item, `ID  KIND  STATE  RULE  TEXT`.
pub(super) fn to_table(list: &InboxListPayload) -> Table {
    let mut table = Table::new([
        Column::new("ID"),
        Column::new("KIND"),
        Column::new("STATE"),
        Column::new("RULE"),
        Column::new("TEXT").truncatable(),
    ]);
    for item in &list.items {
        let state = Cell::new(item.state);
        let state = match item.state {
            "open" | "drafted" => state.role(Role::Warn),
            _ => state,
        };
        table.push([
            Cell::new(item.id.clone()),
            Cell::new(item.kind),
            state,
            Cell::new(item.rule.clone()),
            Cell::new(first_line(&item.text)),
        ]);
    }
    table
}

/// One item as `field: value` lines, the text and quote last.
pub(super) fn to_text(item: &InboxItem) -> String {
    let mut text = format!(
        "{} {} {}  {}  {}",
        item.kind, item.id, item.state, item.rule, item.canon
    );
    for (field, value) in [
        ("outcome", &item.outcome),
        ("repo", &item.repo),
        ("at", &item.at),
        ("source", &item.source),
    ] {
        if let Some(value) = value {
            let _ = write!(text, "\n{field}: {value}");
        }
    }
    let _ = write!(text, "\nfiled: {}\nupdated: {}", item.filed, item.updated);
    if let Some(draft) = &item.draft {
        let op = draft.get("op").and_then(Value::as_str).unwrap_or("?");
        let _ = write!(text, "\ndraft: {op}");
    }
    let _ = write!(text, "\n\n{}", item.text);
    if let Some(quote) = &item.quote {
        let _ = write!(text, "\n\nquote:\n{quote}");
    }
    text
}

/// The first line of `text`, for a table cell.
fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}
