//! The `status` command: one reading of a canon and its adopters at one
//! canon commit. The handler maps the arguments to the `status` app's
//! `Command`, calls `app::status::exec`, and turns the `Outcome` into a
//! payload (STD-02 R2).

use crate::output::{
    LintPayload, Output, PATHS_SHOWN, Payload, StatusAdopter, StatusBaseline, StatusInbox,
    StatusIntegrity, StatusLint, StatusOldest, StatusPayload, StatusPin, StatusScript,
    StatusStandard, StatusUpkeep,
};
use canon_core::app::inbox::{Unresolved, timestamp};
use canon_core::app::status::{self, Adopter, Outcome, Reading, Upkeep};
use canon_core::format::vendor::integrity::State;
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const STATUS_EXAMPLES: &str = "\
Examples:
  canon status --clones ..
  canon status ../my-canon --rev HEAD
  canon status --clones .. --json | jq '.adopters[] | select(.state == \"unread\")'

It reads the canon at one commit, and each [[canon.adopter]] from its clone
<clones>/<name> at origin/<branch>, from git objects: nothing is fetched
or run. For each adopter it names the check scripts of its pinned
standards that differ from the canon's, and the total its canon.baseline
records per rule. --report writes pages to the named directory. An
adopter with no clone or ref is listed as unread, with the reason. Exits
0 whatever is out of step.";

/// Arguments to `status`, and the `status` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct StatusArgs {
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
    /// [default: none; every adopter is unread]
    #[arg(long, value_name = "DIR")]
    #[serde(default)]
    pub(crate) clones: Option<PathBuf>,
    /// Task ids confirmed closed by the caller, for reviewing debts [default: none]
    #[arg(long = "closed-task", value_name = "ID")]
    #[serde(default)]
    pub(crate) closed_tasks: Vec<String>,
    /// Write standard pages and an adopter matrix to this directory
    /// [default: none, no files are written]
    #[arg(long, value_name = "DIR")]
    #[serde(default)]
    pub(crate) report: Option<PathBuf>,
}

/// The default directory: the one the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `status` through the `status` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the (empty) audit record.
pub(super) fn run<R>(
    args: StatusArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = status::Command::Read {
        dir: args.dir,
        rev: args.rev,
        clones: args.clones,
        closed_tasks: args.closed_tasks.into_iter().collect(),
        report: args.report,
    };
    let (outcome, audit) = status::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with one
/// notice: the commit, the lint, the adopters read and the upkeep.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Read {
            dir,
            commit,
            report,
            standards,
            adopters,
            upkeep,
            inbox,
        } => {
            let dir = dir.display().to_string();
            let linted = LintPayload::new(dir.clone(), Some(commit.clone()), &report);
            let lint = StatusLint {
                ok: linted.ok,
                error_count: linted.error_count,
                warning_count: linted.warning_count,
            };
            let adopters: Vec<StatusAdopter> = adopters.into_iter().map(adopter).collect();
            let read = adopters
                .iter()
                .filter(|adopter| adopter.reason.is_none())
                .count();
            let unsupported = adopters.iter().filter_map(|adopter| {
                adopter
                    .detail
                    .as_ref()
                    .map(|detail| format!("adopter {}: {detail}", adopter.name))
            });
            let unsupported: Vec<String> = unsupported.collect();
            let decisions: Vec<String> = adopters
                .iter()
                .flat_map(|adopter| {
                    adopter.findings.iter().map(|finding| {
                        format!("{}: {}: {}", adopter.name, finding.code, finding.message)
                    })
                })
                .collect();
            let unpublished: Vec<String> = adopters
                .iter()
                .filter(|adopter| adopter.published == Some(false))
                .map(|adopter| {
                    format!(
                        "adopter {}: canon.lock pins {}, which is not reachable from the canon's local origin-tracking refs; fetch origin and check the source, including tags",
                        adopter.name,
                        adopter.locked_commit.as_deref().unwrap_or("-")
                    )
                })
                .collect();
            let recorded: Vec<String> = adopters.iter().flat_map(recorded).collect();
            let shadowed = inbox
                .as_ref()
                .ok()
                .and_then(|unresolved| super::inbox::shadowed_warning(unresolved.shadowed));
            let notice = format!(
                "{dir} at {commit}: {}; {read} adopter(s) read, {} unread; {}; {}{}",
                linted_phrase(&lint),
                adopters.len() - read,
                upkeep_phrase(&upkeep),
                inbox_phrase(&inbox),
                if read == 0 {
                    ""
                } else {
                    "; adopters as of their clones' last fetch (nothing fetched; see `fetched`)"
                }
            );
            let payload = StatusPayload {
                dir,
                commit,
                lint,
                standards: standards
                    .into_iter()
                    .map(|standard| StatusStandard {
                        id: standard.id,
                        version: standard.version,
                        tree: standard.tree,
                    })
                    .collect(),
                adopters,
                upkeep: StatusUpkeep {
                    every: upkeep.every,
                    changes: upkeep.changes,
                    due: upkeep.due(),
                    since: upkeep.since,
                    unknown: upkeep.unknown,
                },
                inbox: status_inbox(inbox),
            };
            let mut output = Output::new(Payload::Status(payload));
            output.warnings.extend(decisions);
            output.warnings.extend(shadowed);
            output.warnings.extend(unsupported);
            output.warnings.extend(unpublished);
            output.warnings.extend(recorded);
            output.notice = Some(notice);
            output
        }
    }
}

