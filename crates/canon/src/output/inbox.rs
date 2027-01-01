//! The inbox payloads and their human views: one item as detail text, a
//! listing as a table the kit's sink renders in table mode and as
//! tab-separated lines otherwise.

use canon_core::app::inbox::Unnoted;
use canon_core::contract::WireItem;
use canon_core::{BadRecord, RecordLocator};
use cw_cli::{Cell, Column, Role, Table};
use serde::Serialize;
use serde_json::Value;
use std::fmt::Write as _;

/// A listing of the inbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxListPayload {
    /// The canon the listing was limited to; `null` for every canon.
    pub(crate) canon: Option<String>,
    /// The items selected, lowest id first.
    pub(crate) items: Vec<WireItem>,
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

impl InboxBad {
    /// The row as a warning names it.
    pub(crate) fn warning(&self) -> String {
        format!("inbox row {} is bad: {}", self.id, self.reason)
    }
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
    /// The bad rows passed over: gaps the command backend closed itself,
    /// which name no source.
    pub(crate) bad: Vec<InboxBad>,
    /// The entry the import stopped at, with why; `null` when it read every
    /// entry.
    pub(crate) stopped: Option<InboxStopped>,
}

/// The entry an import could not file, after which it read no other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxStopped {
    /// The scribe entry's id.
    pub(crate) entry: String,
    /// The failure's code; `inbox_backend_outcome_unknown` leaves it open
    /// whether the item was stored.
    pub(crate) code: &'static str,
    /// Why.
    pub(crate) reason: String,
}

/// An entry filed now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InboxImported {
    /// The scribe entry's id.
    pub(crate) entry: String,
    /// The item filed from it.
    pub(crate) item: WireItem,
    /// Why its pickup could not be noted or queued, or why its outcome is
    /// unknown; `null` when confirmed.
    #[serde(serialize_with = "serialize_unnoted")]
    pub(crate) unnoted: Option<Unnoted>,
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
    #[serde(serialize_with = "serialize_unnoted")]
    pub(crate) unnoted: Option<Unnoted>,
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
    let noted = |unnoted: &Option<Unnoted>, done: &str| match unnoted {
        None => Cell::new(done.to_owned()),
        Some(Unnoted::NotNoted(why)) => {
            Cell::new(format!("{done}; pickup not noted: {why}")).role(Role::Warn)
        }
        Some(Unnoted::OutcomeUnknown(why)) => Cell::new(format!("{done}; {why}")).role(Role::Warn),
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
    if let Some(stopped) = &imported.stopped {
        table.push([
            Cell::new(stopped.entry.clone()),
            Cell::new("-"),
            Cell::new(format!("import stopped: {}", stopped.reason)).role(Role::Warn),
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
        let state = Cell::new(item.state.as_str());
        let state = match item.state.as_str() {
            "open" | "drafted" => state.role(Role::Warn),
            _ => state,
        };
        table.push([
            Cell::new(item.id.clone()),
            Cell::new(item.kind.as_str()),
            state,
            Cell::new(item.rule.clone()),
            Cell::new(first_line(&item.text)),
        ]);
    }
    table
}

/// One item as `field: value` lines, the text and quote last.
pub(super) fn to_text(item: &WireItem) -> String {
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

/// Serializes an optional pickup outcome as its message string or `null` so
/// `--json` preserves the `unnoted` contract (STD-01 R6, STD-02 R10, R27).
fn serialize_unnoted<S: serde::Serializer>(
    unnoted: &Option<Unnoted>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    unnoted.as_ref().map(Unnoted::as_str).serialize(serializer)
}
