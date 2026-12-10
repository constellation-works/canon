//! The `due` payload and its human view: each standard's totals, then the
//! batch of due files, then the rules the batch is read against.

use canon_core::app::resolve::Deviation;
use serde::Serialize;
use std::fmt::Write as _;

/// The ledgers' totals and a batch of due files, as every output mode sees
/// them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DuePayload {
    /// The root read, as given.
    pub(crate) root: String,
    /// Whether the clone is shallow, so the batch is ordered by path alone.
    pub(crate) shallow: bool,
    /// The file bound the batch was picked under.
    pub(crate) limit: usize,
    /// The line bound the batch was picked under.
    pub(crate) lines: usize,
    /// Each standard read, by number.
    pub(crate) standards: Vec<DueStandard>,
    /// The batch, in reading order.
    pub(crate) batch: Vec<DueFile>,
}

/// One standard's totals and the rules its batch files are read against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DueStandard {
    /// `STD-nn`.
    pub(crate) id: String,
    /// The pinned version.
    pub(crate) version: u32,
    /// Files bound with a rule set to read.
    pub(crate) bound: usize,
    /// Rows that hold and are clean.
    pub(crate) clean: usize,
    /// Rows that hold and are open.
    pub(crate) open: usize,
    /// Files due.
    pub(crate) due: usize,
    /// The rule set of the batch's files, by number.
    pub(crate) rules: Vec<DueRule>,
}

/// One rule of a rule set, as `canon resolve` indexes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DueRule {
    /// `Rn`.
    pub(crate) id: String,
    /// Its first sentence.
    pub(crate) text: String,
    /// `local` or `review`.
    pub(crate) check: Option<&'static str>,
    /// Whether its local gate covers only part of it.
    pub(crate) partial: bool,
    /// The adopter's deviation on it, when one applies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) deviation: Option<Deviation>,
}

/// One file of the batch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DueFile {
    /// The file, relative to the root.
    pub(crate) path: String,
    /// Its line count.
    pub(crate) lines: usize,
    /// The day, UTC, of the last commit that changed it; `null` in a
    /// shallow clone or when no commit has.
    pub(crate) changed: Option<String>,
    /// What it owes each standard it is due for.
    pub(crate) standards: Vec<DueOwed>,
}

/// What one file owes one standard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DueOwed {
    /// `STD-nn`.
    pub(crate) standard: String,
    /// `no_row`, `content`, `version` or `rules`.
    pub(crate) reason: &'static str,
    /// Whether the whole rule set is due, not only the rules added or
    /// changed since the row.
    pub(crate) all: bool,
    /// The rules to read, each `Rn`.
    pub(crate) rules: Vec<String>,
}

/// The totals, one line per standard; the batch, one line per file and one
/// per standard it owes; then each standard's rules.
pub(super) fn to_text(due: &DuePayload) -> String {
    let mut out = String::new();
    for standard in &due.standards {
        let _infallible = writeln!(
            out,
            "{}@{}  {} bound, {} clean, {} open, {} due",
            standard.id,
            standard.version,
            standard.bound,
            standard.clean,
            standard.open,
            standard.due
        );
    }
    let total: usize = due.batch.iter().map(|file| file.lines).sum();
    let _infallible = writeln!(
        out,
        "\nbatch: {} file(s), {total} line(s), within {} file(s) and {} line(s)",
        due.batch.len(),
        due.limit,
        due.lines
    );
    for file in &due.batch {
        let changed = file.changed.as_deref().unwrap_or("-");
        let _infallible = writeln!(
            out,
            "  {}  {} line(s), changed {changed}",
            file.path, file.lines
        );
        for owed in &file.standards {
            let rules = if owed.all {
                "all".to_owned()
            } else {
                owed.rules.join(", ")
            };
            let _infallible = writeln!(
                out,
                "    {}: {}; read {rules}",
                owed.standard,
                owed.reason.replace('_', " ")
            );
        }
    }
    for standard in due
        .standards
        .iter()
        .filter(|standard| !standard.rules.is_empty())
    {
        let _infallible = writeln!(out, "\n{}@{} rules", standard.id, standard.version);
        for rule in &standard.rules {
            let check = match (rule.check, rule.partial) {
                (Some(check), true) => format!("{check}+"),
                (Some(check), false) => check.to_owned(),
                (None, _) => "-".to_owned(),
            };
            let _infallible = writeln!(out, "  {:<4} {:<8} {}", rule.id, check, rule.text);
            if let Some(deviation) = &rule.deviation {
                let scope = deviation
                    .scope
                    .as_ref()
                    .map_or_else(String::new, |scope| format!(" ({scope})"));
                let _infallible =
                    writeln!(out, "    {}{scope}: {}", deviation.kind, deviation.decision);
            }
        }
    }
    out
}
