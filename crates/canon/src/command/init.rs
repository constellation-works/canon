//! The `init` command: start a canon in a repository. The handler maps the
//! arguments to the `init` app's `Command`, calls `app::init::exec`, and
//! turns the `Outcome` into a payload (STD-02 R2).

use crate::output::{InitPayload, Output, Payload};
use canon_core::app::init::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const INIT_EXAMPLES: &str = "\
Examples:
  canon init my-rules new-canon
  canon init my-rules other-canon --path standards
  canon init my-rules third-canon --json

It writes canon.toml and <path>/_template/ and nothing else, and refuses,
writing nothing, when any of them is already there. Run 'canon lint' next.";

/// Arguments to `init`, and the `init` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct InitArgs {
    /// The canon's name: lowercase letters, digits and single hyphens, 1 to
    /// 64 characters
    #[arg(value_name = "NAME")]
    pub(crate) name: String,
    /// The directory the standards live in, beneath the root [default:
    /// docs/standards]
    #[arg(long, value_name = "PATH")]
    #[serde(default)]
    pub(crate) path: Option<String>,
    /// The repository's root, where canon.toml goes; created when missing
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default root: the directory the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `init` through the `init` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: InitArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = init::Command::Create {
        root: args.dir,
        name: args.name,
        path: args.path,
    };
    let (outcome, audit) = init::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice naming what was written (STD-01 R30).
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Created { root, path, files } => {
            let root = root.display().to_string();
            let notice = format!(
                "{root}: started a canon, {} file(s) written; standards go in {path}",
                files.len()
            );
            let mut output = Output::new(Payload::Init(InitPayload { root, path, files }));
            output.notice = Some(notice);
            output
        }
    }
}
