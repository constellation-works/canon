//! The inbox payloads and their human views: one item as detail text, a
//! listing as a table the kit's sink renders in table mode and as
//! tab-separated lines otherwise.

use canon_core::app::inbox::timestamp;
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
