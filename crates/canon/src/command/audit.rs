//! The `audit` command: how many findings the repository has per rule. The
//! handler maps the arguments to the `audit` app's `Command`, calls
//! `app::audit::exec`, and turns the `Outcome` into a payload (STD-02 R2).

use crate::output::{AuditFinding, AuditPayload, AuditRule, Output, Payload};
use canon_core::app::audit::{self, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const AUDIT_EXAMPLES: &str = "\
Examples:
  canon audit
  canon audit --standard STD-01
  canon audit --json

It runs the repository's generated check.sh, and so each portable script
selected for it, as 'canon check' does: from the root, in its own process
group, within the deadline and output cap, with only PATH, HOME, LANG, LC_ALL
and TMPDIR, and with the same refusals (no check.sh, a check.sh generated
for another declaration, a vendored file changed by hand). For each rule
with a script it prints the findings the scripts printed for it, the files
they are in, and the total canon.baseline tolerates for it, over every path.
--standard names the rows to print; the scripts still run whole. With
--json it also lists the findings, by rule, path and line, at most 200, and
says when the list is cut; 'total' counts every finding. Findings never fail
it: it exits 0 whatever the scripts found, and 1 or 2 only when they could
not run. It writes and stores nothing and is not in the audit log.";

/// Arguments to `audit`, and the `audit` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct AuditArgs {
    /// Only these standards, as STD-nn; on the command line a comma
    /// separates them, and in an MCP tool's array each element is one
    /// standard [default: every adopted standard]
    #[arg(long, value_name = "STD-nn", value_delimiter = ',')]
    #[serde(default)]
    pub(crate) standard: Vec<String>,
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

/// Run `audit` through the `audit` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the (empty) audit record.
pub(super) fn run<R>(
    args: AuditArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = audit::Command::Audit {
        root: args.dir,
        standards: args.standard,
    };
    let (outcome, audit) = audit::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// warning when the scripts' output was cut or something outlived them, and
/// a notice when the findings list is cut (STD-01 R34).
fn output(outcome: Outcome) -> Output {
    let Outcome::Audited(audit) = outcome;
    let path = audit.path;
    let mut warnings = Vec::new();
    if audit.output_cut {
        warnings.push(format!(
            "{path}/check.sh printed past the output cap or ended while something held its \
             output; the counts are lower bounds"
        ));
    }
    if audit.unswept {
        warnings.push(format!(
            "{path}/check.sh left processes that could not be stopped"
        ));
    }
    let notice = audit.cut.then(|| {
        format!(
            "{} of {} finding(s) listed; the counts cover all of them",
            audit.findings.len(),
            audit.total
        )
    });
    let payload = AuditPayload {
        root: audit.root.display().to_string(),
        path,
        rules: audit
            .rules
            .into_iter()
            .map(|rule| AuditRule {
                rule: format!("{} §R{}", rule.standard, rule.number),
                findings: rule.findings,
                files: rule.files,
                baseline: rule.baseline,
            })
            .collect(),
        findings: audit
            .findings
            .into_iter()
            .map(|finding| AuditFinding {
                rule: format!("{} §R{}", finding.standard, finding.rule),
                path: finding.path,
                line: finding.line,
                message: finding.message,
            })
            .collect(),
        total: audit.total,
        limit: audit::FINDINGS,
        cut: audit.cut,
        output_cut: audit.output_cut,
    };
    let mut output = Output::new(Payload::Audit(payload));
    output.notice = notice;
    output.warnings = warnings;
    output
}
