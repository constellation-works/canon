//! The `sync` command: make the vendored directory equal to the
//! declaration at one canon commit. The handler maps the arguments to the
//! `sync` app's `Command`, calls `app::sync::exec`, and turns the `Outcome`
//! into a payload (STD-02 R2).

use canon_core::app::sync::{self, Outcome};
use canon_core::format::vendor::report::Change;
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

use crate::output::{
    Output, Payload, SyncChangelog, SyncDeviation, SyncPayload, SyncScript, SyncStandard,
};

pub(super) const SYNC_EXAMPLES: &str = "\
Examples:
  canon sync
  canon sync --canon . --to HEAD
  canon sync --json

It writes the standards canon.toml declares, read from git objects at one
commit, with README.md, canon.lock, check.sh and SHA256SUMS, and rewrites
the managed block in the instruction file. Nothing from the canon runs.
It warns of each check script the sync adds, changes or removes.
It never fills or updates the mirror; 'canon fetch' does. It refuses a
commit the canon's declared URL does not have, asking that URL with your
git credentials, so land a change in the canon before syncing it. That
check writes nothing to the repository, but it may fetch the URL's
objects into the mirror or the --canon clone. With --mirrors it asks no
URL: it refuses a commit no branch or tag had at the last 'canon fetch'
into DIR (such as ~/.canon/canons), for a caller with no network. Review
the diff like a dependency bump, then run 'sh <path>/check.sh'.";

/// Arguments to `sync`, and the `sync` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct SyncArgs {
    /// The canon commit to vendor [default: the mirror's origin/HEAD, or
    /// HEAD of --canon]
    #[arg(long, value_name = "REV")]
    #[serde(default)]
    pub(crate) to: Option<String>,
    /// A local clone of the canon to read instead of the mirror [default:
    /// none; the mirror 'canon fetch' fills]
    #[arg(long, value_name = "DIR")]
    #[serde(default)]
    pub(crate) canon: Option<PathBuf>,
    /// Confirm the commit in DIR's mirrors, not at the canon's URL [default: none; ask the URL]
    #[arg(long, value_name = "DIR")]
    #[serde(default)]
    pub(crate) mirrors: Option<PathBuf>,
    /// The repository's root, where canon.toml is [default: .]
    #[arg(
        long,
        value_name = "DIR",
        default_value = ".",
        hide_default_value = true
    )]
    #[serde(default = "super::here")]
    pub(crate) dir: PathBuf,
}

/// Run `sync` through the `sync` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: SyncArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = sync::Command::Vendor {
        root: args.dir,
        to: args.to,
        canon: args.canon,
        mirrors: args.mirrors,
    };
    let (outcome, audit) = sync::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders. The notice
/// names what was changed (STD-01 R30); each changelog entry, added or
/// added, changed or removed check script and deviation to re-read is a warning, so the
/// reader of the sync's PR sees them.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Synced {
            root,
            url,
            name,
            commit,
            fetched,
            path,
            instruction_file,
            standards,
            retirements,
            removed,
            written,
            changelog,
            scripts,
            deviations,
        } => {
            let root = root.display().to_string();
            let confirmed = fetched
                .as_ref()
                .map(|at| format!("; commit confirmed by the canon fetch of {at}"))
                .unwrap_or_default();
            let notice = format!(
                "{root}: vendored {} standard(s) from the {name} canon at {commit} into {path}; \
                 {written} file(s) written, {} removed, block in {instruction_file}{confirmed}",
                standards.len(),
                removed.len()
            );
            let mut warnings = retirements.clone();
            for entry in &changelog {
                for note in entry
                    .text
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                {
                    warnings.push(format!("{} changelog v{}: {note}", entry.id, entry.version));
                }
            }
            for script in &scripts {
                let review = match script.change {
                    Change::Removed => "CI no longer runs it",
                    Change::Added | Change::Changed => "review it before CI runs it",
                };
                warnings.push(format!(
                    "check script {}: {path}/{}; {review}",
                    script.change.as_str(),
                    script.path
                ));
            }
            for deviation in &deviations {
                warnings.push(format!(
                    "deviation from {} changed in v{}: re-read {}",
                    deviation.rule, deviation.version, deviation.decision
                ));
            }
            let payload = SyncPayload {
                root,
                url,
                name,
                commit,
                fetched,
                path,
                instruction_file,
                standards: standards
                    .into_iter()
                    .map(|standard| SyncStandard {
                        id: standard.id,
                        version: standard.version,
                        from: standard.from,
                    })
                    .collect(),
                retirements,
                removed,
                written,
                changelog: changelog
                    .into_iter()
                    .map(|entry| SyncChangelog {
                        id: entry.id,
                        version: entry.version,
                        text: entry.text,
                    })
                    .collect(),
                scripts: scripts
                    .into_iter()
                    .map(|script| SyncScript {
                        path: script.path,
                        change: script.change.as_str().to_owned(),
                    })
                    .collect(),
                deviations: deviations
                    .into_iter()
                    .map(|deviation| SyncDeviation {
                        rule: deviation.rule,
                        decision: deviation.decision,
                        version: deviation.version,
                    })
                    .collect(),
            };
            let mut output = Output::new(Payload::Sync(payload));
            output.notice = Some(notice);
            output.warnings = warnings;
            output
        }
    }
}
