//! The `sync` payload and its human view: one row per vendored standard.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// A sync as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncPayload {
    /// The root synced, as given.
    pub(crate) root: String,
    /// The canon's URL.
    pub(crate) url: String,
    /// The canon's name.
    pub(crate) name: String,
    /// The commit vendored.
    pub(crate) commit: String,
    /// When the mirror that confirmed the commit was last fetched; `null` when
    /// the canon's URL was asked.
    pub(crate) fetched: Option<String>,
    /// The vendored directory.
    pub(crate) path: String,
    /// The file holding the managed block, links followed.
    pub(crate) instruction_file: String,
    /// Each vendored standard.
    pub(crate) standards: Vec<SyncStandard>,
    /// Retired standards removed from the declaration and their rule destinations.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) retirements: Vec<String>,
    /// Each file and directory removed.
    pub(crate) removed: Vec<String>,
    /// How many files were written.
    pub(crate) written: usize,
    /// The changelog entries between the old pins and the new.
    pub(crate) changelog: Vec<SyncChangelog>,
    /// The check scripts added, changed or removed.
    pub(crate) scripts: Vec<SyncScript>,
    /// The deviations whose rule changed since they were decided.
    pub(crate) deviations: Vec<SyncDeviation>,
}

/// One vendored standard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncStandard {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Its version now.
    pub(crate) version: u32,
    /// Its version before, when it was vendored.
    pub(crate) from: Option<u32>,
}

/// One changelog entry between the pins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncChangelog {
    /// `STD-nn`.
    pub(crate) id: String,
    /// The version it is for.
    pub(crate) version: u32,
    /// Its text.
    pub(crate) text: String,
}

/// One check script added, changed or removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncScript {
    /// Its path under the vendored directory.
    pub(crate) path: String,
    /// `added`, `changed` or `removed`.
    pub(crate) change: String,
}

/// One deviation whose rule changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncDeviation {
    /// The rule as cited.
    pub(crate) rule: String,
    /// Where the decision is.
    pub(crate) decision: String,
    /// The version the rule last changed in.
    pub(crate) version: u32,
}

/// One row per vendored standard: `STANDARD`, `VERSION`, `FROM`.
pub(super) fn to_table(sync: &SyncPayload) -> Table {
    let mut table = Table::new([
        Column::new("STANDARD"),
        Column::new("VERSION"),
        Column::new("FROM"),
    ]);
    for standard in &sync.standards {
        table.push([
            Cell::new(standard.id.clone()),
            Cell::new(standard.version.to_string()),
            Cell::new(
                standard
                    .from
                    .map_or_else(|| "-".to_owned(), |from| from.to_string()),
            ),
        ]);
    }
    table
}
