//! The `sync` payload and its human views: one row per vendored standard,
//! or for a dry run what needs a decision and what comes along.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;
use std::fmt::Write as _;

/// A sync as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncPayload {
    /// Whether nothing was written, and the rest says what a sync would do.
    pub(crate) dry_run: bool,
    /// The root synced, as given.
    pub(crate) root: String,
    /// The canon's URL.
    pub(crate) url: String,
    /// The canon's name.
    pub(crate) name: String,
    /// The commit vendored.
    pub(crate) commit: String,
    /// When the mirror that confirmed the commit was last fetched; `null` when
    /// the canon's URL was asked.
    pub(crate) fetched: Option<String>,
    /// The vendored directory.
    pub(crate) path: String,
    /// The file holding the managed block, links followed.
    pub(crate) instruction_file: String,
    /// Each vendored standard.
    pub(crate) standards: Vec<SyncStandard>,
    /// Retired standards removed from the declaration and their rule destinations.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) retirements: Vec<String>,
    /// The same retirements for the dry run's text, one per standard.
    #[serde(skip)]
    pub(crate) retired: Vec<SyncRetired>,
    /// Each file and directory removed.
    pub(crate) removed: Vec<String>,
    /// How many files were written.
    pub(crate) written: usize,
    /// Each file written.
    pub(crate) written_files: Vec<String>,
    /// The changelog entries between the old pins and the new.
    pub(crate) changelog: Vec<SyncChangelog>,
    /// The check scripts added, changed or removed.
    pub(crate) scripts: Vec<SyncScript>,
    /// The deviations whose rule changed since they were decided.
    pub(crate) deviations: Vec<SyncDeviation>,
    /// The rules that are new, changed, newly binding, reworded or retired.
    pub(crate) rules: Vec<SyncRule>,
}

/// One declared standard the canon retired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SyncRetired {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Each of its rules with where it went.
    pub(crate) rules: Vec<(String, String)>,
}

/// One rule the sync brings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncRule {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// `new`, `changed`, `now_applies`, `editorial` or `retired`.
    pub(crate) change: &'static str,
    /// `MUST`, `SHOULD` or `MAY`; `null` when its text uses none.
    pub(crate) level: Option<&'static str>,
    /// `portable`, `local` or `review`; `null` when `rules.toml` does not say.
    pub(crate) check: Option<&'static str>,
    /// Whether somebody has to compare the repository with it.
    pub(crate) needs_decision: bool,
    /// Why, in one line.
    pub(crate) reason: String,
    /// Whether it is new, changed or newly binding and a script checks all
    /// of it, for the dry run's text.
    #[serde(skip)]
    pub(crate) scripted: bool,
}

/// One vendored standard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncStandard {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Its version now.
    pub(crate) version: u32,
    /// Its version before, when it was vendored.
    pub(crate) from: Option<u32>,
}

/// One changelog entry between the pins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncChangelog {
    /// `STD-nn`.
    pub(crate) id: String,
    /// The version it is for.
    pub(crate) version: u32,
    /// Its text.
    pub(crate) text: String,
}

/// One check script added, changed or removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncScript {
    /// Its path under the vendored directory.
    pub(crate) path: String,
    /// `added`, `changed` or `removed`.
    pub(crate) change: String,
}

/// One deviation whose rule changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SyncDeviation {
    /// The rule as cited.
    pub(crate) rule: String,
    /// Where the decision is.
    pub(crate) decision: String,
    /// The version the rule last changed in.
    pub(crate) version: u32,
}

