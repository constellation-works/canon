//! The `health` payload and its human view: each reading of design §10 in
//! order, available with its values or unavailable with its reason.

use serde::Serialize;
use std::fmt::Write as _;

/// The readings as every output mode sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthPayload {
    /// The canon repository's root, as given.
    pub(crate) dir: String,
    /// The full commit id read.
    pub(crate) commit: String,
    /// Inbox rows that could not be read; `null` when the inbox was not.
    pub(crate) inbox_bad: Option<usize>,
    /// Each reading, in the design's order.
    pub(crate) readings: Vec<HealthReading>,
}

/// One reading: its values, or why its source is missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthReading {
    /// Its id: `rules`, `coverage`, `origins`, `corrections`,
    /// `inbox_by_rule`, `rule_changes`, `upkeep` or `foresight`.
    pub(crate) reading: &'static str,
    /// Whether its source was read.
    pub(crate) available: bool,
    /// Why it was not; `null` when it was.
    pub(crate) reason: Option<&'static str>,
    /// Its values, beside the fields above; none when unavailable.
    #[serde(flatten)]
    pub(crate) value: Option<HealthValue>,
}

/// A part of a reading whose source may be missing apart from the rest:
/// coverage per adopter, and upkeep's last pass.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthPart<T> {
    /// Whether its source was read.
    pub(crate) available: bool,
    /// Why it was not; `null` when it was.
    pub(crate) reason: Option<&'static str>,
    /// Its values, beside the fields above; none when unavailable.
    #[serde(flatten)]
    pub(crate) value: Option<T>,
}

/// Coverage per adopter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthAdopters {
    /// One per declared adopter.
    pub(crate) adopters: Vec<HealthAdopter>,
}

/// The last closed pass's counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthPass {
    /// `YYYY-MM-DD`.
    pub(crate) date: String,
    /// The version bumps it counted.
    pub(crate) changes: u32,
    /// Rules retired.
    pub(crate) retired: u32,
    /// Rules merged.
    pub(crate) merged: u32,
    /// Review rules gated.
    pub(crate) gated: u32,
    /// Rules kept.
    pub(crate) kept: u32,
}

/// The values of one reading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum HealthValue {
    /// `rules`.
    Rules {
        /// One per standard.
        standards: Vec<HealthCount>,
    },
    /// `coverage`.
    Coverage {
        /// One per standard.
        standards: Vec<HealthChecks>,
        /// Per adopter; unavailable without `--clones`.
        per_adopter: HealthPart<HealthAdopters>,
    },
    /// `origins`.
    Origins {
        /// One per origin, in the format's order.
        origins: Vec<HealthOrigin>,
    },
    /// `corrections`.
    Corrections {
        /// The ISO weeks of the window, oldest first.
        weeks: Vec<String>,
        /// One per repository.
        repos: Vec<HealthRepo>,
    },
    /// `inbox_by_rule`.
    ByRule {
        /// One per rule and kind.
        rules: Vec<HealthFiled>,
        /// One per kind.
        answered: Vec<HealthAnswered>,
    },
    /// `rule_changes`.
    Changes {
        /// One per month.
        months: Vec<HealthMonth>,
        /// Rules added on an unknown date.
        unknown_added: u32,
        /// Dates that are not a calendar date, counted in no month.
        undated: u32,
    },
    /// `upkeep`.
    Upkeep {
        /// Changes between passes; `null` when none is declared.
        every: Option<u32>,
        /// Changes since the last pass; `null` when they cannot be counted.
        changes: Option<u32>,
        /// The last pass's commit; `null` before the first.
        since: Option<String>,
        /// Whether a pass is due; `null` when unknown.
        due: Option<bool>,
        /// Why the changes cannot be counted.
        unknown: Option<&'static str>,
        /// The last closed pass; unavailable without `UPKEEP.md`.
        last: HealthPart<HealthPass>,
    },
    /// `foresight`.
    Foresight {
        /// Questions shipped.
        questions: u32,
        /// Those answered.
        answered: u32,
        /// The ids of the rest.
        unanswered: Vec<String>,
    },
}

/// One standard's rules against its budget.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthCount {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Live rules.
    pub(crate) live: u32,
    /// Retired rules.
    pub(crate) retired: u32,
    /// Its budget line; `null` when none.
    pub(crate) budget: Option<u32>,
    /// Whether the live rules pass the line.
    pub(crate) over: bool,
}

