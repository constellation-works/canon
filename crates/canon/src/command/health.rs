//! The `health` command: the readings of design §10 at one canon commit,
//! each available with its values or unavailable with the reason. The
//! handler maps the arguments to the `health` app's `Command`, calls
//! `app::health::exec`, and turns the `Outcome` into a payload (STD-02 R2).

use crate::output::{
    HealthAdopter, HealthAdopters, HealthAnswered, HealthChecks, HealthCount, HealthFiled,
    HealthMonth, HealthOrigin, HealthPart, HealthPass, HealthPayload, HealthReading, HealthRepo,
    HealthValue, Output, Payload,
};
use canon_core::app::health::{self, Adopter, Health, Outcome, Reading};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

pub(super) const HEALTH_EXAMPLES: &str = "\
Examples:
  canon health
  canon health ../my-canon --rev HEAD --clones ..
  canon health --json | jq '.readings[] | select(.available | not)'

It reads the canon at one commit from git objects, the inbox from the local
store, and each [[canon.adopter]] from its clone <clones>/<name> at
origin/<branch>: nothing is fetched, filed or written. A reading whose
source is missing is reported as unavailable, with the reason, never as
zero. Exits 0 whatever it reports.";

/// Arguments to `health`, and the `health` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct HealthArgs {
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
    /// [default: none; the per-adopter coverage is unavailable]
    #[arg(long, value_name = "DIR")]
    #[serde(default)]
    pub(crate) clones: Option<PathBuf>,
}

/// The default directory: the one the command runs in.
fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run `health` through the `health` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the (empty) audit record.
pub(super) fn run<R>(
    args: HealthArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = health::Command::Read {
        dir: args.dir,
        rev: args.rev,
        clones: args.clones,
    };
    let (outcome, audit) = health::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with one
/// notice: the commit and how many readings are unavailable.
fn output(outcome: Outcome) -> Output {
    let Outcome::Read(health) = outcome;
    let payload = payload(*health);
    let missing = payload
        .readings
        .iter()
        .filter(|reading| !reading.available)
        .count();
    let notice = format!(
        "{} at {}: {} reading(s), {missing} unavailable",
        payload.dir,
        payload.commit,
        payload.readings.len()
    );
    let mut output = Output::new(Payload::Health(payload));
    output.notice = Some(notice);
    output
}

/// Every reading, in the design's order.
fn payload(health: Health) -> HealthPayload {
    let Health {
        dir,
        commit,
        rules,
        checks,
        adopters,
        origins,
        inbox_bad,
        corrections,
        by_rule,
        changes,
        upkeep,
        foresight,
    } = health;
    let due = upkeep.due.due();
    let readings = vec![
        available(
            "rules",
            HealthValue::Rules {
                standards: rules
                    .into_iter()
                    .map(|count| HealthCount {
                        id: count.id,
                        live: count.live,
                        retired: count.retired,
                        budget: count.budget,
                        over: count.budget.is_some_and(|line| count.live > line),
                    })
                    .collect(),
            },
        ),
        available(
            "coverage",
            HealthValue::Coverage {
                standards: checks
                    .into_iter()
                    .map(|found| HealthChecks {
                        id: found.id,
                        portable: found.portable,
                        local: found.local,
                        partial: found.partial,
                        review: found.review,
                    })
                    .collect(),
                per_adopter: part(adopters, |adopters| HealthAdopters {
                    adopters: adopters.into_iter().map(adopter).collect(),
                }),
            },
        ),
        available(
            "origins",
            HealthValue::Origins {
                origins: origins
                    .into_iter()
                    .map(|(origin, rules)| HealthOrigin { origin, rules })
                    .collect(),
            },
        ),
        reading("corrections", corrections, |found| {
            HealthValue::Corrections {
                weeks: found.weeks,
                repos: found
                    .repos
                    .into_iter()
                    .map(|repo| HealthRepo {
                        repo: repo.repo,
                        total: repo.total,
                        weeks: repo.weeks,
                    })
                    .collect(),
            }
        }),
        reading("inbox_by_rule", by_rule, |found| HealthValue::ByRule {
            rules: found
                .rules
                .into_iter()
                .map(|filed| HealthFiled {
                    rule: filed.rule,
                    kind: filed.kind,
                    open: filed.open,
                    drafted: filed.drafted,
                    applied: filed.applied,
                    rejected: filed.rejected,
                    covered: filed.covered,
                })
                .collect(),
            answered: found
                .answered
                .into_iter()
                .map(|kind| HealthAnswered {
                    kind: kind.kind,
                    answered: kind.answered,
                    undated: kind.undated,
                    early: kind.early,
                    median_days: kind.median_days,
                    max_days: kind.max_days,
                })
                .collect(),
        }),
        reading("rule_changes", changes, |found| HealthValue::Changes {
            months: found
                .months
                .into_iter()
                .map(|month| HealthMonth {
                    month: month.month,
                    added: month.added,
                    changed: month.changed,
                    merged: month.merged,
                    retired: month.retired,
                })
                .collect(),
            unknown_added: found.unknown_added,
            undated: found.undated,
        }),
        available(
            "upkeep",
            HealthValue::Upkeep {
                every: upkeep.due.every,
                changes: upkeep.due.changes,
                since: upkeep.due.since,
                due,
                unknown: upkeep.due.unknown,
                last: part(upkeep.last, |pass| HealthPass {
                    date: pass.date,
                    changes: pass.changes,
                    retired: pass.retired,
                    merged: pass.merged,
                    gated: pass.gated,
                    kept: pass.kept,
                }),
            },
        ),
        reading("foresight", foresight, |found| HealthValue::Foresight {
            questions: found.questions,
            answered: found.answered,
            unanswered: found.unanswered,
        }),
    ];
    HealthPayload {
        dir: dir.display().to_string(),
        commit,
        inbox_bad,
        readings,
    }
}

/// A reading whose source is always present.
fn available(id: &'static str, value: HealthValue) -> HealthReading {
    HealthReading {
        reading: id,
        available: true,
        reason: None,
        value: Some(value),
    }
}

/// A reading whose source may be missing, its values made by `make`.
fn reading<T>(
    id: &'static str,
    found: Reading<T>,
    make: impl FnOnce(T) -> HealthValue,
) -> HealthReading {
    match found {
        Reading::Available(found) => available(id, make(found)),
        Reading::Unavailable(reason) => HealthReading {
            reading: id,
            available: false,
            reason: Some(reason),
            value: None,
        },
    }
}

/// A part of a reading whose source may be missing, its values made by
/// `make`.
fn part<T, U>(found: Reading<T>, make: impl FnOnce(T) -> U) -> HealthPart<U> {
    match found {
        Reading::Available(found) => HealthPart {
            available: true,
            reason: None,
            value: Some(make(found)),
        },
        Reading::Unavailable(reason) => HealthPart {
            available: false,
            reason: Some(reason),
            value: None,
        },
    }
}

/// One adopter as the payload carries it.
fn adopter(adopter: Adopter) -> HealthAdopter {
    match adopter.gates {
        Ok(gates) => HealthAdopter {
            name: adopter.name,
            reason: None,
            error: None,
            portable: Some(gates.portable),
            gated: Some(gates.gated),
            partial: Some(gates.partial),
            ungated: Some(gates.ungated),
            review: Some(gates.review),
            stale: gates.stale,
        },
        Err(unread) => HealthAdopter {
            name: adopter.name,
            reason: Some(unread.as_str()),
            error: unread.code(),
            portable: None,
            gated: None,
            partial: None,
            ungated: None,
            review: None,
            stale: Vec::new(),
        },
    }
}
