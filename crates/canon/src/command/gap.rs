//! The `gap` command: file an inbox item, a gap, a miss or a correction.
//! The handler maps the arguments to the `inbox` app's `Command`, calls
//! `app::inbox::exec`, and turns the `Outcome` into a payload (STD-02 R2).

use super::inbox::output;
use crate::output::Output;
use canon_core::app::inbox::{self, NewItem};
use canon_core::contract::Kind;
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const GAP_EXAMPLES: &str = "\
Examples:
  canon gap --rule 'STD-02@11 §R32' --text 'one bad row hid the rest'
  canon gap --rule new --text 'nothing covers retries' --repo orbit --at src/run.rs:40
  canon gap --miss --rule 'STD-04@2 §R16' --text 'said tested' --at 'PR 53'
  canon gap --correction --rule new --text 'ask once' --quote 'one ask' --source s-12

It files one item in the inbox of the canon DIR names (its canon.toml, or
for an adopter its canon.lock), or of --canon. A correction needs the
owner's words and where they were said. Filing never licenses working
around a rule: until the item is resolved, follow the rule or record a
deviation.";

/// Arguments to `gap`, and the `gap` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct GapArgs {
    /// The rule: STD-nn@version §Rn, STD-nn@version new (a rule the
    /// standard lacks), or new (no standard fits) [default: none; required]
    #[arg(long, value_name = "RULE")]
    pub(crate) rule: String,
    /// What happened: the case no rule covers, or how the rule failed
    /// [default: none; required]
    #[arg(long, value_name = "TEXT")]
    pub(crate) text: String,
    /// File a miss: the rule was violated and the change was not pointed at
    /// it [default: a gap]
    #[arg(long)]
    #[serde(default)]
    pub(crate) miss: bool,
    /// File a correction: the owner said something that amounts to a rule
    /// [default: a gap]
    #[arg(long)]
    #[serde(default)]
    pub(crate) correction: bool,
    /// The owner's words, for a correction [default: none]
    #[arg(long, value_name = "TEXT")]
    #[serde(default)]
    pub(crate) quote: Option<String>,
    /// Where the owner said them, for a correction [default: none]
    #[arg(long, value_name = "WHERE")]
    #[serde(default)]
    pub(crate) source: Option<String>,
    /// The repository it surfaced in [default: DIR's name when DIR is a git
    /// checkout's root, else unset]
    #[arg(long, value_name = "NAME")]
    #[serde(default)]
    pub(crate) repo: Option<String>,
    /// Where in it: a task, a PR or file:line [default: none]
    #[arg(long, value_name = "WHERE")]
    #[serde(default)]
    pub(crate) at: Option<String>,
    /// The canon it is for [default: the one DIR names]
    #[arg(long, value_name = "NAME")]
    #[serde(default)]
    pub(crate) canon: Option<String>,
    /// The directory whose canon.toml names the canon
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default directory: the one the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `gap` through the `inbox` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: GapArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    // The app checks the rest of the item; the one choice it cannot see is
    // two kinds at once. Refused here with the app's own code, so the
    // command line and the tool answer alike.
    let kind = match (args.miss, args.correction) {
        (true, true) => {
            let err = inbox::Error::Invalid(String::from(
                "an item is one kind: pass --miss or --correction, not both",
            ));
            return (finish(Err(err.into())), None);
        }
        (true, false) => Kind::Miss,
        (false, true) => Kind::Correction,
        (false, false) => Kind::Gap,
    };
    let command = inbox::Command::File(NewItem {
        canon: args.canon,
        dir: args.dir,
        kind,
        rule: args.rule,
        repo: args.repo,
        at: args.at,
        text: args.text,
        quote: args.quote,
        source: args.source,
    });
    let (outcome, audit) = inbox::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}