/// What enforces one standard's live rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthChecks {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Portable.
    pub(crate) portable: u32,
    /// Local, whole.
    pub(crate) local: u32,
    /// Local, partial.
    pub(crate) partial: u32,
    /// Review.
    pub(crate) review: u32,
}

/// One adopter's gates, or why it was not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthAdopter {
    /// Its name.
    pub(crate) name: String,
    /// Why it was not read; `null` when it was.
    pub(crate) reason: Option<&'static str>,
    /// The reader's code of an unreadable one.
    pub(crate) error: Option<&'static str>,
    /// Portable rules.
    pub(crate) portable: Option<u32>,
    /// Local rules gated.
    pub(crate) gated: Option<u32>,
    /// Local rules gated in part.
    pub(crate) partial: Option<u32>,
    /// Local rules with no gate.
    pub(crate) ungated: Option<u32>,
    /// Review rules.
    pub(crate) review: Option<u32>,
    /// Gate keys naming no live rule.
    pub(crate) stale: Vec<String>,
}

/// The live rules of one origin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthOrigin {
    /// The origin.
    pub(crate) origin: &'static str,
    /// Its live rules.
    pub(crate) rules: u32,
}

/// One repository's corrections.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthRepo {
    /// The repository; `null` for items filed with none.
    pub(crate) repo: Option<String>,
    /// All its corrections.
    pub(crate) total: u32,
    /// Those of each week of the window.
    pub(crate) weeks: Vec<u32>,
}

/// The gaps or misses naming one rule, by state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthFiled {
    /// `STD-nn §Rn`, `STD-nn new` or `new`.
    pub(crate) rule: String,
    /// `gap` or `miss`.
    pub(crate) kind: &'static str,
    /// Open.
    pub(crate) open: u32,
    /// Drafted.
    pub(crate) drafted: u32,
    /// Applied.
    pub(crate) applied: u32,
    /// Rejected.
    pub(crate) rejected: u32,
    /// Covered.
    pub(crate) covered: u32,
}

/// How long one kind's applied items waited for their version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthAnswered {
    /// `gap` or `miss`.
    pub(crate) kind: &'static str,
    /// Applied items whose version is dated.
    pub(crate) answered: u32,
    /// Those whose version is not.
    pub(crate) undated: u32,
    /// Those whose version is dated before they were filed, left out of
    /// the median and the maximum.
    pub(crate) early: u32,
    /// The median days; `null` with none.
    pub(crate) median_days: Option<i64>,
    /// The longest.
    pub(crate) max_days: Option<i64>,
}

/// One month's rule changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HealthMonth {
    /// `YYYY-MM`.
    pub(crate) month: String,
    /// Added.
    pub(crate) added: u32,
    /// Changed.
    pub(crate) changed: u32,
    /// Merged.
    pub(crate) merged: u32,
    /// Retired.
    pub(crate) retired: u32,
}

/// The human view: one block per reading.
pub(crate) fn to_text(payload: &HealthPayload) -> String {
    let mut out = String::new();
    for reading in &payload.readings {
        let title = reading.reading.to_uppercase().replace('_', " ");
        let Some(value) = &reading.value else {
            let _ = writeln!(
                out,
                "{title}: unavailable ({})",
                reading.reason.unwrap_or("unknown")
            );
            continue;
        };
        let _ = writeln!(out, "{title}");
        block(&mut out, value);
    }
    out
}

