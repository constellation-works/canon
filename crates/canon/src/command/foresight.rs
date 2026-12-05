//! The `foresight` command: each shipped foresight question with the
//! canon's answer. The handler maps the arguments to the `foresight` app's
//! `Command`, calls `app::foresight::exec`, and turns the `Outcome` into a
//! payload (STD-02 R2).

use crate::output::{ForesightPayload, Output, Payload};
use canon_core::app::foresight::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const FORESIGHT_EXAMPLES: &str = "\
Examples:
  canon foresight
  canon foresight ../my-canon
  canon foresight --json | jq '.questions[] | select(.answer == \"unanswered\")'
  canon foresight --json | jq '.questions[] | select(.topic == \"secrets\")'

Each question is one row: its id, the answer (rule, not_applicable, accepted
or unanswered), the rules or the reason, and the question. Answers live in
foresight.toml beside the standards; canon lint checks the rules they name.
Exits 0 whatever is answered.";

/// Arguments to `foresight`, and the `foresight` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct ForesightArgs {
    /// The directory holding the canon's canon.toml
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default directory: the one the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `foresight` through the `foresight` app against `runtime` for
/// `origin`, pass the payload to `finish`, then settle the (empty) audit
/// record.
pub(super) fn run<R>(
    args: ForesightArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = foresight::Command::List { dir: args.dir };
    let (outcome, audit) = foresight::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice counting the unanswered questions (STD-01 R16).
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Listed { dir, questions } => {
            let payload = ForesightPayload::new(dir.display().to_string(), questions);
            let total = payload.questions.len();
            let notice = match payload.unanswered {
                0 => "every question is answered".to_owned(),
                unanswered => format!("{unanswered} of {total} questions unanswered"),
            };
            let mut output = Output::new(Payload::Foresight(payload));
            output.notice = Some(notice);
            output
        }
    }
}
