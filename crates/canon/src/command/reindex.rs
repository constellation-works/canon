//! The `reindex` command: rewrite a stale generated `INDEX.md` from the
//! current rules. The handler maps the arguments to the `reindex` app's
//! `Command`, calls `app::reindex::exec`, and turns the `Outcome` into a
//! payload (STD-02 R2).

use crate::output::{Output, Payload, ReindexPayload};
use canon_core::app::reindex::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const REINDEX_EXAMPLES: &str = "\
Examples:
  canon reindex
  canon reindex ../my-canon
  canon reindex --standard STD-01
  canon reindex --json | jq '.standards[] | select(.status == \"written\")'

In a format 2 canon it rewrites each INDEX.md that is missing, is not one canon wrote or differs
from a fresh generation, in a format 2 canon's working tree. It bumps no
version, writes no changelog entry and commits nothing; review the diff, then
commit it. An INDEX.md that an older generator number wrote is rewritten; one
that a newer generator number wrote is left as it is.
It writes nothing when the canon would then have a lint error it did not
have. A format 1 canon has no generated index, so nothing is written. 'canon lint' reports a stale index as index_stale.";

/// Arguments to `reindex`, and the `reindex` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct ReindexArgs {
    /// Only this standard; std-2 reads as STD-02 [default: every standard]
    #[arg(long, value_name = "STD-nn")]
    #[serde(default)]
    pub(crate) standard: Option<String>,
    /// The canon's root, which holds canon.toml and is a git checkout
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default root: the directory the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `reindex` through the `reindex` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: ReindexArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = reindex::Command::Write {
        dir: args.dir,
        standard: args.standard,
    };
    let (outcome, audit) = reindex::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice naming what was written (STD-01 R30).
fn output(outcome: Outcome) -> Output {
    let Outcome::Reindexed {
        dir,
        standards,
        files,
    } = outcome;
    let dir = dir.display().to_string();
    let payload = ReindexPayload::new(dir.clone(), &standards, files);
    let notice = if payload.files.is_empty() {
        format!("{dir}: no INDEX.md needed writing")
    } else {
        format!(
            "{dir}: wrote {} INDEX.md file(s); review the diff, then commit it",
            payload.files.len()
        )
    };
    let mut output = Output::new(Payload::Reindex(payload));
    output.notice = Some(notice);
    output
}
