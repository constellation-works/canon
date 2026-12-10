//! The `amend` command: write one change across a standard's files in a
//! canon's working tree. The handler maps the arguments to the `amend` app's
//! `Command`, calls `app::amend::exec`, and turns the `Outcome` into a
//! payload (STD-02 R2).

use super::change::{input, written};
use crate::error::usage_error;
use crate::output::Output;
use canon_core::app::amend::{self, Outcome};
use canon_core::app::inbox;
use canon_core::contract::ItemId;
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

pub(super) const AMEND_EXAMPLES: &str = "\
Examples:
  canon amend --input change.json
  canon amend ../my-canon --input add-rule.json --json
  cat change.json | canon amend --input -
  canon amend --item 1

The input is one JSON object: op (add, change, retire, merge or editorial in
either format; create in format 1; convert, place, transfer, split, subgroup,
status, principle, retire-standard or renumber in format 2) and the fields
the op takes; docs/reference.md lists them under Amend. It writes the canon's
files in the working tree, lints the result first and commits nothing; a
refusal writes nothing. Review the diff, then commit it. With --item, it
writes the change drafted on that inbox item, for this canon; the item
stays drafted until canon inbox resolve --applied records it.";

/// Arguments to `amend`, and the `amend` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct AmendArgs {
    /// The change, as a JSON file, or - for standard input [default: none;
    /// required unless --item]
    #[arg(
        long,
        value_name = "FILE",
        required_unless_present = "item",
        conflicts_with = "item"
    )]
    #[serde(skip)]
    pub(crate) input: Option<PathBuf>,
    /// Write the change drafted on this inbox item instead of an input
    /// [default: none]
    #[arg(long, value_name = "ID")]
    #[serde(default)]
    pub(crate) item: Option<String>,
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
    if let Some(item) = args.item.clone() {
        return from_item(&item, args, runtime, origin, finish);
    }
    let input = match input(args.input, args.change) {
        Ok(input) => input,
        Err(err) => return (finish(Err(err)), None),
    };
    let command = amend::Command::Apply {
        dir: args.dir,
        input,
    };
    let (outcome, audit) = amend::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(|Outcome::Amended(amended)| written(&amended, None)));
    (rendered, audit.settle())
}

/// `amend --item`: the item's drafted change, written through the `inbox`
/// app, which reads the draft and hands it to the `amend` app.
fn from_item<R>(
    item: &str,
    args: AmendArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    if args.input.is_some() || args.change.is_some() {
        let err = usage_error("--item writes the item's drafted change: pass no --input");
        return (finish(Err(err)), None);
    }
    let id: ItemId = match item.parse() {
        Ok(id) => id,
        Err(err) => return (finish(Err(usage_error(&err.to_string()))), None),
    };
    let command = inbox::Command::Write { id, dir: args.dir };
    let (outcome, audit) = inbox::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(super::inbox::output));
    (rendered, audit.settle())
}
