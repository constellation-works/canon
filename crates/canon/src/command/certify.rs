//! The `certify` command: write one row per file into this repository's
//! certification ledger for one standard. The handler maps the arguments to
//! the `certify` app's `Command`, calls `app::certify::exec`, and turns the
//! `Outcome` into a payload (STD-02 R2).

use crate::output::{CertifyPayload, CertifyRow, Output, Payload};
use canon_core::app::certify::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const CERTIFY_EXAMPLES: &str = "\
Examples:
  canon certify --standard STD-01 --by <reader> src/main.rs src/cli.rs
  canon certify --standard STD-01 --by <reader> --open R2 src/main.rs
  canon certify --standard STD-01 --by <reader> src/main.rs --json

It writes canon.certified/STD-nn.tsv beside canon.toml: one row per file
with the git blob id of the file in the working tree, the standard's pinned
version, today's date (UTC), the result and the reader, replacing an earlier
row for the path, and drops the rows of paths no longer tracked or bound.
A row is the reader's claim that it read the file against its rule set:
the rules of the standard, as 'canon resolve --paths <file>' indexes them,
that are review-checked or partial. Each file must be tracked by git, be
bound by the standard and lie outside the vendored directory, and each
--open rule must be in its rule set; otherwise nothing is written.
It commits nothing.";

/// Arguments to `certify`, and the `certify` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct CertifyArgs {
    /// The files read, from the repository's root; all get a row or none
    /// does
    #[arg(value_name = "PATH", required = true)]
    #[schemars(length(min = 1))]
    pub(crate) paths: Vec<String>,
    /// The standard the files were read against, as STD-nn; std-2 reads as
    /// STD-02 [default: none; required]
    #[arg(long, value_name = "STD-nn")]
    pub(crate) standard: String,
    /// The reader's label: a model, a crew or a person; not empty, with no
    /// control character [default: none; required]
    #[arg(long, value_name = "READER")]
    pub(crate) by: String,
    /// The rules found broken and left, as Rn; on the command line a comma
    /// separates them, and in an MCP tool's array each element is one rule
    /// [default: none; the result is clean]
    #[arg(long, value_name = "RULES", value_delimiter = ',')]
    #[serde(default)]
    pub(crate) open: Vec<String>,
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

/// Run `certify` through the `certify` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: CertifyArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = certify::Command::Certify {
        root: args.dir,
        standard: args.standard,
        paths: args.paths,
        open: args.open,
        reader: args.by,
    };
    let (outcome, audit) = certify::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice naming the rows written and the file (STD-01 R30).
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Certified {
            root,
            standard,
            file,
            version,
            result,
            date,
            reader,
            rows,
            dropped,
        } => {
            let root = root.display().to_string();
            let dropped_note = if dropped.is_empty() {
                String::new()
            } else {
                format!(
                    ", dropped {} row(s) no longer tracked or bound",
                    dropped.len()
                )
            };
            let notice = format!(
                "{root}: wrote {} row(s) for {standard}@{version} to {file}{dropped_note}; \
                 nothing was committed",
                rows.len()
            );
            let mut output = Output::new(Payload::Certify(CertifyPayload {
                root,
                standard,
                file,
                version,
                result,
                date,
                reader,
                rows: rows
                    .into_iter()
                    .map(|row| CertifyRow {
                        path: row.path,
                        blob: row.blob,
                    })
                    .collect(),
                dropped,
            }));
            output.notice = Some(notice);
            output
        }
    }
}
