//! The `upkeep` command: an upkeep pass's candidates, and its two writes,
//! `keep` and `close`. The handler maps the arguments to the `upkeep` app's
//! `Command`, calls `app::upkeep::exec`, and turns the `Outcome` into a
//! payload (STD-02 R2).

use crate::output::{
    Output, Payload, UpkeepCandidate, UpkeepClosedPayload, UpkeepKeptPayload, UpkeepKind,
    UpkeepPayload, UpkeepRule, UpkeepUnread,
};
use canon_core::app::upkeep::{self, Candidate, Outcome, RuleRef, Selection};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::{Args, Subcommand};
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const UPKEEP_EXAMPLES: &str = "\
Examples:
  canon upkeep
  canon upkeep --clones .. --json
  canon upkeep keep 'STD-01 §R2' --reason 'still argued in reviews'
  canon upkeep close

A pass reads the canon at one commit and lists the candidates of each kind:
unused, unproven, contested, overlapping and missed. It decides nothing and
writes nothing. A kind whose source is absent (the adopters' clones) is
listed as not computed, never as empty. Go through the candidates with the
owner; each outcome is an ordinary canon amend.";

const KEEP_EXAMPLES: &str = "\
Examples:
  canon upkeep keep 'STD-01 §R2' --reason 'still argued in reviews'
  canon upkeep keep 'std-1 r2' ../my-canon --reason 'kept for the next release'

It writes kept = { date, reason } on the rule in the working tree's
rules.toml and commits nothing. Later passes skip the rule until a new
signal names it.";

const CLOSE_EXAMPLES: &str = "\
Examples:
  canon upkeep close
  canon upkeep close ../my-canon --json

It appends one line to UPKEEP.md under the canon's path: the date, the
changes since the last pass, and how many rules were retired, merged, gated
and kept. It commits nothing; commit the line with the pass's amends, and
that commit marks the pass.";

/// Arguments to `upkeep`.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true, disable_help_subcommand = true)]
pub(crate) struct UpkeepArgs {
    /// Keep a rule, or close the pass; with neither, list the candidates
    #[command(subcommand)]
    pub(crate) action: Option<Action>,
    /// The pass's own arguments, read when there is no action.
    #[command(flatten)]
    pub(crate) pass: PassArgs,
}

impl UpkeepArgs {
    /// The arguments that run `action`, the pass's own at their defaults.
    pub(crate) fn of(action: Action) -> Self {
        Self {
            action: Some(action),
            pass: PassArgs {
                dir: here(),
                rev: None,
                clones: None,
            },
        }
    }
}

/// Arguments to `upkeep` with no action, and the `upkeep` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct PassArgs {
    /// The canon repository's root
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
    /// Read the canon at this commit: a branch, a tag or a commit id
    /// [default: HEAD]
    #[arg(long, value_name = "REV")]
    #[serde(default)]
    pub(crate) rev: Option<String>,
    /// The directory holding the adopters' clones, each at <DIR>/<name>
    /// [default: none; the kinds that read adopters are not computed]
    #[arg(long, value_name = "DIR")]
    #[serde(default)]
    pub(crate) clones: Option<PathBuf>,
}

/// The writes of a pass.
#[derive(Debug, Subcommand)]
pub(crate) enum Action {
    /// Record that the owner keeps a rule, so later passes skip it
    #[command(after_help = KEEP_EXAMPLES)]
    Keep(KeepArgs),
    /// Append the line that closes the pass to UPKEEP.md
    #[command(after_help = CLOSE_EXAMPLES)]
    Close(CloseArgs),
}

/// Arguments to `upkeep keep`, and the `upkeep_keep` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct KeepArgs {
    /// The rule, as one argument: STD-nn §Rn, the § optional
    #[arg(value_name = "RULE")]
    pub(crate) rule: String,
    /// Why the owner keeps it, one line [default: none; required]
    #[arg(long, value_name = "WHY", required = true)]
    pub(crate) reason: String,
    /// The canon's root, which holds canon.toml and is a git checkout
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// Arguments to `upkeep close`, and the `upkeep_close` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct CloseArgs {
    /// The canon's root, which holds canon.toml and is a git checkout
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "here")]
    pub(crate) dir: PathBuf,
}

