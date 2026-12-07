//! The `amend` payload and its human view: one row per file written.

use canon_core::app::amend::{Amended, Other, Warning};
use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// A written change as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AmendPayload {
    /// The canon's root, as given.
    pub(crate) dir: String,
    /// The standard, `STD-nn`; `principles` for a canon principle, `canon`
    /// for the renumbering.
    pub(crate) standard: String,
    /// What was done: the op's name.
    pub(crate) op: String,
    /// The rules or principles the change wrote: `Rn`, `Pn` or `CP-n`.
    pub(crate) rules: Vec<String>,
    /// The standard's directory, relative to the root.
    pub(crate) directory: String,
    /// The version at HEAD; 0 for a standard not committed yet.
    pub(crate) from_version: u32,
    /// The version the working tree now holds.
    pub(crate) to_version: u32,
    /// Whether the change joined a version the working tree already held
    /// uncommitted.
    pub(crate) pending: bool,
    /// Every file written, relative to the root.
    pub(crate) files: Vec<String>,
    /// Warnings the change was still written with.
    pub(crate) warnings: Vec<WarningPayload>,
    /// What is owed once the change is reviewed.
    pub(crate) follow_up: Vec<String>,
    /// The other standards the change wrote, for an op that touches more
    /// than one.
    pub(crate) others: Vec<OtherPayload>,
}

impl From<&Amended> for AmendPayload {
    fn from(amended: &Amended) -> Self {
        Self {
            dir: amended.dir.display().to_string(),
            standard: amended.standard.clone(),
            op: amended.op.name().to_owned(),
            rules: amended.rules.clone(),
            directory: amended.directory.clone(),
            from_version: amended.from_version,
            to_version: amended.to_version,
            pending: amended.pending,
            files: amended.files.clone(),
            warnings: amended.warnings.iter().map(WarningPayload::from).collect(),
            follow_up: amended.follow_up.clone(),
            others: amended.others.iter().map(OtherPayload::from).collect(),
        }
    }
}

/// A further standard a change wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct OtherPayload {
    /// The standard, `STD-nn`.
    pub(crate) standard: String,
    /// Its directory, relative to the root.
    pub(crate) directory: String,
    /// Its version at HEAD.
    pub(crate) from_version: u32,
    /// The version the working tree now holds.
    pub(crate) to_version: u32,
}

impl From<&Other> for OtherPayload {
    fn from(other: &Other) -> Self {
        Self {
            standard: other.standard.clone(),
            directory: other.directory.clone(),
            from_version: other.from_version,
            to_version: other.to_version,
        }
    }
}

/// One warning: `over_budget`, with the live rules and the line passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WarningPayload {
    /// The stable code.
    pub(crate) code: &'static str,
    /// The standard's live rules after the change.
    pub(crate) live: usize,
    /// Its `[canon.budget]` line.
    pub(crate) line: u32,
}

impl From<&Warning> for WarningPayload {
    fn from(warning: &Warning) -> Self {
        match warning {
            Warning::OverBudget { live, line } => Self {
                code: warning.code(),
                live: *live,
                line: *line,
            },
        }
    }
}

/// One row per file written, `FILE`.
pub(super) fn to_table(amend: &AmendPayload) -> Table {
    let mut table = Table::new([Column::new("FILE")]);
    for file in &amend.files {
        table.push([Cell::new(file.clone())]);
    }
    table
}
