//! `foresight.toml` (docs/format.md §6.1): the owner's answer to each shipped
//! foresight question, parsed, and the lint of those answers against the
//! canon.

pub mod question;

use std::collections::{BTreeMap, BTreeSet};

use self::question as foresight;
use super::adopt::{self, Citation};
use super::config::{self, Canon};
use super::lint::{Problem, Severity};
use super::{Tree, index, part, rule, standard_id};

/// The file's name in the canon's root (the directory `[canon] path`
/// names), and the `standard` its problems are
/// reported under.
pub const FILE: &str = "foresight.toml";

/// The keys an answer table may hold, one of them.
const KINDS: [&str; 3] = ["rule", "not_applicable", "accepted"];

/// The owner's answer to one question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The rules that hold the decision, each `STD-nn §Rn`, in file order.
    Rule(Vec<Citation>),
    /// Why the question does not apply.
    NotApplicable(String),
    /// The risk the owner takes, and why.
    Accepted(String),
}

/// Every answer in the file, by question id.
pub type Answers = BTreeMap<String, Answer>;

/// One table's question id and the answer it holds, or why it is malformed.
type Read = (String, Result<Answer, String>);

/// A citation error retains its identity independently of its rendered hint.
pub(crate) struct CitationProblem {
    pub(crate) question: String,
    pub(crate) citation: Citation,
    pub(crate) problem: Problem,
}

/// Parse `foresight.toml`.
///
/// # Errors
///
/// One line saying what is malformed: not TOML, a value outside a table, a
/// table with no answer or two, an unknown key, a reason that is not one
/// non-empty line, or a rule that is not `STD-nn §Rn`.
pub fn parse(text: &str) -> Result<Answers, String> {
    let mut answers = Answers::new();
    for (id, read) in read(text)? {
        answers.insert(id, read?);
    }
    Ok(answers)
}

/// Each table of `text` by question id, in id order, as the answer it holds
/// or the one line saying why it is malformed. Only a file that is not TOML
/// fails as a whole.
fn read(text: &str) -> Result<Vec<Read>, String> {
    let table: toml::Table = toml::from_str(text).map_err(|err| {
        let message = err.message().split_whitespace().collect::<Vec<_>>();
        format!("{FILE}: is not TOML: {}", message.join(" "))
    })?;
    let mut reads = Vec::new();
    for (id, value) in table {
        let diagnostic_id = diagnostic_id(&id);
        let read = match value {
            toml::Value::Table(fields) => {
                answer(&fields).map_err(|reason| format!("{FILE}: [{diagnostic_id}] {reason}"))
            }
            toml::Value::Array(items)
                if !items.is_empty() && items.iter().all(toml::Value::is_table) =>
            {
                Err(format!(
                    "{FILE}: [[{diagnostic_id}]] is an array of tables; an answer is one [{diagnostic_id}] table"
                ))
            }
            toml::Value::String(_)
            | toml::Value::Integer(_)
            | toml::Value::Float(_)
            | toml::Value::Boolean(_)
            | toml::Value::Datetime(_)
            | toml::Value::Array(_) => Err(format!(
                "{FILE}: {diagnostic_id} is a value outside a table"
            )),
        };
        reads.push((id, read));
    }
    Ok(reads)
}

/// The problems of `text`, the canon's `foresight.toml`, against the canon
/// `[canon]` declares and the standards in `tree`: a malformed file, a rule
/// answer naming a rule the canon lacks or has retired, and a table for a
/// question this release does not ship.
#[must_use]
pub fn lint(text: &str, canon: &Canon, tree: &Tree) -> Vec<Problem> {
    check(text, canon, tree, None)
        .into_iter()
        .map(|(_, problem)| problem)
        .collect()
}

/// The citation errors for a `rule` answer that cites a rule of `standard`:
/// the rule is gone, unknown or retired.
///
/// This is a citation-only scan over the well-formed answers, not the subset
/// of `lint`'s problems for that standard: it can still report a citation
/// error from a well-formed answer beside a malformed answer table, where
/// `lint` reports only the malformed table as `foresight_invalid`. A file
/// that is not TOML, a question this release does not ship and every other
/// standard's citations are not looked at, so an amend of `standard` answers
/// for its own rules alone.
#[must_use]
pub fn citing(text: &str, canon: &Canon, tree: &Tree, standard: &str) -> Vec<Problem> {
    citation_problems(text, canon, tree, standard)
        .into_iter()
        .map(|item| item.problem)
        .collect()
}

