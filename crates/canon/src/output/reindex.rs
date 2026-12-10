//! The `reindex` payload and its human view: one row per standard looked at.

use canon_core::app::reindex::Standard;
use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// A reindexed canon as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ReindexPayload {
    /// The canon's root, as given.
    pub(crate) dir: String,
    /// Each standard looked at, in id order.
    pub(crate) standards: Vec<ReindexedPayload>,
    /// Every file written, relative to the root, in the order written.
    pub(crate) files: Vec<String>,
}

impl ReindexPayload {
    /// The payload for `standards` looked at in `dir`.
    pub(crate) fn new(dir: String, standards: &[Standard], files: Vec<String>) -> Self {
        Self {
            dir,
            standards: standards.iter().map(ReindexedPayload::from).collect(),
            files,
        }
    }
}

/// One standard's `INDEX.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ReindexedPayload {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Its directory, beneath the standards directory.
    pub(crate) directory: String,
    /// `written`, `current`, `left` (a newer generator's file) or `none` (a format 1
    /// canon has no generated index).
    pub(crate) status: String,
}

impl From<&Standard> for ReindexedPayload {
    fn from(standard: &Standard) -> Self {
        Self {
            id: standard.id.clone(),
            directory: standard.directory.clone(),
            status: standard.status.name().to_owned(),
        }
    }
}

/// One row per standard: its id and what happened to its index.
pub(super) fn to_table(reindexed: &ReindexPayload) -> Table {
    let mut table = Table::new([Column::new("STANDARD"), Column::new("INDEX")]);
    for standard in &reindexed.standards {
        table.push([
            Cell::new(standard.id.clone()),
            Cell::new(standard.status.clone()),
        ]);
    }
    table
}
