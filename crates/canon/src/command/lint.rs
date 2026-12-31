//! The `lint` command: whether a canon follows the format. The handler maps
//! the arguments to the `lint` app's `Command`, calls `app::lint::exec`, and
//! turns the `Outcome` into a payload (STD-02 R2).

use canon_core::app::lint::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

use crate::output::{Failure, LintPayload, Output, Payload};

pub(super) const LINT_EXAMPLES: &str = "\
Examples:
  canon lint
  canon lint ../my-canon
  canon lint --rev HEAD
  canon lint --json | jq '.problems[] | select(.severity == \"error\")'

Each problem is one row: the standard, error, warning or note, a stable code
and one line. A warning or a note does not fail the lint. Exits 1 when any
error is found.";

/// Arguments to `lint`, and the `lint` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct LintArgs {
    /// The directory holding the canon's canon.toml; with --rev, the
    /// repository's root
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "super::here")]
    pub(crate) dir: PathBuf,
    /// Read the canon at this branch, tag or commit id [default: the working tree]
    #[arg(long, value_name = "REV")]
    #[serde(default)]
    pub(crate) rev: Option<String>,
}

/// Run `lint` through the `lint` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the (empty) audit record.
pub(super) fn run<R>(
    args: LintArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = lint::Command::Canon {
        dir: args.dir,
        rev: args.rev,
    };
    let (outcome, audit) = lint::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders: a notice
/// when nothing is wrong (STD-01 R16), and a failure when an error is found.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Linted {
            dir,
            commit,
            report,
            adopter,
        } => {
            let dir = dir.display().to_string();
            let payload = LintPayload::new(dir.clone(), commit, &report);
            let standards = payload.standards.len();
            let errors = payload.error_count;
            let is_adopter = adopter.is_some();
            let notice = payload.problems.is_empty().then(|| match adopter {
                Some(adopted) if adopted.format < 2 => format!(
                    "{dir}: no problems in the declaration of {} adopted standard(s) \
                     (format {}: decision anchors were not checked)",
                    adopted.standards, adopted.format
                ),
                Some(adopted) => format!(
                    "{dir}: no problems in the declaration of {} adopted standard(s)",
                    adopted.standards
                ),
                None => format!("{dir}: no problems in {standards} standard(s)"),
            });
            let mut output = Output::new(Payload::Lint(payload));
            output.notice = notice;
            output.failure = (errors > 0).then_some(Failure::Lint {
                dir,
                errors,
                adopter: is_adopter,
            });
            output
        }
    }
}