/// One adopter as the payload carries it.
fn adopter(adopter: Adopter) -> StatusAdopter {
    let Adopter {
        name,
        clone,
        reference,
        commit,
        fetched,
        reading,
    } = adopter;
    let clone = clone.map(|clone| clone.display().to_string());
    match reading {
        Reading::Unread(reason) => StatusAdopter {
            findings: Vec::new(),
            principles_distance: None,
            name,
            clone,
            reference,
            commit,
            fetched,
            state: "unread",
            reason: Some(reason.as_str()),
            error: reason.code(),
            detail: reason.detail().map(str::to_owned),
            lock: None,
            locked_commit: None,
            published: None,
            pins: Vec::new(),
            integrity: None,
            block: None,
            scripts: Vec::new(),
            baseline: Vec::new(),
            baseline_error: None,
        },
        Reading::Read(vendored) => {
            let state = match vendored.integrity.state {
                State::Ok => "ok",
                State::Tampered => "tampered",
                State::NotChecked => "not_checked",
                State::LegacyLayout => "legacy_layout",
            };
            let (baseline, baseline_error) = match vendored.baseline {
                Ok(totals) => (totals, None),
                Err(code) => (Vec::new(), Some(code)),
            };
            let mut paths = vendored.integrity.paths;
            let paths_omitted = paths.len().saturating_sub(PATHS_SHOWN);
            paths.truncate(PATHS_SHOWN);
            StatusAdopter {
                findings: vendored.findings.iter().map(Into::into).collect(),
                principles_distance: vendored.principles_distance,
                name,
                clone,
                reference,
                commit,
                fetched,
                state: "read",
                reason: None,
                error: None,
                detail: None,
                lock: Some(vendored.lock),
                locked_commit: vendored.locked,
                published: vendored.published,
                pins: vendored
                    .pins
                    .into_iter()
                    .map(|pin| StatusPin {
                        id: pin.id,
                        pinned: pin.pinned,
                        current: pin.canon,
                        behind: pin
                            .canon
                            .map(|canon| i64::from(canon) - i64::from(pin.pinned)),
                        distance: pin.distance.as_str(),
                    })
                    .collect(),
                integrity: Some(StatusIntegrity {
                    state,
                    paths,
                    paths_omitted,
                }),
                block: Some(vendored.block),
                scripts: vendored
                    .scripts
                    .into_iter()
                    .map(|script| StatusScript {
                        path: script.path,
                        change: script.change.as_str(),
                    })
                    .collect(),
                baseline: baseline
                    .into_iter()
                    .map(|total| StatusBaseline {
                        rule: total.rule,
                        count: total.count,
                    })
                    .collect(),
                baseline_error,
            }
        }
    }
}

