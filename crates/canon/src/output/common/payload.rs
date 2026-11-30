//! The machine-output contract (STD-01 R6, R10, R11).
//!
//! Every rendering — table, tab-separated, JSON — is derived from these
//! structs, so the human and machine views cannot disagree about what exists.
//! The JSON field names and types are a public contract: renaming, removing
//! or retyping one is a breaking change, pinned by the output goldens. This
//! shape is deliberately separate from the store's persisted document.

use crate::output::init::InitPayload;
use crate::output::lint::LintPayload;
use crate::output::migrate::MigratePayload;
use crate::output::status::StatusPayload;
use serde::Serialize;

use crate::output::note::{ListPayload, ListedNotePayload, NotePayload, SkippedRecord};

/// What a command produced, before rendering: the payload for stdout and
/// the lines for stderr.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Output {
    /// What goes to stdout.
    pub(crate) payload: Payload,
    /// One stderr line, printed in every mode when present (STD-01 R12):
    /// for a write, the record and the file it went to (R30); for a list,
    /// what was searched when nothing matched (R16) or that it was cut
    /// (R34).
    pub(crate) notice: Option<String>,
    /// One stderr warning per bad record isolated while reading the store.
    pub(crate) warnings: Vec<String>,
    /// Structured skipped records not already carried by a list payload,
    /// surfaced in MCP tool results alongside the payload.
    pub(crate) skipped: Vec<SkippedRecord>,
    /// Why the command line exits 1 after printing the payload: a report
    /// that found errors (STD-01 R20). An MCP tool returns the payload alone.
    pub(crate) failure: Option<Failure>,
}

impl Output {
    /// `payload` with no notice and no warning.
    pub(crate) fn new(payload: Payload) -> Self {
        Self {
            payload,
            notice: None,
            warnings: Vec::new(),
            skipped: Vec::new(),
            failure: None,
        }
    }
}

/// A failure the payload itself reports, raised after it is printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// A lint of the canon in `dir` found `errors` errors.
    Lint {
        /// The directory the canon was read from.
        dir: String,
        /// How many errors the lint found.
        errors: usize,
    },
    /// The canon in `dir`, migrated, would have `errors` lint errors, so
    /// nothing was written.
    Migrate {
        /// The root the canon was read from.
        dir: String,
        /// How many errors the lint of the migrated canon found.
        errors: usize,
    },
}

/// The payload a command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Payload {
    /// The store's status.
    Status(StatusPayload),
    /// A list of notes.
    Notes {
        /// The notes returned, in order.
        notes: Vec<ListedNotePayload>,
        /// How many matched before the limit; more than `notes.len()` when
        /// the list was cut.
        total: usize,
        /// Whether `--include-body` asked for note bodies in the result.
        include_body: bool,
        /// The records skipped because they could not be read.
        skipped: Vec<SkippedRecord>,
    },
    /// A single note (`show`, `add`).
    Note(NotePayload),
    /// A lint of a canon.
    Lint(LintPayload),
    /// A started canon.
    Init(InitPayload),
    /// The files a migration wrote.
    Migrate(MigratePayload),
}

impl Payload {
    /// What `--json` prints for this payload, and what an MCP tool returns:
    /// one value, so the two surfaces cannot disagree (STD-01 R6, R10).
    pub(crate) fn json(&self) -> Json<'_> {
        match self {
            Self::Status(status) => Json::Status(status),
            Self::Notes {
                notes,
                total,
                include_body: _,
                skipped,
            } => Json::Notes(ListPayload {
                notes,
                total: *total,
                truncated: notes.len() < *total,
                warnings: skipped,
            }),
            Self::Note(note) => Json::Note(note),
            Self::Lint(lint) => Json::Lint(lint),
            Self::Init(init) => Json::Init(init),
            Self::Migrate(migrate) => Json::Migrate(migrate),
        }
    }
}

/// A payload's machine form: each variant serializes as its own shape.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum Json<'a> {
    /// The status object.
    Status(&'a StatusPayload),
    /// The list envelope (STD-01 R34).
    Notes(ListPayload<'a>),
    /// One note.
    Note(&'a NotePayload),
    /// A lint's report.
    Lint(&'a LintPayload),
    /// The files a started canon wrote.
    Init(&'a InitPayload),
    /// The standards a migration wrote an index for.
    Migrate(&'a MigratePayload),
}
