//! The `baseline` command: lower this repository's `canon.baseline` to the
//! findings its scripts print now, or record one rule's current counts. The
//! handler maps the arguments to the `baseline` app's `Command`, calls
//! `app::baseline::exec`, and turns the `Outcome` into a payload (STD-02
//! R2).

use crate::output::{BaselineEntry, BaselinePayload, BaselineRemoved, Output, Payload};
use canon_core::app::baseline::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const BASELINE_EXAMPLES: &str = "\
Examples:
  canon baseline
  canon baseline --json

It runs the repository's generated check.sh as 'canon audit' does, counts
the findings the scripts print by rule and path, and rewrites
canon.baseline beside canon.toml: each entry becomes the lower of its count
and the current one, and an entry at zero is removed, so it never adds or
raises an entry. --admit 'STD-nn §Rn' records one rule's current counts:
its entries become what the scripts print now, a path with findings and no
entry included. The rule must have an [[adopt.deviation]] in canon.toml.
The file is written whole, sorted by standard, rule number and path, and
removed when no entry is left. It refuses a canon.baseline it cannot read
and a run whose output was cut, and writes nothing then. It commits
nothing.";

/// Arguments to `baseline`, and the `baseline` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct BaselineArgs {
    /// Record the current counts of this rule, as 'STD-nn §Rn'; it needs an
    /// [[adopt.deviation]] in canon.toml [default: none; only lower]
    #[arg(long, value_name = "RULE")]
    #[serde(default)]
    pub(crate) admit: Option<String>,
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

/// Run `baseline` through the `baseline` app against `runtime` for
/// `origin`, pass the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: BaselineArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = baseline::Command::Baseline {
        root: args.dir,
        admit: args.admit,
    };
    let (outcome, audit) = baseline::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice naming what changed in the file (STD-01 R30) and a warning when
/// something a script started outlived it.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Written {
            root,
            file,
            admitted,
            entries,
            removed,
            changed,
            unswept,
        } => {
            let root = root.display().to_string();
            let lowered = entries
                .iter()
                .filter(|entry| entry.was.is_some_and(|was| entry.count < was))
                .count();
            let notice = if !changed {
                format!("{root}: {file} is unchanged, {} entr(ies)", entries.len())
            } else if entries.is_empty() {
                format!("{root}: removed {file}, no entry is left; nothing was committed")
            } else {
                let admitted_note = admitted
                    .as_deref()
                    .map(|rule| format!(", {rule} admitted at its current counts"))
                    .unwrap_or_default();
                format!(
                    "{root}: wrote {} entr(ies) to {file}, {lowered} lowered, {} removed\
                     {admitted_note}; nothing was committed",
                    entries.len(),
                    removed.len()
                )
            };
            let mut warnings = Vec::new();
            if unswept {
                warnings.push("check.sh left processes that could not be stopped".to_owned());
            }
            let mut output = Output::new(Payload::Baseline(BaselinePayload {
                root,
                file,
                admitted,
                entries: entries
                    .into_iter()
                    .map(|entry| BaselineEntry {
                        rule: entry.rule,
                        path: entry.path,
                        count: entry.count,
                        was: entry.was,
                    })
                    .collect(),
                removed: removed
                    .into_iter()
                    .map(|entry| BaselineRemoved {
                        rule: entry.rule,
                        path: entry.path,
                        was: entry.was,
                    })
                    .collect(),
                changed,
            }));
            output.notice = Some(notice);
            output.warnings = warnings;
            output
        }
    }
}
