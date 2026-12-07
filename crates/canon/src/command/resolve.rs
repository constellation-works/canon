//! The `resolve` command: which adopted standards bind a change, with each
//! one's rule index. The handler maps the arguments to the `resolve` app's
//! `Command`, calls `app::resolve::exec`, and turns the `Outcome` into a
//! payload (STD-02 R2).

use crate::output::{
    Output, Payload, ResolveBound, ResolveCitation, ResolveCluster, ResolveError, ResolveHeading,
    ResolveIndex, ResolvePayload, ResolveReason, ResolveRule, ResolveStandard,
};
use canon_core::app::resolve::{self, Citation, Index, Outcome, Problem, Reason, Resolved};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const RESOLVE_EXAMPLES: &str = "\
Examples:
  canon resolve --paths src/cli/main.rs,docs/usage.md
  canon resolve --paths dir:crates/web --tags ui
  canon resolve --text 'per STD-01 §R12' --json
  canon resolve --tags big --standard STD-02

A standard binds when a tag of its binds is one of --tags (ignoring case),
a glob of its binds or of [adopt.binds] matches a path, or --text cites it.
It reads the local declaration, vendored copy and file names. Over 60 rules, each index
is its cluster headings; --standard lists one standard's rules whole. It
prints text in the table and auto modes, and JSON with --json.";

/// Arguments to `resolve`, and the `resolve` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct ResolveArgs {
    /// Paths the change touches, from the repository's root: a bare path
    /// (a directory when it ends in /), file:<path>, dir:<path> or
    /// symbol:<path>#<name>; on the command line a comma separates them, and
    /// in an MCP tool's array each element is one path [default: none]
    #[arg(long, value_name = "PATHS", value_delimiter = ',', num_args = 1..)]
    #[serde(default)]
    pub(crate) paths: Vec<String>,
    /// The change's tags; on the command line a comma separates them, and
    /// in an MCP tool's array each element is one tag [default: none]
    #[arg(long, value_name = "TAGS", value_delimiter = ',', num_args = 1..)]
    #[serde(default)]
    pub(crate) tags: Vec<String>,
    /// The change's words, read for citations such as STD-01 §R12
    /// [default: none]
    #[arg(long, value_name = "WORDS")]
    #[serde(default)]
    pub(crate) text: Option<String>,
    /// Only this standard, with its whole index; std-2 reads as STD-02
    /// [default: every binding standard]
    #[arg(long, value_name = "STD-nn")]
    #[serde(default)]
    pub(crate) standard: Option<String>,
    /// List rules in adopted parts tagged with this keyword [default: none]
    #[arg(long, value_name = "KEY")]
    pub(crate) topic: Option<String>,
    /// Read each citation as it was written on this date, YYYY-MM-DD, so a
    /// standard renumbered since is found under the number it had
    /// [default: today]
    #[arg(long, value_name = "DATE")]
    #[serde(default)]
    pub(crate) as_of: Option<String>,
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

/// Run `resolve` through the `resolve` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the (empty) audit record.
pub(super) fn run<R>(
    args: ResolveArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = resolve::Command::Resolve {
        root: args.dir,
        paths: args.paths,
        tags: args.tags,
        text: args.text.unwrap_or_default(),
        standard: args.standard,
        topic: args.topic,
        as_of: args.as_of,
    };
    let (outcome, audit) = resolve::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders: a warning
/// per error entry, and a notice when nothing binds (STD-01 R16).
fn output(outcome: Outcome) -> Output {
    let Outcome::Resolved(resolved) = outcome;
    let Resolved {
        standards,
        citations,
        forwarded,
        principles,
        problems,
        size,
    } = resolved;
    let warnings = problems
        .iter()
        .map(|problem| format!("{}: {}", problem.code, problem.message))
        .collect();
    let notice = (standards.is_empty() && forwarded.is_empty() && principles.is_empty())
        .then(|| "no adopted standard binds these paths, tags or words".to_owned());
    let payload = ResolvePayload {
        standards: standards
            .into_iter()
            .map(|standard| ResolveStandard {
                parts: standard.parts,
                id: standard.id,
                version: standard.version,
                reasons: standard.reasons.into_iter().map(reason).collect(),
                index: index(standard.index),
            })
            .collect(),
        citations: citations.into_iter().map(citation).collect(),
        forwarded,
        principles,
        errors: problems.into_iter().map(problem).collect(),
        bound: ResolveBound {
            limit: size.limit,
            rules: size.rules,
            reduced: size.reduced,
        },
    };
    let mut output = Output::new(Payload::Resolve(payload));
    output.warnings = warnings;
    output.notice = notice;
    output
}

/// One reason as the payload spells it.
fn reason(reason: Reason) -> ResolveReason {
    match reason {
        Reason::Tag { tag } => ResolveReason::Tag { tag },
        Reason::Glob { glob, path, source } => ResolveReason::Glob {
            glob,
            path,
            source: source.as_str(),
        },
        Reason::Citation { rules } => ResolveReason::Citation {
            rules: rules.into_iter().map(|rule| format!("R{rule}")).collect(),
        },
    }
}

/// An index as the payload spells it.
fn index(index: Index) -> ResolveIndex {
    match index {
        Index::Full(clusters) => ResolveIndex::Full {
            clusters: clusters
                .into_iter()
                .map(|cluster| ResolveCluster {
                    subgroup: cluster.subgroup,
                    name: cluster.name,
                    rules: cluster
                        .rules
                        .into_iter()
                        .map(|line| ResolveRule {
                            deviation: line.deviation,
                            id: format!("R{}", line.number),
                            text: line.summary,
                            check: line.check.map(|check| check.name()),
                        })
                        .collect(),
                })
                .collect(),
        },
        Index::Headings(headings) => ResolveIndex::Headings {
            clusters: headings
                .into_iter()
                .map(|heading| ResolveHeading {
                    subgroup: heading.subgroup,
                    name: heading.name,
                    count: heading.count,
                    ranges: heading.ranges,
                })
                .collect(),
        },
    }
}

/// A citation as the payload spells it.
fn citation(citation: Citation) -> ResolveCitation {
    ResolveCitation {
        standard: citation.standard,
        rule: format!("R{}", citation.rule),
        version: citation.version,
        source: "filer",
        retired: citation.retired,
        retired_in: citation.retired_in,
        merged_into: citation.merged_into.map(|rule| format!("R{rule}")),
    }
}

/// An error entry as the payload spells it.
fn problem(problem: Problem) -> ResolveError {
    ResolveError {
        code: problem.code,
        standard: problem.standard,
        rule: problem.rule.map(|digits| format!("R{digits}")),
        pin: problem.pin,
        message: problem.message,
    }
}
