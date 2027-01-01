//! Writing a command's output and warnings through the kit's sink.

use canon_core::Error;
use cw_cli::Sink;
use std::fmt::Display;
use std::io::Write;
use std::process::ExitCode;

use super::error::{report, report_for};
use super::payload::Failure;
use super::payload::{Output, Payload};
use crate::error;
use crate::output::adopt;
use crate::output::amend;
use crate::output::baseline;
use crate::output::check;
use crate::output::fetch;
use crate::output::inbox;
use crate::output::init;
use crate::output::lint;
use crate::output::resolve;
use crate::output::setup;
use crate::output::status;
use crate::output::sync;

/// Render the outcome of `command` (`None` before a command runs) and
/// return the process exit code: 0, or the code the failure's kind calls
/// for, from the kit (STD-01 R20). `warnings` are written to stderr in
/// every mode before either the output or the error (STD-01 R35).
pub(crate) fn finish<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    outcome: Result<Output, Error>,
    command: Option<&str>,
    warnings: &[&str],
) -> ExitCode {
    for warning in warnings {
        sink.warn(warning);
    }
    let output = match outcome {
        Ok(output) => output,
        Err(err) => return report_for(sink, &err, command),
    };
    if let Err(err) = emit(sink, &output) {
        return report(sink, &err);
    }
    match &output.failure {
        None => ExitCode::SUCCESS,
        Some(Failure::Import {
            kind,
            code,
            message,
        }) => report(sink, &error::import_stopped(*kind, code, message)),
        Some(Failure::Lint {
            dir,
            errors,
            adopter,
        }) => report(sink, &error::lint_failed(dir, *errors, *adopter)),
        Some(Failure::Check { path, finding }) => {
            report(sink, &error::check_failed(path, finding.as_deref()))
        }
        Some(Failure::CheckCannotRun { path, why }) => {
            report(sink, &error::check_cannot_run(path, why))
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
        failure: _,
    } = output;

    for warning in warnings {
        sink.warn(warning);
    }

    if let Some(notice) = notice {
        sink.notice(notice);
    }

    let emitted = match payload {
        Payload::Lint(report) => sink.emit(payload, |_| lint::to_table(report)),
        Payload::Init(created) => sink.emit(payload, |_| init::to_table(created)),
        Payload::Adopt(adopted) => sink.emit(payload, |_| adopt::to_table(adopted)),
        Payload::AdoptList(listed) => sink.emit(payload, |_| adopt::list_table(listed)),
        Payload::Amend(amended) => sink.emit(payload, |_| amend::to_table(amended)),
        Payload::Fetch(fetched) => sink.emit(payload, |_| fetch::to_table(fetched)),
        Payload::Sync(synced) if synced.dry_run => {
            sink.emit_text(payload, |_| sync::preview_text(synced))
        }
        Payload::Sync(synced) => sink.emit(payload, |_| sync::to_table(synced)),
        Payload::Check(checked) => sink.emit_text(payload, |_| check::to_text(checked)),
        Payload::CheckByRule(report) => sink.emit(payload, |_| check::by_rule_table(report)),
        Payload::Resolve(resolved) => sink.emit_text(payload, |_| resolve::to_text(resolved)),
        Payload::Baseline(written) => sink.emit(payload, |_| baseline::to_table(written)),
        Payload::Status(read) => sink.emit(payload, |_| status::to_table(read)),
        Payload::Item(item) => sink.emit_text(payload, |_| inbox::to_text(item)),
        Payload::Inbox(list) => sink.emit(payload, |_| inbox::to_table(list)),
        Payload::Import(imported) => sink.emit(payload, |_| inbox::import_table(imported)),
        Payload::Setup(setup) => sink.emit(payload, |_| setup::to_table(setup)),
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
