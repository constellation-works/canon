//! The `adopt` command: add standards to, or remove them from, an
//! adopter's declared set. The handler maps the arguments to the `adopt`
//! app's `Command`, calls `app::adopt::exec`, and turns the `Outcome` into
//! a payload (STD-02 R2).

use crate::output::{AdoptPayload, Output, Payload};
use canon_core::app::adopt::{self, Change, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const ADOPT_EXAMPLES: &str = "\
Examples:
  canon adopt STD-01 --canon-url https://example.invalid/canon
  canon adopt STD-05
  canon adopt --remove STD-05 --json

It edits [adopt] standards in canon.toml and nothing else: comments and
order are kept, and nothing is vendored. Run 'canon lint' next.";

/// Arguments to `adopt`, and the `adopt` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    crate = "cw_mcp::schemars",
    extend("not" = {
        "required": ["remove", "canon_url"],
        "properties": {
            "remove": {"const": true},
            "canon_url": {"type": "string"}
        }
    })
)]
pub(crate) struct AdoptArgs {
    /// The standard ids to add, or with --remove to drop, as STD-nn
    #[arg(value_name = "STD-nn", required = true)]
    #[schemars(length(min = 1))]
    pub(crate) ids: Vec<String>,
    /// Drop the ids from the declared set instead of adding them [default:
    /// add]
    #[arg(long)]
    #[serde(default)]
    pub(crate) remove: bool,
    /// The canon's repository URL, to start [adopt] when canon.toml has none
    /// [default: none; required to start it]
    #[arg(long, value_name = "URL", conflicts_with = "remove")]
    #[serde(default)]
    pub(crate) canon_url: Option<String>,
    /// The repository's root, where canon.toml is [default: .]
    #[arg(
        long,
        value_name = "DIR",
        default_value = ".",
        hide_default_value = true
    )]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default root: the directory the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `adopt` through the `adopt` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: AdoptArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let change = if args.remove {
        Change::Remove
    } else {
        Change::Add
    };
    let command = adopt::Command::Declare {
        root: args.dir,
        change,
        ids: args.ids,
        canon: args.canon_url,
    };
    let (outcome, audit) = adopt::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice naming what was changed (STD-01 R30).
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Declared {
            root,
            change,
            ids,
            standards,
            created,
        } => {
            let root = root.display().to_string();
            let (verb, change) = match change {
                Change::Add => ("added", "add"),
                Change::Remove => ("removed", "remove"),
            };
            let file = if created {
                "created canon.toml"
            } else {
                "canon.toml"
            };
            let notice = format!(
                "{root}: {verb} {} in {file}; {} standard(s) declared, nothing vendored",
                ids.join(", "),
                standards.len()
            );
            let mut output = Output::new(Payload::Adopt(AdoptPayload {
                root,
                change: change.to_owned(),
                ids,
                standards,
            }));
            output.notice = Some(notice);
            output
        }
    }
}
