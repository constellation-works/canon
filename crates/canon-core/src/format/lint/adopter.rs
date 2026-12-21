//! A format 2 adopter's record checked against what it reads beside it
//! (docs/format.md §9.7): the vendored vocabulary, its own files and
//! decisions, its generated `check.sh`, and the canon's [`View`]. Each
//! function is pure; a caller reads the files and the canon.

use std::collections::BTreeSet;

use super::{Problem, Severity, View};
use crate::format::baseline::{self, Fault};
use crate::format::cite;
use crate::format::config::Adopt;
use crate::format::date;
use crate::format::glob;
use crate::format::ledger;
use crate::format::principle::{Principles, Resolved};
use crate::format::vocabulary::Vocabulary;

/// The name an adopter's problems are reported under.
const ADOPT: &str = "adopt";

/// The line of a generated `check.sh` that records the profile it runs for.
pub const PROFILE_RECORD: &str = "# canon profile:";

/// The line of a generated `check.sh` that records the declines it honours.
pub const DECLINED_RECORD: &str = "# canon declined:";

/// One problem under `adopt`.
fn problem(code: &'static str, severity: Severity, message: String) -> Problem {
    Problem {
        standard: ADOPT.to_owned(),
        code,
        severity,
        message,
    }
}

/// Each profile key the record names (in `profile`, a decline's
/// `subgroup` and an `[adopt.binds]` key `STD-nn/<key>`) that is not a
/// profile key of the vocabulary or an alias of one (`profile_unknown`).
#[must_use]
pub fn profile_keys(adopt: &Adopt, vocabulary: &Vocabulary) -> Vec<Problem> {
    let mut named: Vec<(String, &str)> = Vec::new();
    for key in adopt.profile.iter().flatten() {
        named.push(("[adopt] profile".to_owned(), key));
    }
    for declined in &adopt.declined {
        if let Some(key) = &declined.subgroup {
            named.push((format!("[[adopt.declined]] {}", declined.standard), key));
        }
    }
    for bind in adopt.binds.keys() {
        if let Some((id, key)) = bind.split_once('/') {
            named.push((format!("[adopt.binds] {id}"), key));
        }
    }
    named
        .into_iter()
        .filter(|(_, key)| vocabulary.profile_key(key).is_none())
        .map(|(table, key)| {
            problem(
                "profile_unknown",
                Severity::Error,
                format!(
                    "canon.toml: {table} names {key:?}, which is not a profile key of \
                    vocabulary.toml"
                ),
            )
        })
        .collect()
}

/// Each deviation or decline whose `decision` names a file `read` does not
/// find, or an anchor that file lacks (`deviation_decision_missing`).
/// `read` gives a file's text by its path from the repository root.
#[must_use]
pub fn decisions(adopt: &Adopt, read: impl Fn(&str) -> Option<String>) -> Vec<Problem> {
    let mut problems = Vec::new();
    let named = adopt
        .deviation
        .iter()
        .map(|deviation| {
            (
                format!("[[adopt.deviation]] {}", deviation.rule),
                &deviation.decision,
            )
        })
        .chain(adopt.declined.iter().map(|declined| {
            (
                format!("[[adopt.declined]] {}", declined.standard),
                &declined.decision,
            )
        }));
    for (table, decision) in named.filter(|(_, decision)| !decision.is_empty()) {
        let (path, anchor) = match decision.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor)),
            None => (decision.as_str(), None),
        };
        let reason = match read(path) {
            None => Some(format!("{path} does not exist")),
            Some(text) => anchor
                .filter(|anchor| !anchors(&text).contains(*anchor))
                .map(|anchor| format!("{path} has no #{anchor}")),
        };
        if let Some(reason) = reason {
            problems.push(problem(
                "deviation_decision_missing",
                Severity::Error,
                format!("canon.toml: {table}: decision {decision:?}: {reason}"),
            ));
        }
    }
    problems
}

/// The anchors a Markdown file defines: each heading's slug, as a forge
/// renders it (lowercase, punctuation but `-` and `_` dropped, spaces as
/// `-`), and each `<a id="…">` or `{#…}`.
#[must_use]
pub fn anchors(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            let heading = trimmed.trim_start_matches('#').trim();
            let slug: String = heading
                .to_lowercase()
                .chars()
                .filter(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_'))
                .map(|ch| if ch == ' ' { '-' } else { ch })
                .collect();
            found.insert(slug);
        }
        for (open, close) in [("id=\"", '"'), ("{#", '}')] {
            let mut rest = line;
            while let Some(start) = rest.find(open) {
                rest = &rest[start + open.len()..];
                if let Some(end) = rest.find(close) {
                    found.insert(rest[..end].to_owned());
                }
            }
        }
    }
    found
}

