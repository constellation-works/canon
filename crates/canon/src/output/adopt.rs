//! The `adopt` payloads and their human views: one row per declared
//! standard, or with `--list` per standard the canon offers.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// A changed declaration as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AdoptPayload {
    /// The root whose canon.toml changed, as given.
    pub(crate) root: String,
    /// `add` or `remove`.
    pub(crate) change: String,
    /// The ids changed, in the order given.
    pub(crate) ids: Vec<String>,
    /// The declared standards afterwards, in their order in the file.
    pub(crate) standards: Vec<String>,
    /// Whether the added ids were looked up in the canon; false for a
    /// removal, and for a canon no mirror can hold.
    pub(crate) checked: bool,
    /// The canon's URL, when this run fetched its first mirror.
    pub(crate) fetched_from: Option<String>,
}

/// What a canon offers, as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AdoptListPayload {
    /// The root whose declaration was read, as given.
    pub(crate) root: String,
    /// The canon's URL.
    pub(crate) url: String,
    /// The canon's name.
    pub(crate) name: String,
    /// The commit read, the mirror's default.
    pub(crate) commit: String,
    /// The canon's URL, when this run fetched its first mirror.
    pub(crate) fetched_from: Option<String>,
    /// Each standard the canon offers, in id order.
    pub(crate) standards: Vec<OfferedPayload>,
}

/// One standard a canon offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct OfferedPayload {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Its version, when its frontmatter has one the format reads.
    pub(crate) version: Option<u32>,
    /// Its title, when it has one.
    pub(crate) title: Option<String>,
    /// Its status, as its frontmatter spells it, when it has one.
    pub(crate) status: Option<String>,
    /// Whether `[adopt] standards` lists it.
    pub(crate) declared: bool,
}

/// One row per declared standard, `STANDARD`.
pub(super) fn to_table(adopt: &AdoptPayload) -> Table {
    let mut table = Table::new([Column::new("STANDARD")]);
    for standard in &adopt.standards {
        table.push([Cell::new(standard.clone())]);
    }
    table
}

/// One row per offered standard: `STANDARD`, `VERSION`, `TITLE`, `STATUS`,
/// `DECLARED`.
pub(super) fn list_table(list: &AdoptListPayload) -> Table {
    let mut table = Table::new([
        Column::new("STANDARD"),
        Column::new("VERSION"),
        Column::new("TITLE"),
        Column::new("STATUS"),
        Column::new("DECLARED"),
    ]);
    let text = |value: &Option<String>| Cell::new(value.clone().unwrap_or_else(|| "-".to_owned()));
    for standard in &list.standards {
        table.push([
            Cell::new(standard.id.clone()),
            Cell::new(
                standard
                    .version
                    .map_or_else(|| "-".to_owned(), |version| version.to_string()),
            ),
            text(&standard.title),
            text(&standard.status),
            Cell::new(if standard.declared { "yes" } else { "no" }),
        ]);
    }
    table
}