/// The lines of one available reading.
fn block(out: &mut String, value: &HealthValue) {
    match value {
        HealthValue::Rules { standards } => {
            for count in standards {
                let budget = count
                    .budget
                    .map_or_else(|| "no budget".to_owned(), |line| format!("budget {line}"));
                let over = if count.over { ", over" } else { "" };
                let _ = writeln!(
                    out,
                    "  {}  {} live, {} retired; {budget}{over}",
                    count.id, count.live, count.retired
                );
            }
        }
        HealthValue::Coverage {
            standards,
            per_adopter,
        } => {
            for checks in standards {
                let _ = writeln!(
                    out,
                    "  {}  portable {}, local {}, partial {}, review {}",
                    checks.id, checks.portable, checks.local, checks.partial, checks.review
                );
            }
            match &per_adopter.value {
                None => {
                    let reason = per_adopter.reason.unwrap_or("unknown");
                    let _ = writeln!(out, "  per adopter: unavailable ({reason})");
                }
                Some(found) => {
                    for adopter in &found.adopters {
                        adopter_line(out, adopter);
                    }
                }
            }
        }
        HealthValue::Origins { origins } => {
            let parts: Vec<String> = origins
                .iter()
                .map(|origin| format!("{} {}", origin.origin, origin.rules))
                .collect();
            let _ = writeln!(out, "  {}", parts.join(", "));
        }
        HealthValue::Corrections { weeks, repos } => {
            let (Some(first), Some(last)) = (weeks.first(), weeks.last()) else {
                return;
            };
            let _ = writeln!(out, "  weeks {first} to {last}");
            if repos.is_empty() {
                let _ = writeln!(out, "  none filed");
            }
            for repo in repos {
                let counts: Vec<String> = repo.weeks.iter().map(u32::to_string).collect();
                let _ = writeln!(
                    out,
                    "  {}  {} in all; by week {}",
                    repo.repo.as_deref().unwrap_or("(no repo)"),
                    repo.total,
                    counts.join(" ")
                );
            }
        }
        HealthValue::ByRule { rules, answered } => {
            if rules.is_empty() {
                let _ = writeln!(out, "  none filed");
            }
            for filed in rules {
                let _ = writeln!(
                    out,
                    "  {} {}  open {}, drafted {}, applied {}, rejected {}, covered {}",
                    filed.rule,
                    filed.kind,
                    filed.open,
                    filed.drafted,
                    filed.applied,
                    filed.rejected,
                    filed.covered
                );
            }
            for kind in answered {
                let days = |value: Option<i64>| {
                    value.map_or_else(|| "-".to_owned(), |days| days.to_string())
                };
                let _ = writeln!(
                    out,
                    "  {} answered {}, undated {}, dated before filing {}; days median {}, max {}",
                    kind.kind,
                    kind.answered,
                    kind.undated,
                    kind.early,
                    days(kind.median_days),
                    days(kind.max_days)
                );
            }
        }
        HealthValue::Changes {
            months,
            unknown_added,
            undated,
        } => {
            for month in months {
                let _ = writeln!(
                    out,
                    "  {}  added {}, changed {}, merged {}, retired {}",
                    month.month, month.added, month.changed, month.merged, month.retired
                );
            }
            if *unknown_added > 0 {
                let _ = writeln!(out, "  added on an unknown date: {unknown_added}");
            }
            if *undated > 0 {
                let _ = writeln!(out, "  not a calendar date, in no month: {undated}");
            }
        }
        HealthValue::Upkeep {
            every,
            changes,
            due,
            unknown,
            last,
            ..
        } => {
            let changes = changes.map_or_else(
                || format!("unknown ({})", unknown.unwrap_or("unknown")),
                |count| plural(count, "change"),
            );
            let due = match (due, every) {
                (Some(true), _) => "due".to_owned(),
                (Some(false), Some(every)) => format!("not due (every {every})"),
                _ => "no schedule".to_owned(),
            };
            let _ = writeln!(out, "  {changes} since the last pass; {due}");
            match &last.value {
                None => {
                    let reason = last.reason.unwrap_or("unknown");
                    let _ = writeln!(out, "  last pass: unavailable ({reason})");
                }
                Some(pass) => {
                    let _ = writeln!(
                        out,
                        "  last pass {}: {}, retired {}, merged {}, gated {}, kept {}",
                        pass.date,
                        plural(pass.changes, "change"),
                        pass.retired,
                        pass.merged,
                        pass.gated,
                        pass.kept
                    );
                }
            }
        }
        HealthValue::Foresight {
            questions,
            answered,
            unanswered,
        } => {
            let _ = writeln!(out, "  {answered} of {questions} answered");
            if !unanswered.is_empty() {
                let _ = writeln!(out, "  unanswered: {}", unanswered.join(", "));
            }
        }
    }
}

/// One adopter's coverage line.
fn adopter_line(out: &mut String, adopter: &HealthAdopter) {
    if let Some(reason) = adopter.reason {
        let _ = writeln!(out, "  {}  unread ({reason})", adopter.name);
        return;
    }
    let count = |value: Option<u32>| value.unwrap_or_default();
    let stale = if adopter.stale.is_empty() {
        String::new()
    } else {
        format!("; stale gates: {}", adopter.stale.join(", "))
    };
    let _ = writeln!(
        out,
        "  {}  portable {}, gated {}, partial {}, ungated {}, review {}{stale}",
        adopter.name,
        count(adopter.portable),
        count(adopter.gated),
        count(adopter.partial),
        count(adopter.ungated),
        count(adopter.review),
    );
}

/// `count` and `noun`, with an `s` unless it is one.
fn plural(count: u32, noun: &str) -> String {
    if count == 1 {
        format!("{count} {noun}")
    } else {
        format!("{count} {noun}s")
    }
}
