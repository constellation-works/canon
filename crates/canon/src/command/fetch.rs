//! The `fetch` command: fill or update the mirror of the canon this
//! repository declares, or of one at a given URL before it declares any. The
//! handler maps the arguments to the `fetch` app's `Command`, calls
//! `app::fetch::exec`, and turns the `Outcome` into a payload (STD-02 R2).

use canon_core::app::fetch::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

use crate::output::{FetchPayload, Output, Payload};

pub(super) const FETCH_EXAMPLES: &str = "\
Examples:
  canon fetch
  canon fetch --json
  canon fetch --canon-url https://example.invalid/canon

It clones the canon [adopt] canon names, or updates its clone, under the
data directory's canons/. With no [adopt] table it takes the canon at
--canon-url, so 'canon adopt --list' can show its standards first; beside a
table, a URL other than the declared one is refused. It is the only command
that updates a mirror. 'canon adopt STD-nn' fetches one when there is none
yet, and sync asks the canon's URL whether it has the commit to pin, which
may fetch objects into the mirror or the --canon clone; no other command
uses the network. Run 'canon sync' next.";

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
    #[serde(default = "super::here")]
    pub(crate) dir: PathBuf,
    /// Canon repository URL, needed without an [adopt] table
    /// [default: none]
    #[arg(long, value_name = "URL")]
    #[serde(default)]
    pub(crate) canon_url: Option<String>,
}

/// Run `fetch` through the `fetch` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: FetchArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = fetch::Command::Update {
        root: args.dir,
        canon: args.canon_url,
    };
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
