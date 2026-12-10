//! The `certify` payload and its human view: one row per file written.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// The rows a certification wrote, as every output mode sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CertifyPayload {
    /// The root whose ledger changed, as given.
    pub(crate) root: String,
    /// The standard, `STD-nn`.
    pub(crate) standard: String,
    /// The ledger file, relative to the root.
    pub(crate) file: String,
    /// The standard's pinned version, which each row records.
    pub(crate) version: u32,
    /// The result each row records: `clean`, or `open:` and the rules.
    pub(crate) result: String,
    /// The date each row records, `YYYY-MM-DD`, UTC.
    pub(crate) date: String,
    /// The reader each row records.
    pub(crate) reader: String,
    /// Each row written, in path order.
    pub(crate) rows: Vec<CertifyRow>,
    /// The paths whose earlier rows were dropped, in path order.
    pub(crate) dropped: Vec<String>,
}

/// One row written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CertifyRow {
    /// The file, relative to the root.
    pub(crate) path: String,
    /// The git blob id of its bytes in the working tree.
    pub(crate) blob: String,
}

/// One row per file written: `PATH`, `BLOB`, `VERSION`, `RESULT`.
pub(super) fn to_table(certify: &CertifyPayload) -> Table {
    let mut table = Table::new([
        Column::new("PATH"),
        Column::new("BLOB"),
        Column::new("VERSION"),
        Column::new("RESULT"),
    ]);
    for row in &certify.rows {
        table.push([
            Cell::new(row.path.clone()),
            Cell::new(row.blob.clone()),
            Cell::new(certify.version.to_string()),
            Cell::new(certify.result.clone()),
        ]);
    }
    table
}