/// The profile in effect: every profile key when the record has no
/// `profile`; otherwise each declared key (an alias read as its key) and
/// each key whose `detect` globs match one of `files`.
#[must_use]
pub fn profile_in_effect(
    adopt: &Adopt,
    vocabulary: &Vocabulary,
    files: &[String],
) -> BTreeSet<String> {
    let Some(declared) = &adopt.profile else {
        return vocabulary.profile.keys().cloned().collect();
    };
    let mut keys: BTreeSet<String> = declared
        .iter()
        .filter_map(|key| vocabulary.profile_key(key))
        .map(str::to_owned)
        .collect();
    keys.extend(detected(vocabulary, files));
    keys
}

/// Each key whose `detect` globs match one of `files` and that a record
/// with a `profile` does not declare (`profile_undeclared`). The key binds
/// all the same.
#[must_use]
pub fn undeclared(adopt: &Adopt, vocabulary: &Vocabulary, files: &[String]) -> Vec<Problem> {
    let Some(declared) = &adopt.profile else {
        return Vec::new();
    };
    let declared: BTreeSet<&str> = declared
        .iter()
        .filter_map(|key| vocabulary.profile_key(key))
        .collect();
    detected(vocabulary, files)
        .into_iter()
        .filter(|key| !declared.contains(key.as_str()))
        .map(|key| {
            problem(
                "profile_undeclared",
                Severity::Error,
                format!(
                    "canon.toml: the repository matches {key}'s detect globs and [adopt] profile does not declare {key}; it binds all the same"
                ),
            )
        })
        .collect()
}

/// The two lines a format 2 sync writes into `check.sh` for this record:
/// the declared profile (`*` with none) and the declines, each sorted.
#[must_use]
pub fn check_record(adopt: &Adopt) -> [String; 2] {
    let profile = adopt.profile.as_ref().map_or_else(
        || "*".to_owned(),
        |keys| {
            let sorted: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
            sorted.into_iter().collect::<Vec<_>>().join(" ")
        },
    );
    let declined: BTreeSet<String> = adopt
        .declined
        .iter()
        .map(|declined| match &declined.subgroup {
            Some(key) => format!("{}/{key}", declined.standard),
            None => declined.standard.clone(),
        })
        .collect();
    [
        format!("{PROFILE_RECORD} {profile}").trim_end().to_owned(),
        format!(
            "{DECLINED_RECORD} {}",
            declined.into_iter().collect::<Vec<_>>().join(" ")
        )
        .trim_end()
        .to_owned(),
    ]
}

/// `checks_stale` when the vendored `check.sh` was generated for another
/// profile or decline list than the record's, or records neither.
#[must_use]
pub fn checks_stale(adopt: &Adopt, check_script: &str) -> Option<Problem> {
    let expected = check_record(adopt);
    let recorded = |prefix: &str| {
        check_script
            .lines()
            .find(|line| line.starts_with(prefix))
            .map(str::trim_end)
    };
    let same = recorded(PROFILE_RECORD) == Some(expected[0].as_str())
        && recorded(DECLINED_RECORD) == Some(expected[1].as_str());
    (!same).then(|| {
        problem(
            "checks_stale",
            Severity::Error,
            "check.sh was generated for another profile or decline list than canon.toml records; \
                run canon sync"
                .to_owned(),
        )
    })
}