/// The default directory: the one the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `upkeep` through the `upkeep` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: UpkeepArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = match args.action {
        None => upkeep::Command::Pass {
            dir: args.pass.dir,
            rev: args.pass.rev,
            clones: args.pass.clones,
        },
        Some(Action::Keep(keep)) => upkeep::Command::Keep {
            dir: keep.dir,
            rule: keep.rule,
            reason: keep.reason,
        },
        Some(Action::Close(close)) => upkeep::Command::Close { dir: close.dir },
    };
    let (outcome, audit) = upkeep::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Passed(pass) => {
            let kinds: Vec<UpkeepKind> = pass.kinds.into_iter().map(kind).collect();
            let found: usize = kinds.iter().map(|kind| kind.candidates.len()).sum();
            let skipped: Vec<&str> = kinds
                .iter()
                .filter(|kind| !kind.computed)
                .map(|kind| kind.kind)
                .collect();
            let mut notice = format!(
                "{} at {}: {found} candidate(s); {}",
                pass.dir.display(),
                pass.commit,
                pass.changes.map_or_else(
                    || "changes since the last pass unknown".to_owned(),
                    |changes| format!("{changes} change(s) since the last pass"),
                )
            );
            if !skipped.is_empty() {
                notice.push_str(&format!("; not computed: {}", skipped.join(", ")));
            }
            if pass.inbox_bad > 0 {
                notice.push_str(&format!(
                    "; {} inbox row(s) unreadable and left out (see inbox list)",
                    pass.inbox_bad
                ));
            }
            let mut output = Output::new(Payload::Upkeep(UpkeepPayload {
                dir: pass.dir.display().to_string(),
                commit: pass.commit,
                since: pass.since,
                changes: pass.changes,
                unread: pass
                    .unread
                    .into_iter()
                    .map(|(name, why)| UpkeepUnread {
                        name,
                        reason: why.as_str(),
                        error: why.code(),
                    })
                    .collect(),
                inbox_bad: pass.inbox_bad,
                kinds,
            }));
            output.notice = Some(notice);
            output
        }
        Outcome::Kept(kept) => {
            let notice = format!(
                "kept {} §R{} in {}; commit it, since upkeep commits nothing",
                kept.standard, kept.number, kept.file
            );
            let mut output = Output::new(Payload::UpkeepKept(UpkeepKeptPayload {
                dir: kept.dir.display().to_string(),
                rule: format!("{} §R{}", kept.standard, kept.number),
                date: kept.date,
                reason: kept.reason,
                replaced: kept.replaced,
                file: kept.file,
            }));
            output.notice = Some(notice);
            output
        }
        Outcome::Closed(closed) => {
            let notice = format!(
                "appended to {}; commit it with the pass's amends, and that commit marks the pass",
                closed.file
            );
            let mut output = Output::new(Payload::UpkeepClosed(UpkeepClosedPayload {
                dir: closed.dir.display().to_string(),
                file: closed.file,
                line: closed.line,
                changes: closed.counts.changes,
                retired: closed.counts.retired,
                merged: closed.counts.merged,
                gated: closed.counts.gated,
                kept: closed.counts.kept,
            }));
            output.notice = Some(notice);
            output
        }
    }
}

/// One kind as the payload carries it.
fn kind(selection: Selection) -> UpkeepKind {
    UpkeepKind {
        kind: selection.kind.as_str(),
        computed: selection.computed,
        missing: selection
            .missing
            .iter()
            .map(|source| source.as_str())
            .collect(),
        candidates: selection.candidates.into_iter().map(candidate).collect(),
    }
}

/// One candidate as the payload carries it.
fn candidate(candidate: Candidate) -> UpkeepCandidate {
    match candidate {
        Candidate::Rule(rule) => UpkeepCandidate::Rule(reference(&rule)),
        Candidate::Pair {
            first,
            second,
            by,
            shared,
            union,
        } => UpkeepCandidate::Pair {
            first: reference(&first),
            second: reference(&second),
            by: by.as_str(),
            shared,
            union,
        },
    }
}

/// A rule as a candidate names it.
fn reference(rule: &RuleRef) -> UpkeepRule {
    UpkeepRule {
        rule: format!("{} §R{}", rule.standard, rule.number),
        check: rule.check.name(),
        origin: rule.origin.name(),
    }
}
