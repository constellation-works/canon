//! The `audit` payload and its human view: one row per rule with a script
//! or a finding.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// The counts per rule and the bounded list of findings, as every output
/// mode sees them. The human view is the rows alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AuditPayload {
    /// The root audited, as given.
    pub(crate) root: String,
    /// The vendored directory whose `check.sh` ran.
    pub(crate) path: String,
    /// Each rule with a script or a finding, by standard and number.
    pub(crate) rules: Vec<AuditRule>,
    /// The findings of those rules, by standard, rule, path and line, cut
    /// at `limit`.
    pub(crate) findings: Vec<AuditFinding>,
    /// How many findings the rules hold, listed or not.
    pub(crate) total: usize,
    /// The most findings `findings` lists.
    pub(crate) limit: usize,
    /// Whether `findings` is cut: `total` is above `limit`.
    pub(crate) cut: bool,
    /// Whether the scripts' output was cut or its tail may be missing, so
    /// every count is a lower bound.
    pub(crate) output_cut: bool,
}

/// One rule's count.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AuditRule {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The findings the scripts printed for it.
    pub(crate) findings: usize,
    /// The distinct files they are in.
    pub(crate) files: usize,
    /// The findings `canon.baseline` tolerates for it, over every path.
    pub(crate) baseline: u64,
}

/// One finding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AuditFinding {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The path, relative to the root.
    pub(crate) path: String,
    /// The 1-based line; `null` when the script gave none.
    pub(crate) line: Option<u32>,
    /// What is wrong; empty when the script gave no reason.
    pub(crate) message: String,
}

/// One row per rule: `RULE`, `FINDINGS`, `FILES`, `BASELINE`.
pub(super) fn to_table(audit: &AuditPayload) -> Table {
    let mut table = Table::new([
        Column::new("RULE"),
        Column::new("FINDINGS"),
        Column::new("FILES"),
        Column::new("BASELINE"),
    ]);
    for rule in &audit.rules {
        table.push([
            Cell::new(rule.rule.clone()),
            Cell::new(rule.findings.to_string()),
            Cell::new(rule.files.to_string()),
            Cell::new(rule.baseline.to_string()),
        ]);
    }
    table
}
