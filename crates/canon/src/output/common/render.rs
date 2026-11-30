//! Writing a command's output and warnings through the kit's sink.

use super::error::report;
use super::payload::Failure;
use super::payload::{Output, Payload};
use crate::error;
use crate::output::init;
use crate::output::lint;
use crate::output::migrate;
use crate::output::note::{self, ListedNotePayload};
use crate::output::status;
use canon_core::Error;
use cw_cli::Mode;
use cw_cli::Sink;
use std::fmt::Display;
use std::io::Write;
use std::process::ExitCode;

/// Render a command's outcome and return the process exit code: 0, or the
/// code the failure's kind calls for, from the kit (STD-01 R20).
pub(crate) fn finish<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    outcome: Result<Output, Error>,
) -> ExitCode {
    let output = match outcome {
        Ok(output) => output,
        Err(err) => return report(sink, &err),
    };
    if let Err(err) = emit(sink, &output) {
        return report(sink, &err);
    }
    match &output.failure {
        None => ExitCode::SUCCESS,
        Some(Failure::Lint { dir, errors }) => report(sink, &error::lint_failed(dir, *errors)),
        Some(Failure::Migrate { dir, errors }) => {
            report(sink, &error::migrate_unclean(dir, *errors))
        }
    }
}

/// Warnings and the notice to stderr, then the payload to stdout in the
/// sink's mode, then the flush.
fn emit<O: Write, E: Write>(sink: &mut Sink<O, E>, output: &Output) -> Result<(), Error> {
    let Output {
        payload,
        notice,
        warnings,
        skipped: _,
        failure: _,
    } = output;

    for warning in warnings {
        sink.warn(warning);
    }

    if let Some(notice) = notice {
        sink.notice(notice);
    }

    let json = payload.json();
    let emitted = match payload {
        Payload::Status(status) => sink.emit(&json, |_| status::to_table(status)),
        Payload::Notes {
            notes,
            include_body,
            ..
        } => sink.emit(&json, |_| note::list_table(notes, *include_body)),
        // A piped `show` or `add` is the list's one tab-separated line with
        // the body as its last column, the line `list --include-body` prints,
        // so a script reads every field; a terminal or `--format table` gets
        // the detail view.
        Payload::Note(note) if sink.terminal().mode() == Mode::Plain => sink.emit(&json, |_| {
            note::list_table(&[ListedNotePayload::Full(note.clone())], true)
        }),
        Payload::Note(note) => sink.emit_text(&json, |_| note::detail_text(note)),
        Payload::Lint(report) => sink.emit(&json, |_| lint::to_table(report)),
        Payload::Init(created) => sink.emit(&json, |_| init::to_table(created)),
        Payload::Migrate(migrated) => sink.emit(&json, |_| migrate::to_table(migrated)),
    };

    emitted
        .and_then(|()| sink.finish())
        .map_err(error::output_error)
}

/// Print the audit log's warning after the command's own output: the line
/// for a command that already ran could not be written. Fail open
/// (STD-02 R31): it never changes the exit code.
pub(crate) fn audit_warning(sink: &mut Sink, warning: &impl Display) {
    sink.warn(&warning.to_string());
}