/// What a dry run found, in two groups:
///
/// ```text
/// Needs a decision (2)
///   STD-02 §R3  changed  SHOULD  no script checks it; compare ...
///   STD-02@1 §R1  deviation  its rule changed in v2; re-read docs/d.md#x
/// Comes along
///   Standards (1)
///     STD-02  v1 -> v2
///   Changelog (1)
///     STD-02  v2  - v2 (2026-04-01): changed R3.
///   New and changed rules a script checks (1)
///     STD-02 §R1  changed  MUST  checks/todo-item.sh checks it
/// ```
pub(super) fn preview_text(sync: &SyncPayload) -> String {
    let mut decisions: Vec<String> = sync
        .rules
        .iter()
        .filter(|rule| rule.needs_decision)
        .map(rule_line)
        .collect();
    decisions.extend(sync.deviations.iter().map(|deviation| {
        format!(
            "{}  deviation  its rule changed in v{}; re-read {}",
            deviation.rule, deviation.version, deviation.decision
        )
    }));
    decisions.extend(sync.retired.iter().map(|retired| {
        let went: Vec<String> = retired
            .rules
            .iter()
            .map(|(rule, to)| format!("{rule}: {to}"))
            .collect();
        let went = if went.is_empty() {
            "the canon names no rule of it".to_owned()
        } else {
            went.join("; ")
        };
        format!("{}  retired  its rules moved or ended: {went}", retired.id)
    }));
    let standards: Vec<String> = sync
        .standards
        .iter()
        .map(|standard| match standard.from {
            Some(from) => format!("{}  v{from} -> v{}", standard.id, standard.version),
            None => format!("{}  v{}  newly vendored", standard.id, standard.version),
        })
        .collect();
    let changelog: Vec<String> = sync
        .changelog
        .iter()
        .map(|entry| {
            let mut lines = entry
                .text
                .lines()
                .map(str::trim_end)
                .filter(|line| !line.trim().is_empty());
            let first = lines.next().map_or("", str::trim);
            let mut item = if first.is_empty() {
                format!("{}  v{}", entry.id, entry.version)
            } else {
                format!("{}  v{}  {first}", entry.id, entry.version)
            };
            for line in lines {
                let _infallible = write!(item, "\n    {line}");
            }
            item
        })
        .collect();
    let along = |keep: fn(&SyncRule) -> bool| -> Vec<String> {
        sync.rules
            .iter()
            .filter(|rule| !rule.needs_decision && keep(rule))
            .map(rule_line)
            .collect()
    };
    let scripts: Vec<String> = sync
        .scripts
        .iter()
        .map(|script| format!("{}/{}  {}", sync.path, script.path, script.change))
        .collect();
    let mut out = String::new();
    list(&mut out, "", "Needs a decision", &decisions);
    out.push_str("Comes along\n");
    for (title, lines) in [
        ("Standards", standards),
        ("Changelog", changelog),
        (
            "New and changed rules a script checks",
            along(|rule| rule.scripted),
        ),
        (
            "New and changed rules that do not apply here",
            along(|rule| !rule.scripted && !matches!(rule.change, "editorial" | "retired")),
        ),
        (
            "Editorial changes",
            along(|rule| rule.change == "editorial"),
        ),
        ("Retired rules", along(|rule| rule.change == "retired")),
        ("Check scripts", scripts),
        ("Files written", sync.written_files.clone()),
        ("Files removed", sync.removed.clone()),
    ] {
        list(&mut out, "  ", title, &lines);
    }
    out
}

/// One rule as a line: its citation, how it differs, its keyword and why it
/// is in its group.
fn rule_line(rule: &SyncRule) -> String {
    format!(
        "{}  {}  {}  {}",
        rule.rule,
        rule.change,
        rule.level.unwrap_or("-"),
        rule.reason
    )
}

/// `title` with the number of `lines`, then each of them one step deeper
/// than `indent`.
fn list(out: &mut String, indent: &str, title: &str, lines: &[String]) {
    let _infallible = writeln!(out, "{indent}{title} ({})", lines.len());
    for line in lines {
        let _infallible = writeln!(out, "{indent}  {line}");
    }
}

/// One row per vendored standard: `STANDARD`, `VERSION`, `FROM`.
pub(super) fn to_table(sync: &SyncPayload) -> Table {
    let mut table = Table::new([
        Column::new("STANDARD"),
        Column::new("VERSION"),
        Column::new("FROM"),
    ]);
    for standard in &sync.standards {
        table.push([
            Cell::new(standard.id.clone()),
            Cell::new(standard.version.to_string()),
            Cell::new(
                standard
                    .from
                    .map_or_else(|| "-".to_owned(), |from| from.to_string()),
            ),
        ]);
    }
    table
}
