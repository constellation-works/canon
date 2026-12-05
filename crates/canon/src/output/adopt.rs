//! The `adopt` payload and its human view: one row per declared standard.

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
}

/// One row per declared standard, `STANDARD`.
pub(super) fn to_table(adopt: &AdoptPayload) -> Table {
    let mut table = Table::new([Column::new("STANDARD")]);
    for standard in &adopt.standards {
        table.push([Cell::new(standard.clone())]);
    }
    table
}