/// The record checked against the canon: a retired standard it lists
/// (`standard_retired`), an active standard that concerns it and is neither
/// adopted nor declined (`unreviewed_standard`), a decline whose standard
/// has changed since in a part that would bind it (`decline_due`), and a
/// deviation whose rule was retired (`deviation_forwarded` when one rule
/// took it over, `deviation_lapsed` otherwise). `profile` is the profile in
/// effect.
#[must_use]
pub fn against_canon(adopt: &Adopt, view: &View, profile: &BTreeSet<String>) -> Vec<Problem> {
    let mut problems = Vec::new();
    for id in &adopt.standards {
        if let Some(gone) = view.retired.get(id) {
            let went: Vec<String> = gone
                .rules
                .iter()
                .map(|(number, targets)| {
                    let to = if targets.is_empty() {
                        "nothing".to_owned()
                    } else {
                        targets.join(", ")
                    };
                    format!("{number} to {to}")
                })
                .collect();
            let went = if went.is_empty() {
                gone.into.as_ref().map_or_else(
                    || "its rules went nowhere".to_owned(),
                    |into| format!("its rules went into {into}"),
                )
            } else {
                went.join("; ")
            };
            problems.push(problem(
                "standard_retired",
                Severity::Error,
                format!(
                    "canon.toml: [adopt] standards lists {id}, which the canon retired: {went}"
                ),
            ));
        }
    }
    let whole: BTreeSet<&str> = adopt
        .declined
        .iter()
        .filter(|declined| declined.subgroup.is_none())
        .map(|declined| declined.standard.as_str())
        .collect();
    for (id, summary) in &view.standards {
        let concerns = summary
            .applies
            .as_ref()
            .is_none_or(|applies| applies.iter().any(|key| profile.contains(key)));
        let reviewed = adopt.standards.contains(id) || whole.contains(id.as_str());
        if summary.status.as_deref() == Some("active") && concerns && !reviewed {
            problems.push(problem(
                "unreviewed_standard",
                Severity::Warning,
                format!(
                    "{id} is active and concerns this repository; adopt it or record a decline"
                ),
            ));
        }
    }
    for declined in &adopt.declined {
        let (Some(summary), Some(version)) =
            (view.standards.get(&declined.standard), declined.version)
        else {
            continue;
        };
        let binds = |key: Option<&str>| match (&declined.subgroup, key) {
            (Some(subgroup), Some(key)) => subgroup == key,
            (Some(_), None) => false,
            (None, None) => true,
            (None, Some(key)) => profile.contains(key),
        };
        let changed = summary
            .parts
            .iter()
            .filter(|part| part.status.as_deref() != Some("draft") && binds(part.key.as_deref()))
            .map(|part| part.latest)
            .max()
            .is_some_and(|latest| latest > version);
        if changed {
            let what = declined.subgroup.as_ref().map_or_else(
                || declined.standard.clone(),
                |key| format!("{}/{key}", declined.standard),
            );
            problems.push(problem(
                "decline_due",
                Severity::Warning,
                format!(
                    "{what} has changed since v{version}, the version it was declined \
                    against; review the decline"
                ),
            ));
        }
    }
    for deviation in &adopt.deviation {
        let Some(citation) = crate::format::adopt::parse_citation(&deviation.rule) else {
            continue;
        };
        let id = format!("{} §R{}", citation.id, citation.rule);
        let Some(ends) = view.forward.get(&id) else {
            continue;
        };
        let rules: Vec<&String> = ends.iter().filter(|end| end.starts_with("STD-")).collect();
        if let [only] = rules.as_slice() {
            problems.push(problem(
                "deviation_forwarded",
                Severity::Note,
                format!(
                    "canon.toml: [[adopt.deviation]] {} names a retired rule; it stands \
                    against {only}",
                    deviation.rule
                ),
            ));
        } else {
            problems.push(problem(
                "deviation_lapsed",
                Severity::Warning,
                format!(
                    "canon.toml: [[adopt.deviation]] {} names a retired rule with no single successor rule; it excuses nothing until it is removed or recorded again",
                    deviation.rule
                ),
            ));
        }
    }
    problems
}

/// The problems of `canon.baseline`'s `text` (docs/format.md §7.1): each
/// malformed line (`baseline_malformed`), each repeated rule and path
/// (`baseline_duplicate`) and each rule that has entries but no
/// `[[adopt.deviation]]` in the record (`baseline_no_deviation`, once per
/// rule, at its first entry).
#[must_use]
pub fn baseline(adopt: &Adopt, text: &str) -> Vec<Problem> {
    let file = baseline::FILE;
    let (entries, faults) = baseline::parse(text);
    let mut problems: Vec<Problem> = faults
        .into_iter()
        .map(|fault| match fault {
            Fault::Malformed { line, why } => problem(
                "baseline_malformed",
                Severity::Error,
                format!("{file}: line {line}: {why}"),
            ),
            Fault::Duplicate {
                line,
                first,
                rule,
                path,
            } => problem(
                "baseline_duplicate",
                Severity::Error,
                format!("{file}: line {line}: {rule} for {path} repeats line {first}"),
            ),
        })
        .collect();
    let deviated: BTreeSet<String> = adopt
        .deviation
        .iter()
        .filter_map(|deviation| crate::format::adopt::parse_citation(&deviation.rule))
        .map(|cited| format!("{} §R{}", cited.id, cited.rule))
        .collect();
    let mut reported = BTreeSet::new();
    for entry in &entries {
        if !deviated.contains(&entry.rule) && reported.insert(entry.rule.clone()) {
            problems.push(problem(
                "baseline_no_deviation",
                Severity::Error,
                format!(
                    "{file}: line {}: {} has an entry for {} and canon.toml has no \
                    [[adopt.deviation]] on that rule",
                    entry.line, entry.rule, entry.path
                ),
            ));
        }
    }
    problems
}