/// Citation errors with stable identities for comparing two canon states.
pub(crate) fn citation_problems(
    text: &str,
    canon: &Canon,
    tree: &Tree,
    standard: &str,
) -> Vec<CitationProblem> {
    check(text, canon, tree, Some(standard))
        .into_iter()
        .filter_map(|(identity, problem)| {
            identity.map(|(question, citation)| CitationProblem {
                question,
                citation,
                problem,
            })
        })
        .collect()
}

/// `lint`, or with `only` the citation errors for that standard's rules.
fn check(
    text: &str,
    canon: &Canon,
    tree: &Tree,
    only: Option<&str>,
) -> Vec<(Option<(String, Citation)>, Problem)> {
    let mut problems = Vec::new();
    let reads = match read(text) {
        Ok(reads) => reads,
        Err(message) => {
            if only.is_none() {
                problems.push((None, problem("foresight_invalid", Severity::Error, message)));
            }
            return problems;
        }
    };
    let mut answers = Vec::new();
    for (id, read) in reads {
        match read {
            Ok(answer) => answers.push((id, answer)),
            // The full lint reports the first malformed table alone; an
            // amend looks at the answers that are well formed.
            Err(message) if only.is_none() => {
                problems.push((None, problem("foresight_invalid", Severity::Error, message)));
                return problems;
            }
            Err(_) => {}
        }
    }
    let shipped: BTreeMap<String, Option<String>> = foresight::every()
        .into_iter()
        .map(|question| (question.id, question.merged_into))
        .collect();
    for (id, answer) in &answers {
        let diagnostic_id = diagnostic_id(id);
        let unasked = match shipped.get(id) {
            None => Some("answers no question this release ships".to_owned()),
            Some(Some(target)) => Some(format!(
                "answers a question merged into {target}; answer {target} instead"
            )),
            Some(None) => None,
        };
        if let Some(why) = unasked {
            if only.is_none() {
                problems.push((
                    None,
                    problem(
                        "foresight_question_unknown",
                        Severity::Warning,
                        format!("{FILE}: [{diagnostic_id}] {why}"),
                    ),
                ));
            }
            continue;
        }
        let Answer::Rule(citations) = answer else {
            continue;
        };
        for citation in citations {
            if only.is_some_and(|standard| citation.id != standard) {
                continue;
            }
            let cited = format!("{} §R{}", citation.id, citation.rule);
            if let Some((code, why)) = resolve(canon, tree, citation) {
                problems.push((
                    Some((id.clone(), citation.clone())),
                    problem(
                        code,
                        Severity::Error,
                        format!("{FILE}: [{diagnostic_id}] {cited} {why}"),
                    ),
                ));
            }
        }
    }
    problems
}

/// Escape an answer id before putting it in a diagnostic. `escape_debug`
/// turns a line break and other unprintable characters into escapes, and
/// quotes and backslashes too, so the message stays one line and an escape
/// reads back unambiguously.
fn diagnostic_id(id: &str) -> String {
    id.escape_debug().to_string()
}

/// The answer one table holds.
fn answer(fields: &toml::Table) -> Result<Answer, String> {
    if let Some(key) = fields.keys().find(|key| !KINDS.contains(&key.as_str())) {
        return Err(format!(
            "has {key:?}; an answer is one of rule, not_applicable, accepted"
        ));
    }
    let mut given = fields.iter();
    let (Some((kind, value)), None) = (given.next(), given.next()) else {
        return Err("needs exactly one of rule, not_applicable, accepted".to_owned());
    };
    match kind.as_str() {
        "rule" => citations(value).map(Answer::Rule),
        "not_applicable" => reason(value).map(Answer::NotApplicable),
        _ => reason(value).map(Answer::Accepted),
    }
}

