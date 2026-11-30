//! The `init` payload and its human view: one row per file written.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// A started canon as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InitPayload {
    /// The root it was written in, as given.
    pub(crate) root: String,
    /// The standards directory, beneath the root.
    pub(crate) path: String,
    /// Every file written, relative to the root, in the order written.
    pub(crate) files: Vec<String>,
}

/// One row per file written, `FILE`.
pub(super) fn to_table(init: &InitPayload) -> Table {
    let mut table = Table::new([Column::new("FILE")]);
    for file in &init.files {
        table.push([Cell::new(file.clone())]);
    }
    table
}