/// The problems of one ledger file's `text` (docs/format.md §7.2), the file
/// `path` for `standard`: a first line that is not the format line for the
/// standard (`ledger_header`), a line that is not six well-formed fields
/// (`ledger_malformed`), a row out of path order (`ledger_unordered`) and a
/// path that appears twice (`ledger_duplicate`).
#[must_use]
pub fn ledger(path: &str, standard: &str, text: &str) -> Vec<Problem> {
    ledger::parse(standard, text)
        .1
        .into_iter()
        .map(|fault| match fault {
            ledger::Fault::Header { why } => problem(
                "ledger_header",
                Severity::Error,
                format!("{path}: line 1: {why}"),
            ),
            ledger::Fault::Malformed { line, why } => problem(
                "ledger_malformed",
                Severity::Error,
                format!("{path}: line {line}: {why}"),
            ),
            ledger::Fault::Unordered {
                line,
                path: row,
                after,
            } => problem(
                "ledger_unordered",
                Severity::Error,
                format!("{path}: line {line}: {row} sorts before {after}, the path above it"),
            ),
            ledger::Fault::Duplicate {
                line,
                first,
                path: row,
            } => problem(
                "ledger_duplicate",
                Severity::Error,
                format!("{path}: line {line}: {row} repeats line {first}"),
            ),
        })
        .collect()
}

/// Each debt whose `until` date is before `today` (`YYYY-MM-DD`) or whose
/// task is in `closed` (`debt_due`).
#[must_use]
pub fn debts(adopt: &Adopt, today: &str, closed: &BTreeSet<String>) -> Vec<Problem> {
    adopt
        .deviation
        .iter()
        .filter(|deviation| deviation.kind.as_deref() == Some("debt"))
        .filter_map(|deviation| {
            let until = deviation.until.as_deref()?;
            let due = if date::is_date(until) {
                until < today
            } else {
                closed.contains(until)
            };
            due.then(|| {
                problem(
                    "debt_due",
                    Severity::Warning,
                    format!(
                        "canon.toml: [[adopt.deviation]] {}: the debt was due by {until}",
                        deviation.rule
                    ),
                )
            })
        })
        .collect()
}

/// Each citation in `text` (the file at `path`) of a retired id, with the
/// live rules or the principle it ends in (`citation_forwarded`).
#[must_use]
pub fn citations(
    path: &str,
    text: &str,
    view: &View,
    principles: Option<&Principles>,
) -> Vec<Problem> {
    let reading = cite::read(text);
    let mut problems = Vec::new();
    for cited in &reading.cited {
        let letter = match cited.kind {
            cite::Kind::Rule => 'R',
            cite::Kind::Principle => 'P',
        };
        let id = format!("{} §{letter}{}", cited.standard, cited.number);
        let Some(ends) = view.forward.get(&id) else {
            continue;
        };
        let into = if ends.is_empty() {
            "nothing took it over".to_owned()
        } else if ends.iter().all(|end| end.starts_with("CP-")) {
            format!("no rule replaces it; it gave way to {}", ends.join(", "))
        } else {
            format!("it ends in {}", ends.join(", "))
        };
        problems.push(problem(
            "citation_forwarded",
            Severity::Note,
            format!("{path}: {id} is retired; {into}"),
        ));
    }
    for cited in &reading.principles {
        let resolved = principles
            .map(|principles| principles.resolve(&cited.number, cited.version.as_deref()));
        if let Some(Resolved::Retired { number, into }) = resolved {
            let into: Vec<String> = into.iter().map(|live| format!("CP-{live}")).collect();
            let into = if into.is_empty() {
                "nothing took it over".to_owned()
            } else {
                format!("it ends in {}", into.join(", "))
            };
            problems.push(problem(
                "citation_forwarded",
                Severity::Note,
                format!("{path}: CP-{number} is retired; {into}"),
            ));
        }
    }
    problems
}

/// Each profile key whose `detect` globs match one of `files`.
fn detected(vocabulary: &Vocabulary, files: &[String]) -> BTreeSet<String> {
    vocabulary
        .profile
        .iter()
        .filter(|(_, profile)| {
            profile
                .detect
                .iter()
                .any(|pattern| files.iter().any(|file| glob::matches(pattern, file)))
        })
        .map(|(key, _)| key.clone())
        .collect()
}
