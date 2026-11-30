//! The `migrate` command: give a canon in the layout that predates format 1
//! its `canon.toml` and `rules.toml` files, once. The handler maps the
//! arguments to the `migrate` app's `Command`, calls `app::migrate::exec`,
//! and turns the `Outcome` into a payload (STD-02 R2).

use crate::output::{Failure, LintPayload, MigratePayload, Output, Payload};
use canon_core::app::migrate::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const MIGRATE_EXAMPLES: &str = "\
Examples:
  canon migrate my-rules old-canon
  canon migrate my-rules ../other-legacy
  canon migrate my-rules legacy-three --json | jq '.standards[] | select(.undated > 0)'

It writes canon.toml and one rules.toml per standard and nothing else. When
the migrated canon would not pass 'canon lint', it prints the lint's rows,
writes nothing and exits 1. Review the result as one editorial change per
standard.";

/// Arguments to `migrate`, and the `migrate` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct MigrateArgs {
    /// The canon's name: lowercase letters, digits and single hyphens, 1 to
    /// 64 characters
    #[arg(value_name = "NAME")]
    pub(crate) name: String,
    /// The directory the standards live in, beneath the root [default:
    /// docs/standards]
    #[arg(long, value_name = "PATH")]
    #[serde(default)]
    pub(crate) path: Option<String>,
    /// The repository's root, where canon.toml goes
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default root: the directory the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `migrate` through the `migrate` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: MigrateArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = migrate::Command::Convert {
        root: args.dir,
        name: args.name,
        path: args.path,
    };
    let (outcome, audit) = migrate::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders: what was
/// written with a notice (STD-01 R30), or the lint of what would have been,
/// with a failure.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Migrated {
            root,
            path,
            standards,
            files,
        } => {
            let root = root.display().to_string();
            let payload = MigratePayload::new(root.clone(), path, &standards, files);
            let notice = format!(
                "{root}: migrated {} standard(s), {} file(s) written; run 'canon lint' next",
                payload.standards.len(),
                payload.files.len()
            );
            let mut output = Output::new(Payload::Migrate(payload));
            output.notice = Some(notice);
            output
        }
        Outcome::Unclean { root, report } => {
            let dir = root.display().to_string();
            let payload = LintPayload::new(dir.clone(), None, &report);
            let errors = payload.error_count;
            let mut output = Output::new(Payload::Lint(payload));
            output.failure = Some(Failure::Migrate { dir, errors });
            output
        }
    }
}
