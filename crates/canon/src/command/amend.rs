//! The `amend` command: write one change across a standard's files in a
//! canon's working tree. The handler maps the arguments to the `amend` app's
//! `Command`, calls `app::amend::exec`, and turns the `Outcome` into a
//! payload (STD-02 R2).

use crate::error::usage_error;
use crate::output::{AmendPayload, Output, Payload};
use canon_core::app::amend::{self, Input, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::io::Read as _;
use std::path::PathBuf;

pub(super) const AMEND_EXAMPLES: &str = "\
Examples:
  canon amend --input change.json
  canon amend ../my-canon --input add-rule.json --json
  cat change.json | canon amend --input -

The input is one JSON object: op (create, add, change, retire, merge or
editorial) and the fields the op takes; docs/usage.md lists them. It writes the
standard's files in the working tree, lints the result first and commits
nothing; a refusal writes nothing. Review the diff, then commit it.";

/// Arguments to `amend`, and the `amend` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct AmendArgs {
    /// The change, as a JSON file, or - for standard input [default: none; required]
    #[arg(long, value_name = "FILE", required = true)]
    #[serde(skip)]
    pub(crate) input: Option<PathBuf>,
    /// The change: a JSON object of op and the fields the op takes
    #[arg(skip)]
    #[serde(default)]
    pub(crate) change: Option<Value>,
    /// The canon's root, which holds canon.toml and is a git checkout
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default root: the directory the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `amend` through the `amend` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: AmendArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let input = match input(args.input, args.change) {
        Ok(input) => input,
        Err(err) => return (finish(Err(err)), None),
    };
    let command = amend::Command::Apply {
        dir: args.dir,
        input,
    };
    let (outcome, audit) = amend::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// Where the change comes from: a file, standard input for `-`, or the
/// tool's inline object.
fn input(file: Option<PathBuf>, change: Option<Value>) -> Result<Input, Error> {
    match (file, change) {
        (_, Some(value)) => Ok(Input::Json(value.to_string().into_bytes())),
        (Some(path), None) if path.as_os_str() == "-" => {
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map_err(|err| {
                usage_error(&format!(
                    "cannot read the change from standard input: {err}"
                ))
            })?;
            Ok(Input::Json(bytes))
        }
        (Some(path), None) => Ok(Input::File(path)),
        (None, None) => Err(usage_error(
            "pass the change: --input <FILE>, or - for standard input",
        )),
    }
}

/// The app's outcome as the payload every output mode renders: what was
/// written, with a notice (STD-01 R30) and a warning per budget passed.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Amended(amended) => {
            let payload = AmendPayload::from(&amended);
            let version = if payload.pending {
                format!("v{} (joins the uncommitted version)", payload.to_version)
            } else if payload.from_version == payload.to_version {
                format!("v{} (unchanged)", payload.to_version)
            } else {
                format!("v{} to v{}", payload.from_version, payload.to_version)
            };
            let notice = format!(
                "{}: {} {}, {version}; {} file(s) written, nothing committed",
                payload.standard,
                payload.op,
                payload.rules.join(", "),
                payload.files.len()
            );
            let warnings = payload
                .warnings
                .iter()
                .map(|warning| {
                    format!(
                        "{}: {} live rules, past its budget of {} ({})",
                        payload.standard, warning.live, warning.line, warning.code
                    )
                })
                .collect();
            let mut output = Output::new(Payload::Amend(payload));
            output.notice = Some(notice);
            output.warnings = warnings;
            output
        }
    }
}
