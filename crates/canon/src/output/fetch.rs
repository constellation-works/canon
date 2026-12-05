//! The `fetch` payload and its human view: the mirror and its commit.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// A fetched mirror as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FetchPayload {
    /// The canon's URL.
    pub(crate) url: String,
    /// The mirror's directory.
    pub(crate) mirror: String,
    /// Whether this run cloned it.
    pub(crate) cloned: bool,
    /// The commit a sync vendors by default, when the remote has one.
    pub(crate) commit: Option<String>,
}

/// One row: `URL`, `COMMIT`.
pub(super) fn to_table(fetch: &FetchPayload) -> Table {
    let mut table = Table::new([Column::new("URL"), Column::new("COMMIT")]);
    table.push([
        Cell::new(fetch.url.clone()),
        Cell::new(fetch.commit.clone().unwrap_or_else(|| "-".to_owned())),
    ]);
    table
}
