//! The `due` command: how much of this repository each standard's
//! certification ledger covers, and the batch of files a reader still owes.
//! The handler maps the arguments to the `due` app's `Command`, calls
//! `app::due::exec`, and turns the `Outcome` into a payload (STD-02 R2).

use crate::output::{DueFile, DueOwed, DuePayload, DueRule, DueStandard, Output, Payload};
use canon_core::app::due::{self, Outcome, Reason};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const DUE_EXAMPLES: &str = "\
Examples:
  canon due
  canon due --standard STD-01 --limit 6 --lines 1500 --skip 'src/store/**'
  canon due --json

For each standard it counts the files it binds with a rule set to read (the
rules, as 'canon resolve --paths <file>' indexes them, that are
review-checked or partial), outside the vendored directory, and how many
have a row in canon.certified/STD-nn.tsv that holds and is clean, that holds
and is open, or are due. A row holds while the file's git blob id is the
row's, the standard binds it, the row's version is not above the pin, and
no rule of its set was added or changed after the row's version; when only
that last fails, the file is due for those rules alone.
The batch takes due files coldest first, by the day of the last commit that
changed each, ties by path, a directory's files together; a shallow clone is
ordered by path. It writes nothing.";

/// Arguments to `due`, and the `due` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct DueArgs {
    /// Only these standards, as STD-nn; on the command line a comma
    /// separates them, and in an MCP tool's array each element is one
    /// standard [default: every adopted standard]
    #[arg(long, value_name = "STD-nn", value_delimiter = ',')]
    #[serde(default)]
    pub(crate) standard: Vec<String>,
    /// The most files the batch holds [default: 6]
    #[arg(
        long,
        value_name = "FILES",
        default_value_t = due::LIMIT,
        hide_default_value = true
    )]
    #[serde(default = "limit")]
    pub(crate) limit: usize,
    /// The most lines the batch holds; a file longer than this is returned
    /// alone [default: 1500]
    #[arg(
        long,
        value_name = "LINES",
        default_value_t = due::LINES,
        hide_default_value = true
    )]
    #[serde(default = "lines")]
    pub(crate) lines: usize,
    /// Leave paths matching this glob out of the batch, not the totals;
    /// repeat it, or in an MCP tool's array give one glob per element
    /// [default: none]
    #[arg(long, value_name = "GLOB")]
    #[serde(default)]
    pub(crate) skip: Vec<String>,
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

/// The default file bound.
fn limit() -> usize {
    due::LIMIT
}

/// The default line bound.
fn lines() -> usize {
    due::LINES
}

/// Run `due` through the `due` app against `runtime` for `origin`, pass the
/// payload to `finish`, then settle the (empty) audit record.
pub(super) fn run<R>(
    args: DueArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = due::Command::Due {
        root: args.dir,
        standards: args.standard,
        limit: args.limit,
        lines: args.lines,
        skip: args.skip,
    };
    let (outcome, audit) = due::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// warning in a shallow clone and a notice when nothing is due
/// (STD-01 R16).
fn output(outcome: Outcome) -> Output {
    let Outcome::Due(due) = outcome;
    let root = due.root.display().to_string();
    let warnings = if due.shallow {
        vec![format!(
            "{root}: this clone is shallow, so the history stops at the graft; the batch is \
             ordered by path"
        )]
    } else {
        Vec::new()
    };
    let notice = due
        .batch
        .is_empty()
        .then(|| format!("{root}: no file is due outside the skipped paths"));
    let payload = DuePayload {
        root,
        shallow: due.shallow,
        limit: due.limit,
        lines: due.lines,
        standards: due
            .standards
            .into_iter()
            .map(|standard| DueStandard {
                id: standard.id,
                version: standard.version,
                bound: standard.bound,
                clean: standard.clean,
                open: standard.open,
                due: standard.due,
                rules: standard
                    .rules
                    .into_iter()
                    .map(|line| DueRule {
                        id: format!("R{}", line.number),
                        text: line.summary,
                        check: line.check.map(|check| check.name()),
                        partial: line.partial,
                        deviation: line.deviation,
                    })
                    .collect(),
            })
            .collect(),
        batch: due
            .batch
            .into_iter()
            .map(|file| DueFile {
                path: file.path,
                lines: file.lines,
                changed: file.changed,
                standards: file
                    .standards
                    .into_iter()
                    .map(|owed| DueOwed {
                        standard: owed.standard,
                        reason: owed.reason.as_str(),
                        all: owed.reason != Reason::Rules,
                        rules: owed
                            .rules
                            .iter()
                            .map(|number| format!("R{number}"))
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
    };
    let mut output = Output::new(Payload::Due(payload));
    output.notice = notice;
    output.warnings = warnings;
    output
}
