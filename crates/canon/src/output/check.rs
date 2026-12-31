//! The `check` payload and its human view: what the script printed, then
//! each pin's distance from the canon; or with `--by-rule`, one row per rule
//! with a script or a finding.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;
use std::fmt::Write as _;

/// A check as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckPayload {
    /// The root checked, as given.
    pub(crate) root: String,
    /// The vendored directory.
    pub(crate) path: String,
    /// The script's exit code; `null` when it did not exit on its own.
    pub(crate) exit: Option<i32>,
    /// What it printed, stdout lines then stderr lines, one entry per line.
    pub(crate) lines: Vec<String>,
    /// The canon commit the pins were measured against; `null` when no
    /// canon is reachable.
    pub(crate) canon: Option<CheckCanon>,
    /// Each pin, measured; empty without a canon.
    pub(crate) standards: Vec<CheckStandard>,
    /// The baseline compared with the base commit's; `null` without
    /// `--base`.
    pub(crate) base: Option<CheckBase>,
    /// Problems in the `[adopt]` declaration and the files beside it, as
    /// `canon lint` reports them; empty when nothing is wrong.
    pub(crate) declaration: Vec<CheckDeclaration>,
}

/// One problem in the adopter's declaration or the files beside it, as
/// `canon lint` reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckDeclaration {
    /// `error`, `warning` or `note`.
    pub(crate) severity: &'static str,
    /// Its stable lint code (docs/format.md §8, §9.9).
    pub(crate) code: &'static str,
    /// One line naming the file and what is wrong.
    pub(crate) message: String,
}

/// The baseline compared with the base commit's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckBase {
    /// The base, as given.
    pub(crate) rev: String,
    /// The full commit id it names.
    pub(crate) commit: String,
    /// Each entry new or higher than at the base that a moved pin admits.
    pub(crate) admitted: Vec<CheckRaised>,
}

/// A baseline entry new or higher than at the base commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckRaised {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The path, relative to the root.
    pub(crate) path: String,
    /// Its count in the working tree, saturated at the largest `u64` when
    /// the exact count the baseline holds is past it.
    pub(crate) count: u64,
    /// Its count at the base, saturated the same way; `null` when it had
    /// no entry.
    pub(crate) was: Option<u64>,
}

/// The canon commit measured against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckCanon {
    /// The canon's URL.
    pub(crate) url: String,
    /// The full commit id.
    pub(crate) commit: String,
}

/// One pin, measured.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckStandard {
    /// `STD-nn`.
    pub(crate) id: String,
    /// The pinned version.
    pub(crate) pinned: u32,
    /// The version at the canon commit; `null` when it has none.
    pub(crate) current: Option<u32>,
    /// `current`, `behind`, `inapplicable`, `editorial`, `ahead`, `missing` or
    /// `unreadable`.
    pub(crate) distance: String,
}

/// The counts per rule and the bounded list of findings from `--by-rule`, as
/// every output mode sees them. The human view is the rows alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckByRulePayload {
    /// The root checked, as given.
    pub(crate) root: String,
    /// The vendored directory whose `check.sh` ran.
    pub(crate) path: String,
    /// Each rule with a script or a finding, by standard and number.
    pub(crate) rules: Vec<CheckRule>,
    /// The findings of those rules, by standard, rule, path and line, cut
    /// at `limit`.
    pub(crate) findings: Vec<CheckFinding>,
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
pub(crate) struct CheckRule {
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
pub(crate) struct CheckFinding {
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
pub(super) fn by_rule_table(report: &CheckByRulePayload) -> Table {
    let mut table = Table::new([
        Column::new("RULE"),
        Column::new("FINDINGS"),
        Column::new("FILES"),
        Column::new("BASELINE"),
    ]);
    for rule in &report.rules {
        table.push([
            Cell::new(rule.rule.clone()),
            Cell::new(rule.findings.to_string()),
            Cell::new(rule.files.to_string()),
            Cell::new(rule.baseline.to_string()),
        ]);
    }
    table
}

/// The script's lines, then, with a canon, one line per pin:
/// `STD-nn  v<pinned>  v<current>  <distance>`, then, with a base, one line
/// for the comparison and one per entry a moved pin admitted.
pub(super) fn to_text(check: &CheckPayload) -> String {
    let mut text = check.lines.join("\n");
    if let Some(canon) = &check.canon {
        let _ = write!(text, "\n\nagainst {} at {}:", canon.url, canon.commit);
        for standard in &check.standards {
            let current = standard
                .current
                .map_or_else(|| "-".to_owned(), |version| format!("v{version}"));
            let _ = write!(
                text,
                "\n  {}  v{}  {current}  {}",
                standard.id, standard.pinned, standard.distance
            );
        }
    }
    if let Some(base) = &check.base {
        let _ = write!(
            text,
            "\n\ncanon.baseline against {} at {}: not raised",
            base.rev, base.commit
        );
        for entry in &base.admitted {
            let was = entry
                .was
                .map_or_else(|| "new".to_owned(), |was| format!("was {was}"));
            let _ = write!(
                text,
                "\n  admitted  {}  {}  {} ({was})",
                entry.rule, entry.path, entry.count
            );
        }
    }
    text
}
