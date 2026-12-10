//! The `fetch` command: fill or update the mirror of the canon this
//! repository declares. The handler maps the arguments to the `fetch`
//! app's `Command`, calls `app::fetch::exec`, and turns the `Outcome` into
//! a payload (STD-02 R2).

use crate::output::{FetchPayload, Output, Payload};
use canon_core::app::fetch::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const FETCH_EXAMPLES: &str = "\
Examples:
  canon fetch
  canon fetch --json

It clones the canon [adopt] canon names, or updates its clone, under the
data directory's canons/. It is the only command that fills or updates the
mirror. Apart from sync asking the canon's URL whether it has the commit to
pin, which may fetch objects into the mirror or the --canon clone, it is the
only command that uses the network. Run 'canon sync' next.";

/// Arguments to `fetch`, and the `fetch` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct FetchArgs {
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

/// Run `fetch` through the `fetch` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: FetchArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = fetch::Command::Update { root: args.dir };
    let (outcome, audit) = fetch::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice naming what was changed (STD-01 R30).
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Fetched {
            url,
            mirror,
            cloned,
            commit,
        } => {
            let verb = if cloned { "cloned" } else { "updated" };
            let at = commit.as_deref().map_or_else(
                || "no default branch".to_owned(),
                |commit| format!("at {commit}"),
            );
            let notice = format!("{verb} the mirror of {url}, {at}");
            let mut output = Output::new(Payload::Fetch(FetchPayload {
                url,
                mirror: mirror.display().to_string(),
                cloned,
                commit,
            }));
            output.notice = Some(notice);
            output
        }
    }
}
