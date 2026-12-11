//! The `check` command: run the adopter's generated `check.sh` and report
//! each pin's distance from the canon. The handler maps the arguments to
//! the `check` app's `Command`, calls `app::check::exec`, and turns the
//! `Outcome` into a payload, with the script's exit as the command's
//! (STD-02 R2).

use crate::output::{
    CheckBase, CheckCanon, CheckPayload, CheckRaised, CheckStandard, Failure, Output, Payload,
};
use canon_core::app::check::{self, Outcome};
use canon_core::format::vendor::distance::Distance;
use canon_core::script::Ended;
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const CHECK_EXAMPLES: &str = "\
Examples:
  canon check
  canon check --canon . --to HEAD
  canon check --json
  canon check --base HEAD

It runs 'sh <path>/check.sh' from the repository's root: the file in your
working tree, expected to be the copy 'canon sync' generated. The launcher
does not verify that; it only refuses a link at the script or on the way to
it, then runs whatever is there, so only run it in a checkout whose script
you trust. Inside, the script checks integrity of the vendored files and the
managed block first, then each adopted standard's portable checks. Exit
0 = intact and clean, 1 = tampered or findings,
2 = cannot run (no check.sh included). A refusal before the script runs
(a declaration lint rejects, a canon --to or --canon names that cannot be
read) exits 1 with no payload, or 2 when it is a usage error: a --to with
no --canon whose canon URL names no mirror. With a mirror or
--canon it also says how far each pin is from the canon: current, behind,
editorial, ahead, missing or unreadable. A mirror that cannot be read is
a notice, not a failure. It never fetches.

With --base <rev>, a commit of this repository such as the branch a change
merges into, it first compares canon.baseline with the one at <rev>, read
from git objects. An entry that is new or higher than there is refused
(baseline_raised, exit 1, before the script runs), unless canon.lock pins
its standard at another tree than <rev> does: a sync that brings a new or
stricter script may admit what it finds, and no other change may. Lowered
and removed entries pass. A <rev> that names no commit is refused
(rev_unknown), and a declaration or lock there that does not parse is
refused (base_unreadable); neither is a pass.";

/// Arguments to `check`, and the `check` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct CheckArgs {
    /// The canon commit to measure the pins against [default: the mirror's
    /// origin/HEAD, or HEAD of --canon]
    #[arg(long, value_name = "REV")]
    #[serde(default)]
    pub(crate) to: Option<String>,
    /// A local clone of the canon to read instead of the mirror [default:
    /// none; the mirror 'canon fetch' fills]
    #[arg(long, value_name = "DIR")]
    #[serde(default)]
    pub(crate) canon: Option<PathBuf>,
    /// A commit of this repository whose canon.baseline may not be raised
    /// while a pin is unchanged [default: none; nothing is compared]
    #[arg(long, value_name = "REV")]
    #[serde(default)]
    pub(crate) base: Option<String>,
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

/// Run `check` through the `check` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: CheckArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = check::Command::Run {
        root: args.dir,
        to: args.to,
        canon: args.canon,
        base: args.base,
    };
    let (outcome, audit) = check::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with the
/// script's exit as the failure the command line raises after it: 1 for
/// findings, anything else that is not 0 as a script that cannot run.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Checked {
            root,
            path,
            ended,
            lines,
            truncated,
            incomplete,
            unswept,
            canon,
            standards,
            unreachable,
            base,
        } => {
            let failure = match ended {
                Ended::Exited(0) => None,
                Ended::Exited(1) => Some(Failure::Check {
                    path: path.clone(),
                    finding: first_failure(&lines),
                }),
                Ended::Exited(_) | Ended::Signaled | Ended::TimedOut | Ended::Interrupted => {
                    Some(Failure::CheckCannotRun {
                        path: path.clone(),
                        why: why(ended),
                    })
                }
            };
            let mut warnings = Vec::new();
            if truncated {
                warnings.push(format!(
                    "{path}/check.sh printed past the output cap; the rest was cut"
                ));
            }
            if incomplete {
                warnings.push(format!(
                    "{path}/check.sh ended while something still held its output; the tail \
                     may be missing"
                ));
            }
            if unswept {
                warnings.push(format!(
                    "{path}/check.sh left processes that could not be stopped"
                ));
            }
            if standards
                .iter()
                .any(|standard| standard.distance == Distance::Ahead)
            {
                warnings.push(
                    "a pin is ahead of the canon commit measured: the mirror may be older \
                     than canon.lock; run canon fetch"
                        .to_owned(),
                );
            }
            for standard in &standards {
                if standard.distance == Distance::Current {
                    continue;
                }
                let current = standard
                    .current
                    .map_or_else(|| "none".to_owned(), |version| format!("v{version}"));
                warnings.push(format!(
                    "{} pinned at v{}, the canon has {current}: {}",
                    standard.id,
                    standard.pinned,
                    standard.distance.as_str()
                ));
            }
            if let Some(base) = &base {
                for entry in &base.admitted {
                    let was = entry
                        .was
                        .map_or_else(|| "no entry".to_owned(), |was| format!("{was}"));
                    warnings.push(format!(
                        "canon.baseline admits {} {}: {} finding(s), {was} at {}; the pin of \
                         its standard moved since",
                        entry.rule, entry.path, entry.count, base.rev
                    ));
                }
            }
            let notice = match (&canon, unreachable) {
                (_, Some(why)) => Some(format!("the pins are not measured: {why}")),
                (Some(_), None) => None,
                (None, None) => Some(
                    "no canon to measure the pins against: run canon fetch, or pass --canon \
                     <dir>"
                        .to_owned(),
                ),
            };
            let payload = CheckPayload {
                root: root.display().to_string(),
                path,
                exit: ended.code(),
                lines,
                canon: canon.map(|canon| CheckCanon {
                    url: canon.url,
                    commit: canon.commit,
                }),
                standards: standards
                    .into_iter()
                    .map(|standard| CheckStandard {
                        id: standard.id,
                        pinned: standard.pinned,
                        current: standard.current,
                        distance: standard.distance.as_str().to_owned(),
                    })
                    .collect(),
                base: base.map(|base| CheckBase {
                    rev: base.rev,
                    commit: base.commit,
                    admitted: base
                        .admitted
                        .into_iter()
                        .map(|entry| CheckRaised {
                            rule: entry.rule,
                            path: entry.path,
                            count: entry.count,
                            was: entry.was,
                        })
                        .collect(),
                }),
            };
            let mut output = Output::new(Payload::Check(payload));
            output.notice = notice;
            output.warnings = warnings;
            output.failure = failure;
            output
        }
    }
}

/// The first failure the script printed, without its prefix.
fn first_failure(lines: &[String]) -> Option<String> {
    lines
        .iter()
        .find_map(|line| line.split_once("FAIL: ").map(|(_, rest)| rest.to_owned()))
        .or_else(|| lines.iter().find(|line| !line.trim().is_empty()).cloned())
}

/// Why a script that did not pass or find something ended.
fn why(ended: Ended) -> String {
    match ended {
        Ended::Exited(code) => format!("exit {code}"),
        Ended::Signaled => "ended by a signal".to_owned(),
        Ended::TimedOut => format!(
            "ran past {} s and was stopped",
            canon_core::script::DEADLINE.as_secs()
        ),
        Ended::Interrupted => "interrupted".to_owned(),
    }
}