/// What an adopter's copy holds that the owner should see without running
/// anything: the check scripts that differ from the canon's, and the
/// findings its baseline tolerates per rule. Each list is cut at
/// [`PATHS_SHOWN`]; `--json` has them whole.
fn recorded(adopter: &StatusAdopter) -> Vec<String> {
    let mut lines = Vec::new();
    if !adopter.scripts.is_empty() {
        let shown: Vec<String> = adopter
            .scripts
            .iter()
            .take(PATHS_SHOWN)
            .map(|script| format!("{} ({})", script.path, script.change))
            .collect();
        lines.push(format!(
            "adopter {}: {} check script(s) differ from the canon's: {}{}",
            adopter.name,
            adopter.scripts.len(),
            shown.join(", "),
            more(adopter.scripts.len())
        ));
    }
    if !adopter.baseline.is_empty() {
        let shown: Vec<String> = adopter
            .baseline
            .iter()
            .take(PATHS_SHOWN)
            .map(|total| format!("{} {}", total.rule, total.count))
            .collect();
        lines.push(format!(
            "adopter {}: canon.baseline records {}{}",
            adopter.name,
            shown.join(", "),
            more(adopter.baseline.len())
        ));
    }
    if let Some(code) = adopter.baseline_error {
        lines.push(format!(
            "adopter {}: canon.baseline could not be read ({code})",
            adopter.name
        ));
    }
    lines
}

/// `, and N more` for the entries a list cut at [`PATHS_SHOWN`] leaves out.
fn more(total: usize) -> String {
    match total.checked_sub(PATHS_SHOWN) {
        Some(left) if left > 0 => format!(", and {left} more"),
        Some(_) | None => String::new(),
    }
}

/// The lint as the notice says it.
fn linted_phrase(lint: &StatusLint) -> String {
    if lint.error_count == 0 && lint.warning_count == 0 {
        "lint clean".to_owned()
    } else {
        format!(
            "lint {} error(s), {} warning(s)",
            lint.error_count, lint.warning_count
        )
    }
}

/// The upkeep as the notice says it.
fn upkeep_phrase(upkeep: &Upkeep) -> String {
    let Some(changes) = upkeep.changes else {
        let why = upkeep.unknown.unwrap_or("not counted");
        return format!("upkeep unknown ({why})");
    };
    match upkeep.every {
        Some(every) if changes >= every => format!("upkeep due ({changes}/{every})"),
        Some(every) => format!("upkeep not due ({changes}/{every})"),
        None => format!("upkeep not configured ({changes} change(s))"),
    }
}

/// The inbox section of the payload.
fn status_inbox(inbox: Result<Unresolved, &'static str>) -> StatusInbox {
    match inbox {
        Ok(unresolved) => StatusInbox {
            gap: Some(unresolved.gap),
            miss: Some(unresolved.miss),
            correction: Some(unresolved.correction),
            oldest: unresolved.oldest.map(|oldest| StatusOldest {
                id: oldest.id.to_string(),
                kind: oldest.kind.as_str(),
                filed: timestamp(oldest.filed),
            }),
            bad: Some(unresolved.bad),
            error: None,
        },
        Err(code) => StatusInbox {
            gap: None,
            miss: None,
            correction: None,
            oldest: None,
            bad: None,
            error: Some(code),
        },
    }
}

/// The inbox as the notice says it.
fn inbox_phrase(inbox: &Result<Unresolved, &'static str>) -> String {
    match inbox {
        Err(code) => format!("inbox not read ({code})"),
        Ok(unresolved) => {
            let open = unresolved.gap + unresolved.miss + unresolved.correction;
            let mut phrase = match &unresolved.oldest {
                None => String::from("inbox: none unresolved"),
                Some(oldest) => format!(
                    "inbox: {open} unresolved ({} gap, {} miss, {} correction), oldest {} {}",
                    unresolved.gap, unresolved.miss, unresolved.correction, oldest.kind, oldest.id
                ),
            };
            if unresolved.bad > 0 {
                phrase.push_str(&format!(", {} bad row(s)", unresolved.bad));
            }
            phrase
        }
    }
}