/// The rules a `rule` value names: one string or a non-empty list of them.
fn citations(value: &toml::Value) -> Result<Vec<Citation>, String> {
    let malformed = || "rule is not a rule such as \"STD-05 §R3\" or a list of them".to_owned();
    let texts: Vec<&toml::Value> = match value.as_array() {
        Some(items) if !items.is_empty() => items.iter().collect(),
        Some(_) => return Err(malformed()),
        None if value.is_str() => vec![value],
        None => return Err(malformed()),
    };
    let mut citations: Vec<Citation> = Vec::new();
    for value in texts {
        let text = value.as_str().map_or_else(
            || "that is not a string".to_owned(),
            |text| format!("{text:?}"),
        );
        let citation = value
            .as_str()
            .and_then(adopt::parse_citation)
            .filter(|citation| citation.version.is_none())
            .ok_or_else(|| format!("rule {text} is not a rule such as \"STD-05 §R3\""))?;
        if citations.contains(&citation) {
            return Err(format!("rule {text} is named twice"));
        }
        citations.push(citation);
    }
    Ok(citations)
}

/// The reason a `not_applicable` or `accepted` value gives: one non-empty
/// line.
fn reason(value: &toml::Value) -> Result<String, String> {
    match value.as_str().map(str::trim) {
        Some(text) if !text.is_empty() && !text.contains('\n') && !text.contains('\r') => {
            Ok(text.to_owned())
        }
        Some(_) | None => Err("the reason is not one non-empty line of text".to_owned()),
    }
}

/// Why the canon cannot hold `citation`, as its code and the rest of the
/// message, or `None` when it names a live rule.
fn resolve(canon: &Canon, tree: &Tree, citation: &Citation) -> Option<(&'static str, String)> {
    let id = &citation.id;
    if let Some(retired) = canon
        .retired
        .iter()
        .find(|retired| retired.id == *id && retired.until.is_none())
    {
        let into = retired
            .into
            .as_ref()
            .map_or_else(String::new, |into| format!("; its rules went to {into}"));
        return Some((
            "foresight_rule_retired",
            format!("names a rule of {id}, which is retired{into}"),
        ));
    }
    let Some(directory) = tree.files.keys().find_map(|path| {
        let (directory, _) = path.split_once('/')?;
        (standard_id(directory).as_ref() == Some(id)).then_some(directory)
    }) else {
        return Some((
            "foresight_rule_unknown",
            "names a standard the canon lacks".to_owned(),
        ));
    };
    let number = citation.rule;
    // Format 2 shares one rule sequence between the common part and every
    // subgroup, so a rule that changes part keeps its citation.
    let format_one = canon.format == config::FORMAT;
    let bullet = part::parts(tree, directory, &format!("STD-{}.md", &id[4..]))
        .into_iter()
        .filter(|part| part.key.is_none() || !format_one)
        .flat_map(|part| part.rules)
        .find(|bullet| bullet.number == number);
    match bullet {
        None => Some(("foresight_rule_unknown", format!("names a rule {id} lacks"))),
        Some(bullet) if bullet.retired => {
            let index = tree
                .text(&format!("{directory}/rules.toml"))
                .and_then(|text| index::parse(&text).ok())
                .unwrap_or_default();
            let merged = merged_into(&index, number).map_or_else(String::new, |live| {
                format!("; it was merged into {id} §R{live}")
            });
            Some(("foresight_rule_retired", format!("is retired{merged}")))
        }
        Some(_) => None,
    }
}

/// The live rule `number`'s `merged_into` chain ends at, when it ends at
/// one.
fn merged_into(index: &index::Index, number: u32) -> Option<u32> {
    let mut visited = BTreeSet::from([number]);
    let mut current = number;
    loop {
        let entry = index.get(&current)?;
        if entry.state == index::State::Live {
            return (current != number).then_some(current);
        }
        let next = rule::parse_rule_number(entry.merged_into.as_ref()?)?;
        if !visited.insert(next) {
            return None;
        }
        current = next;
    }
}

/// A problem in `foresight.toml`.
fn problem(code: &'static str, severity: Severity, message: String) -> Problem {
    Problem {
        standard: FILE.to_owned(),
        code,
        severity,
        message,
    }
}

#[cfg(test)]
mod tests;
