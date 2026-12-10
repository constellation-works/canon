//! The `baseline` payload and its human view: one row per entry the file
//! holds, then one per entry removed.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// What a baseline rewrite left in the file, as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BaselinePayload {
    /// The root whose baseline was rewritten, as given.
    pub(crate) root: String,
    /// The file, relative to the root.
    pub(crate) file: String,
    /// The rule admitted at its current counts, `STD-nn §Rn`; `null` when
    /// none was.
    pub(crate) admitted: Option<String>,
    /// Each entry the file holds, in the file's order.
    pub(crate) entries: Vec<BaselineEntry>,
    /// Each entry removed, in the file's order.
    pub(crate) removed: Vec<BaselineRemoved>,
    /// Whether the file changed: written, created or removed.
    pub(crate) changed: bool,
}

/// One entry the file holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BaselineEntry {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The path, relative to the root.
    pub(crate) path: String,
    /// The findings the path may keep.
    pub(crate) count: u64,
    /// The count before; `null` for an entry the admitted rule added.
    pub(crate) was: Option<u64>,
}

/// One entry removed: its path has no finding of its rule left.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BaselineRemoved {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The path, relative to the root.
    pub(crate) path: String,
    /// The count it held.
    pub(crate) was: u64,
}

/// One row per entry, then one per entry removed, at a count of 0: `RULE`,
/// `PATH`, `COUNT`, `WAS` (`-` for an entry added).
pub(super) fn to_table(baseline: &BaselinePayload) -> Table {
    let mut table = Table::new([
        Column::new("RULE"),
        Column::new("PATH"),
        Column::new("COUNT"),
        Column::new("WAS"),
    ]);
    for entry in &baseline.entries {
        table.push([
            Cell::new(entry.rule.clone()),
            Cell::new(entry.path.clone()),
            Cell::new(entry.count.to_string()),
            Cell::new(
                entry
                    .was
                    .map_or_else(|| "-".to_owned(), |was| was.to_string()),
            ),
        ]);
    }
    for entry in &baseline.removed {
        table.push([
            Cell::new(entry.rule.clone()),
            Cell::new(entry.path.clone()),
            Cell::new("0".to_owned()),
            Cell::new(entry.was.to_string()),
        ]);
    }
    table
}
