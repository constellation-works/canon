//! The `lint` payload and its human view: one row per problem, the table the
//! kit's sink renders in table mode and as tab-separated lines otherwise.

use canon_core::format::lint::{Problem, Report, Severity, Standard};
use cw_cli::{Cell, Column, Role, Table};
use serde::Serialize;

/// A lint as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LintPayload {
    /// The directory the canon was read from, as given.
    pub(crate) dir: String,
    /// The full commit id it was read at; `null` for the working tree.
    pub(crate) commit: Option<String>,
    /// Whether the canon has no error; a warning does not fail it.
    pub(crate) ok: bool,
    /// How many problems are errors.
    pub(crate) error_count: usize,
    /// How many problems are warnings; a note is counted in neither.
    pub(crate) warning_count: usize,
    /// Every standard the lint read, in directory order.
    pub(crate) standards: Vec<StandardPayload>,
    /// Every problem, in the order the lint found them.
    pub(crate) problems: Vec<ProblemPayload>,
}

impl LintPayload {
    /// The payload for a lint of `dir` at `commit`.
    pub(crate) fn new(dir: String, commit: Option<String>, report: &Report) -> Self {
        let problems: Vec<ProblemPayload> =
            report.problems.iter().map(ProblemPayload::from).collect();
        let error_count = problems
            .iter()
            .filter(|problem| problem.severity == "error")
            .count();
        Self {
            dir,
            commit,
            ok: error_count == 0,
            error_count,
            warning_count: problems
                .iter()
                .filter(|problem| problem.severity == "warning")
                .count(),
            standards: report.standards.iter().map(StandardPayload::from).collect(),
            problems,
        }
    }
}

/// One standard the lint read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StandardPayload {
    /// The id from its frontmatter, or its directory's when that is missing.
    pub(crate) id: String,
    /// Its directory, beneath the canon's `path`.
    pub(crate) directory: String,
    /// Its version; `null` when the frontmatter has none.
    pub(crate) version: Option<u32>,
    /// Its title; `null` when the frontmatter has none.
    pub(crate) title: Option<String>,
    /// How many of its rules are live.
    pub(crate) live: usize,
}

impl From<&Standard> for StandardPayload {
    fn from(standard: &Standard) -> Self {
        Self {
            id: standard.id.clone(),
            directory: standard.directory.clone(),
            version: standard.version,
            title: standard.title.clone(),
            live: standard.live,
        }
    }
}

/// One problem: where, which code, how severe and what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProblemPayload {
    /// The standard it is in, or `canon` for the declaration.
    pub(crate) standard: String,
    /// Its stable code (docs/format.md §8).
    pub(crate) code: &'static str,
    /// `error`, `warning` or `note`.
    pub(crate) severity: &'static str,
    /// One line naming the file and what is wrong.
    pub(crate) message: String,
}

impl From<&Problem> for ProblemPayload {
    fn from(problem: &Problem) -> Self {
        Self {
            standard: problem.standard.clone(),
            code: problem.code,
            severity: severity_label(problem.severity),
            message: problem.message.clone(),
        }
    }
}

/// The label every output view spells a lint `severity` with: `error`,
/// `warning` or `note`.
pub(crate) fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Note => "note",
    }
}

/// One row per problem, `STANDARD  SEVERITY  CODE  MESSAGE`.
pub(super) fn to_table(lint: &LintPayload) -> Table {
    let mut table = Table::new([
        Column::new("STANDARD"),
        Column::new("SEVERITY"),
        Column::new("CODE"),
        Column::new("MESSAGE").truncatable(),
    ]);
    for problem in &lint.problems {
        let role = if problem.severity == "error" {
            Role::Error
        } else {
            Role::Warn
        };
        table.push([
            Cell::new(problem.standard.clone()),
            Cell::new(problem.severity).role(role),
            Cell::new(problem.code),
            Cell::new(problem.message.clone()),
        ]);
    }
    table
}
