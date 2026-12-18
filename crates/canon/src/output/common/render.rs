//! Writing a command's output and warnings through the kit's sink.

use super::error::{report, report_for};
use super::payload::Failure;
use super::payload::{Output, Payload};
use crate::error;
use crate::output::adopt;
use crate::output::amend;
use crate::output::audit;
use crate::output::baseline;
use crate::output::certify;
use crate::output::check;
use crate::output::due;
use crate::output::fetch;
use crate::output::foresight;
use crate::output::health;
use crate::output::inbox;
use crate::output::init;
use crate::output::lint;
use crate::output::migrate;
use crate::output::reindex;
use crate::output::resolve;
use crate::output::setup;
use crate::output::status;
use crate::output::sync;
use crate::output::upkeep;
use canon_core::Error;
use cw_cli::Sink;
use std::fmt::Display;
use std::io::Write;
use std::process::ExitCode;

/// Render the outcome of `command` (`None` before a command runs) and
/// return the process exit code: 0, or the code the failure's kind calls
/// for, from the kit (STD-01 R20).
pub(crate) fn finish<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    outcome: Result<Output, Error>,
    command: Option<&str>,
) -> ExitCode {
    let output = match outcome {
        Ok(output) => output,
        Err(err) => return report_for(sink, &err, command),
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
        Payload::Migrate(migrated) => sink.emit(payload, |_| migrate::to_table(migrated)),
        Payload::Adopt(adopted) => sink.emit(payload, |_| adopt::to_table(adopted)),
        Payload::Amend(amended) => sink.emit(payload, |_| amend::to_table(amended)),
        Payload::Reindex(reindexed) => sink.emit(payload, |_| reindex::to_table(reindexed)),
        Payload::Fetch(fetched) => sink.emit(payload, |_| fetch::to_table(fetched)),
        Payload::Sync(synced) => sink.emit(payload, |_| sync::to_table(synced)),
        Payload::Foresight(listed) => sink.emit(payload, |_| foresight::to_table(listed)),
        Payload::Check(checked) => sink.emit_text(payload, |_| check::to_text(checked)),
        Payload::Resolve(resolved) => sink.emit_text(payload, |_| resolve::to_text(resolved)),
        Payload::Certify(certified) => sink.emit(payload, |_| certify::to_table(certified)),
        Payload::Audit(audited) => sink.emit(payload, |_| audit::to_table(audited)),
        Payload::Baseline(written) => sink.emit(payload, |_| baseline::to_table(written)),
        Payload::Due(listed) => sink.emit_text(payload, |_| due::to_text(listed)),
        Payload::Status(read) => sink.emit(payload, |_| status::to_table(read)),
        Payload::Item(item) => sink.emit_text(payload, |_| inbox::to_text(item)),
        Payload::Inbox(list) => sink.emit(payload, |_| inbox::to_table(list)),
        Payload::Upkeep(pass) => sink.emit_text(payload, |_| upkeep::to_text(pass)),
        Payload::UpkeepKept(kept) => sink.emit_text(payload, |_| upkeep::kept_text(kept)),
        Payload::UpkeepClosed(closed) => sink.emit_text(payload, |_| upkeep::closed_text(closed)),
        Payload::Import(imported) => sink.emit(payload, |_| inbox::import_table(imported)),
        Payload::Health(health) => sink.emit_text(payload, |_| health::to_text(health)),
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
