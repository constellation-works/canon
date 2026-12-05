//! The `upkeep` payloads and their human views: a pass's candidates by
//! kind, a kept rule, and a closed pass's line.

use serde::Serialize;
use std::fmt::Write as _;

/// A pass's candidates as every output mode sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct UpkeepPayload {
    /// The canon repository's root, as given.
    pub(crate) dir: String,
    /// The canon commit read.
    pub(crate) commit: String,
    /// The commit of the last pass; `null` before the first.
    pub(crate) since: Option<String>,
    /// Normative changes since the last pass; `null` in a shallow clone.
    pub(crate) changes: Option<u32>,
    /// Each declared adopter not read, and why.
    pub(crate) unread: Vec<UpkeepUnread>,
    /// Inbox rows that could not be read and were left out.
    pub(crate) inbox_bad: usize,
    /// Each kind, in the design's order.
    pub(crate) kinds: Vec<UpkeepKind>,
}

/// A declared adopter the pass could not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct UpkeepUnread {
    /// Its name.
    pub(crate) name: String,
    /// Why, as `status` says it: `not_cloned`, `ref_unavailable`,
    /// `not_adopting` or `unreadable`.
    pub(crate) reason: &'static str,
    /// The reader's code of an unreadable one; else `null`.
    pub(crate) error: Option<&'static str>,
}

/// One kind's candidates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct UpkeepKind {
    /// `unused`, `unproven`, `contested`, `overlapping` or `missed`.
    pub(crate) kind: &'static str,
    /// Whether it was computed; `false` lists no candidates, which never
    /// means there are none.
    pub(crate) computed: bool,
    /// The absent sources, `inbox` or `adopters`: for a kind not computed,
    /// why; for a computed one, the criterion left out.
    pub(crate) missing: Vec<&'static str>,
    /// The candidates.
    pub(crate) candidates: Vec<UpkeepCandidate>,
}

/// One candidate: a rule, or a pair of rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum UpkeepCandidate {
    /// One rule.
    Rule(UpkeepRule),
    /// Two rules that overlap.
    Pair {
        /// The first rule, in canon order.
        first: UpkeepRule,
        /// The second.
        second: UpkeepRule,
        /// `wording` or `citation`.
        by: &'static str,
        /// Words both hold, or commit messages citing both.
        shared: u32,
        /// Words either holds, or commit messages citing either.
        union: u32,
    },
}

/// A rule a candidate names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct UpkeepRule {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// `portable`, `local` or `review`.
    pub(crate) check: &'static str,
    /// Why it exists: `incident`, `direction`, `foresight`, `seeded` or
    /// `unrecorded`.
    pub(crate) origin: &'static str,
}

/// A kept rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct UpkeepKeptPayload {
    /// The canon's root, as given.
    pub(crate) dir: String,
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The date written.
    pub(crate) date: String,
    /// The reason written.
    pub(crate) reason: String,
    /// Whether an earlier `kept` was replaced.
    pub(crate) replaced: bool,
    /// The file written, relative to the root.
    pub(crate) file: String,
}

/// A closed pass.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct UpkeepClosedPayload {
    /// The canon's root, as given.
    pub(crate) dir: String,
    /// The file appended to, relative to the root.
    pub(crate) file: String,
    /// The line appended.
    pub(crate) line: String,
    /// Normative changes since the last pass.
    pub(crate) changes: u32,
    /// Rules retired without a merge.
    pub(crate) retired: u32,
    /// Rules retired into another.
    pub(crate) merged: u32,
    /// `review` rules given a gate.
    pub(crate) gated: u32,
    /// Rules kept.
    pub(crate) kept: u32,
}

/// Each kind as a block: a heading with its count, or why it was not
/// computed, then one line per candidate:
///
/// ```text
/// OVERLAPPING (1)
///   STD-09 §R12 ~ STD-09 §R17  wording 6/11
/// UNUSED: not computed (no inbox)
/// ```
pub(super) fn to_text(pass: &UpkeepPayload) -> String {
    let mut out = String::new();
    for kind in &pass.kinds {
        let name = kind.kind.to_uppercase();
        if !kind.computed {
            let _infallible = writeln!(
                out,
                "{name}: not computed (no {})",
                kind.missing.join(", no ")
            );
            continue;
        }
        let _infallible = write!(out, "{name} ({})", kind.candidates.len());
        if !kind.missing.is_empty() {
            let _infallible = write!(out, ", without {}", kind.missing.join(", "));
        }
        out.push('\n');
        for candidate in &kind.candidates {
            match candidate {
                UpkeepCandidate::Rule(rule) => {
                    let _infallible =
                        writeln!(out, "  {}  {} {}", rule.rule, rule.check, rule.origin);
                }
                UpkeepCandidate::Pair {
                    first,
                    second,
                    by,
                    shared,
                    union,
                } => {
                    let _infallible = writeln!(
                        out,
                        "  {} ~ {}  {by} {shared}/{union}",
                        first.rule, second.rule
                    );
                }
            }
        }
    }
    out
}

/// The kept rule as one line.
pub(super) fn kept_text(kept: &UpkeepKeptPayload) -> String {
    format!("{} kept on {}: {}\n", kept.rule, kept.date, kept.reason)
}

/// The closed pass as its line.
pub(super) fn closed_text(closed: &UpkeepClosedPayload) -> String {
    format!("{}\n", closed.line)
}
