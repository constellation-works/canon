//! The `migrate` payload and its human view: one row per standard migrated.

use canon_core::app::migrate::Standard;
use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// A migrated canon as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MigratePayload {
    /// The root it was written in, as given.
    pub(crate) root: String,
    /// The standards directory, beneath the root.
    pub(crate) path: String,
    /// Each standard migrated, in directory order.
    pub(crate) standards: Vec<MigratedPayload>,
    /// Every file written, relative to the root, in the order written.
    pub(crate) files: Vec<String>,
}

impl MigratePayload {
    /// The payload for `standards` migrated in `root`.
    pub(crate) fn new(
        root: String,
        path: String,
        standards: &[Standard],
        files: Vec<String>,
    ) -> Self {
        Self {
            root,
            path,
            standards: standards.iter().map(MigratedPayload::from).collect(),
            files,
        }
    }
}

/// One standard and what its new `rules.toml` records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MigratedPayload {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Its directory, beneath the standards directory.
    pub(crate) directory: String,
    /// Every rule, live or retired.
    pub(crate) rules: usize,
    /// Retired rules.
    pub(crate) retired: usize,
    /// Rules checked by review.
    pub(crate) review: usize,
    /// Rules with a local gate, partial ones included.
    pub(crate) local: usize,
    /// Local rules whose gate covers part of the rule.
    pub(crate) partial: usize,
    /// Rules whose origin is an incident.
    pub(crate) incident: usize,
    /// Rules whose origin is the owner's direction.
    pub(crate) direction: usize,
    /// Rules whose origin is unrecorded.
    pub(crate) unrecorded: usize,
    /// Rules whose first version is unknown.
    pub(crate) undated: usize,
}

impl From<&Standard> for MigratedPayload {
    fn from(standard: &Standard) -> Self {
        let counts = standard.counts;
        Self {
            id: standard.id.clone(),
            directory: standard.directory.clone(),
            rules: counts.rules,
            retired: counts.retired,
            review: counts.review,
            local: counts.local,
            partial: counts.partial,
            incident: counts.incident,
            direction: counts.direction,
            unrecorded: counts.unrecorded,
            undated: counts.undated,
        }
    }
}

/// One row per standard: its id, its rule count, the check kinds, the
/// origins and how many rules have no known first version.
pub(super) fn to_table(migrated: &MigratePayload) -> Table {
    let mut table = Table::new([
        Column::new("STANDARD"),
        Column::new("RULES"),
        Column::new("REVIEW"),
        Column::new("LOCAL"),
        Column::new("PARTIAL"),
        Column::new("INCIDENT"),
        Column::new("DIRECTION"),
        Column::new("UNRECORDED"),
        Column::new("UNDATED"),
    ]);
    for standard in &migrated.standards {
        table.push([
            Cell::new(standard.id.clone()),
            Cell::new(standard.rules.to_string()),
            Cell::new(standard.review.to_string()),
            Cell::new(standard.local.to_string()),
            Cell::new(standard.partial.to_string()),
            Cell::new(standard.incident.to_string()),
            Cell::new(standard.direction.to_string()),
            Cell::new(standard.unrecorded.to_string()),
            Cell::new(standard.undated.to_string()),
        ]);
    }
    table
}
