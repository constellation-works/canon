//! An adopter's `[adopt]` declaration (docs/format.md §2.2): the problems
//! the lint reports in it, and the edit `canon adopt` makes to its
//! `standards` list, spliced into the text so every other byte is kept.

/// The stable codes of the `[adopt]` declaration's lint findings and of
/// `canon adopt`'s refusals, in one place (docs/format.md §8, docs/usage.md).
pub mod code {
    /// A key or value the format does not accept.
    pub const CONFIG_INVALID: &str = "config_invalid";
    /// An id that is not `STD-nn`.
    pub const STANDARD_INVALID: &str = "standard_invalid";
    /// An id listed or named twice.
    pub const STANDARD_DUPLICATE: &str = "standard_duplicate";
    /// A gate key that is not `STD-nn §Rn`, or a gate with no command.
    pub const GATE_INVALID: &str = "gate_invalid";
    /// A deviation that is not `STD-nn@<version> §Rn`, or a bad decision path.
    pub const DEVIATION_INVALID: &str = "deviation_invalid";
    /// A warning: a bind, gate or deviation names a standard not declared.
    pub const NOT_ADOPTED: &str = "not_adopted";
    /// `canon adopt` found no `[adopt]` table and no canon URL.
    pub const ADOPT_NOT_DECLARED: &str = "adopt_not_declared";
    /// `canon adopt --remove` named an id not declared.
    pub const STANDARD_NOT_ADOPTED: &str = "standard_not_adopted";
    /// `canon adopt` needs at least one id to change.
    pub const ADOPT_IDS_EMPTY: &str = "adopt_ids_empty";
    /// `--canon-url` cannot be combined with `--remove`.
    pub const ADOPT_REMOVE_CANON_URL_CONFLICT: &str = "adopt_remove_canon_url_conflict";
}

use super::config::{self, Adopt};
use super::frontmatter;
use std::collections::BTreeSet;
use std::ops::Range;

/// One problem in the declaration: a stable code, whether it fails the
/// lint, and one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The stable code (docs/format.md §8).
    pub code: &'static str,
    /// Whether it is only a warning.
    pub warning: bool,
    /// One line saying what is wrong.
    pub message: String,
}

impl Finding {
    /// An error.
    fn error(code: &'static str, message: String) -> Self {
        Self {
            code,
            warning: false,
            message,
        }
    }

    /// A warning.
    fn warning(code: &'static str, message: String) -> Self {
        Self {
            code,
            warning: true,
            message,
        }
    }
}

/// A rule citation, `STD-nn §Rn` or `STD-nn@<version> §Rn`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    /// The standard id.
    pub id: String,
    /// The version, when the citation pins one.
    pub version: Option<u32>,
    /// The rule number.
    pub rule: u32,
}

/// How `canon adopt` changes the declared list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Append the ids.
    Add,
    /// Drop the ids.
    Remove,
}

/// Why the list could not be changed; the text is unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file breaks the format, so it is not edited.
    Config(config::Refusal),
    /// There is no `[adopt]` table and no canon URL to start one with.
    NotDeclared,
    /// There are no standard ids to add or remove.
    NoIds,
    /// A canon URL was supplied with a remove request.
    CanonUrlWithRemove,
    /// An id is not `STD-nn`.
    Invalid(String),
    /// An id to add is already declared, or named twice.
    Duplicate(String),
    /// An id to remove is not declared.
    NotAdopted(String),
    /// The `standards` value is not an inline array this edit can splice.
    Unsupported(String),
}

impl Refusal {
    /// The stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(refusal) => refusal.code(),
            Self::NotDeclared => code::ADOPT_NOT_DECLARED,
            Self::NoIds => code::ADOPT_IDS_EMPTY,
            Self::CanonUrlWithRemove => code::ADOPT_REMOVE_CANON_URL_CONFLICT,
            Self::Invalid(_) => code::STANDARD_INVALID,
            Self::Duplicate(_) => code::STANDARD_DUPLICATE,
            Self::NotAdopted(_) => code::STANDARD_NOT_ADOPTED,
            Self::Unsupported(_) => code::CONFIG_INVALID,
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Config(refusal) => refusal.message(),
            Self::NotDeclared => {
                "canon.toml has no [adopt] table; pass --canon-url <url> to start one".to_owned()
            }
            Self::NoIds => "at least one standard id is required".to_owned(),
            Self::CanonUrlWithRemove => "--canon-url cannot be used with --remove".to_owned(),
            Self::Invalid(id) => format!("{id:?} is not a standard id STD-nn"),
            Self::Duplicate(id) => format!("{id} is already in [adopt] standards"),
            Self::NotAdopted(id) => format!("{id} is not in [adopt] standards"),
            Self::Unsupported(reason) => format!("canon.toml: {reason}"),
        }
    }
}

/// Where `[adopt] standards` and each of its elements sit in the text.
struct Spans {
    /// The array, `[` to `]`.
    array: Range<usize>,
    /// Each element, its quotes included.
    elements: Vec<Range<usize>>,
}

/// The shape `toml` reports spans for.
#[derive(serde::Deserialize)]
struct Spanned {
    /// `[adopt]`.
    adopt: AdoptSpans,
}

/// The one key of `[adopt]` this edit needs, with its spans.
#[derive(serde::Deserialize)]
struct AdoptSpans {
    /// `standards`.
    standards: toml::Spanned<Vec<toml::Spanned<String>>>,
}

/// Every problem in `adopt`, in the order of its keys.
#[must_use]
pub fn lint(adopt: &Adopt) -> Vec<Finding> {
    let mut findings = Vec::new();
    if adopt.canon.trim().is_empty() {
        findings.push(Finding::error(
            code::CONFIG_INVALID,
            "canon.toml: [adopt] canon is empty; it names the canon's repository URL".to_owned(),
        ));
    }
    let mut declared = BTreeSet::new();
    for id in &adopt.standards {
        if !is_standard_id(id) {
            findings.push(Finding::error(
                code::STANDARD_INVALID,
                format!("canon.toml: [adopt] standards: {id:?} is not a standard id STD-nn"),
            ));
        } else if !declared.insert(id.as_str()) {
            findings.push(Finding::error(
                code::STANDARD_DUPLICATE,
                format!("canon.toml: [adopt] standards: {id} is listed more than once"),
            ));
        }
    }
    for (key, value) in [
        ("path", &adopt.path),
        ("instruction_file", &adopt.instruction_file),
    ] {
        if !config::beneath(value) {
            findings.push(Finding::error(
                code::CONFIG_INVALID,
                format!(
                    "canon.toml: [adopt] {key} {value:?} must name a path beneath the repository root"
                ),
            ));
        }
    }
    let mut named = Vec::new();
    for (id, globs) in &adopt.binds {
        if !is_standard_id(id) {
            findings.push(Finding::error(
                code::STANDARD_INVALID,
                format!("canon.toml: [adopt.binds] key {id:?} is not a standard id STD-nn"),
            ));
            continue;
        }
        if globs.iter().any(|glob| glob.trim().is_empty()) {
            findings.push(Finding::error(
                code::CONFIG_INVALID,
                format!("canon.toml: [adopt.binds] {id} holds an empty glob"),
            ));
        }
        named.push(("[adopt.binds]", id.clone()));
    }
    for (citation, gate) in &adopt.gates {
        match parse_citation(citation) {
            Some(Citation {
                id, version: None, ..
            }) => {
                if gate.trim().is_empty() {
                    findings.push(Finding::error(
                        code::GATE_INVALID,
                        format!("canon.toml: [adopt.gates] {citation:?} names no command"),
                    ));
                }
                named.push(("[adopt.gates]", id));
            }
            Some(Citation {
                version: Some(_), ..
            })
            | None => findings.push(Finding::error(
                code::GATE_INVALID,
                format!("canon.toml: [adopt.gates] key {citation:?} is not a citation STD-nn §Rn"),
            )),
        }
    }
    for deviation in &adopt.deviation {
        match parse_citation(&deviation.rule) {
            Some(Citation {
                id,
                version: Some(_),
                ..
            }) => {
                if !decision_path(&deviation.decision) {
                    findings.push(Finding::error(
                        code::DEVIATION_INVALID,
                        format!(
                            "canon.toml: [[adopt.deviation]] {}: decision {:?} must be a path beneath the repository root, with an optional #anchor",
                            deviation.rule, deviation.decision
                        ),
                    ));
                }
                named.push(("[[adopt.deviation]]", id));
            }
            Some(Citation { version: None, .. }) | None => findings.push(Finding::error(
                code::DEVIATION_INVALID,
                format!(
                    "canon.toml: [[adopt.deviation]] rule {:?} is not a citation STD-nn@<version> §Rn",
                    deviation.rule
                ),
            )),
        }
    }
    for (table, id) in named {
        if is_standard_id(&id) && !declared.contains(id.as_str()) {
            findings.push(Finding::warning(
                code::NOT_ADOPTED,
                format!("canon.toml: {table} names {id}, which [adopt] standards does not list"),
            ));
        }
    }
    findings
}

/// Whether `id` is a standard id: `STD-` and two or more digits.
#[must_use]
pub fn is_standard_id(id: &str) -> bool {
    id.strip_prefix("STD-")
        .is_some_and(|digits| digits.len() >= 2 && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The citation `text` writes, when it is one: a standard id, an optional
/// `@<version>` (a positive integer), one space, `§R` and a positive rule
/// number, neither number with a leading zero.
#[must_use]
pub fn parse_citation(text: &str) -> Option<Citation> {
    let (standard, rule) = text.split_once(" §R")?;
    let rule = frontmatter::positive(rule)?;
    let (id, version) = match standard.split_once('@') {
        Some((id, version)) => (id, Some(frontmatter::positive(version)?)),
        None => (standard, None),
    };
    is_standard_id(id).then(|| Citation {
        id: id.to_owned(),
        version,
        rule,
    })
}

/// Whether `decision` is a path beneath the repository root, optionally
/// followed by `#anchor`.
fn decision_path(decision: &str) -> bool {
    let path = decision.split_once('#').map_or(decision, |(path, _)| path);
    config::beneath(path)
}

/// `text` (the whole of `canon.toml`, or `None` when there is none) with
/// `ids` added to or removed from `[adopt] standards`. Only the list's
/// bytes change: an id is appended after the last element, or removed with
/// its separating comma, so comments, order and layout elsewhere are kept.
/// With no `[adopt]` table, `canon` starts one at the end of the file.
///
/// # Errors
///
/// A [`Refusal`]; the caller writes nothing.
pub fn change(
    text: Option<&str>,
    change: Change,
    ids: &[String],
    canon: Option<&str>,
) -> Result<String, Refusal> {
    if ids.is_empty() {
        return Err(Refusal::NoIds);
    }
    if change == Change::Remove && canon.is_some() {
        return Err(Refusal::CanonUrlWithRemove);
    }

    let mut seen = BTreeSet::new();
    for id in ids {
        if !is_standard_id(id) {
            return Err(Refusal::Invalid(id.clone()));
        }
        if !seen.insert(id.as_str()) {
            return Err(Refusal::Duplicate(id.clone()));
        }
    }
    let source = text.unwrap_or("");
    let parsed = config::parse(source).map_err(Refusal::Config)?;
    let (text, expected) = match parsed.adopt {
        None => match (change, canon) {
            (Change::Add, Some(url)) => {
                if url.trim().is_empty() || url.chars().any(char::is_control) {
                    return Err(Refusal::Unsupported(format!(
                        "--canon-url {url:?} must be a URL without control characters"
                    )));
                }
                (start(source, url, ids), ids.to_vec())
            }
            (Change::Add, None) => return Err(Refusal::NotDeclared),
            (Change::Remove, _) => {
                return Err(Refusal::NotAdopted(
                    ids.first().cloned().unwrap_or_default(),
                ));
            }
        },
        Some(adopt) => {
            let spans = spans(source)?;
            match change {
                Change::Add => {
                    if let Some(id) = ids.iter().find(|id| adopt.standards.contains(id)) {
                        return Err(Refusal::Duplicate(id.clone()));
                    }
                    let mut expected = adopt.standards.clone();
                    expected.extend(ids.iter().cloned());
                    (add(source, &spans, ids), expected)
                }
                Change::Remove => {
                    if let Some(id) = ids.iter().find(|id| !adopt.standards.contains(id)) {
                        return Err(Refusal::NotAdopted(id.clone()));
                    }
                    let mut expected = adopt.standards.clone();
                    expected.retain(|id| !ids.contains(id));
                    (remove(source, &spans, &adopt.standards, ids), expected)
                }
            }
        }
    };
    // The edit must read back as the list intended, or nothing is written.
    let reread = config::parse(&text).ok().and_then(|config| config.adopt);
    if reread.is_none_or(|adopt| adopt.standards != expected) {
        return Err(Refusal::Unsupported(
            "[adopt] standards could not be changed in place".to_owned(),
        ));
    }
    Ok(text)
}

/// The spans of `standards`, when its value is an inline array of strings.
fn spans(source: &str) -> Result<Spans, Refusal> {
    let unsupported = || {
        Refusal::Unsupported(
            "[adopt] standards is not an inline array of strings this edit can change".to_owned(),
        )
    };
    // Every other key is ignored: only these spans are wanted.
    let parsed: Spanned = toml::from_str(source).map_err(|_| unsupported())?;
    let array = parsed.adopt.standards.span();
    if source.as_bytes().get(array.start) != Some(&b'[') {
        return Err(unsupported());
    }
    let elements = parsed
        .adopt
        .standards
        .get_ref()
        .iter()
        .map(toml::Spanned::span)
        .collect();
    Ok(Spans { array, elements })
}

/// The text with `ids` appended to the array.
fn add(source: &str, spans: &Spans, ids: &[String]) -> String {
    let quoted: Vec<String> = ids.iter().map(|id| format!("\"{id}\"")).collect();
    let (at, insert) = match spans.elements.last() {
        Some(last) => (last.end, format!(", {}", quoted.join(", "))),
        None => (spans.array.start + 1, quoted.join(", ")),
    };
    splice(source, &(at..at), &insert)
}

/// The text with the elements naming `ids` removed. An element before
/// the last survivor goes with the comma and space up to the next element;
/// one after it goes with the comma that follows the last survivor. When
/// a cut contains a comment, remove only elements and unneeded commas.
fn remove(source: &str, spans: &Spans, standards: &[String], ids: &[String]) -> String {
    let doomed = |index: usize| ids.contains(&standards[index]);
    let Some(last) = (0..standards.len()).rev().find(|&index| !doomed(index)) else {
        return if source[spans.array.clone()].contains('#') {
            remove_preserving_comments(source, spans, standards, ids)
        } else {
            splice(source, &spans.array, "[]")
        };
    };
    let mut cuts: Vec<Range<usize>> = Vec::new();
    for index in (0..standards.len()).filter(|&index| doomed(index)) {
        let cut = if index < last {
            spans.elements[index].start..spans.elements[index + 1].start
        } else {
            spans.elements[last].end..spans.elements[index].end
        };
        match cuts.last_mut() {
            Some(previous) if previous.end >= cut.start => previous.end = previous.end.max(cut.end),
            Some(_) | None => cuts.push(cut),
        }
    }
    if cuts.iter().any(|cut| source[cut.clone()].contains('#')) {
        return remove_preserving_comments(source, spans, standards, ids);
    }
    let mut text = String::with_capacity(source.len());
    let mut at = 0;
    for cut in cuts {
        text.push_str(&source[at..cut.start]);
        at = cut.end;
    }
    text.push_str(&source[at..]);
    text
}

/// Remove only element tokens and separators, leaving comment text intact.
fn remove_preserving_comments(
    source: &str,
    spans: &Spans,
    standards: &[String],
    ids: &[String],
) -> String {
    let mut cuts = Vec::new();
    for (index, element) in spans.elements.iter().enumerate() {
        let doomed = ids.contains(&standards[index]);
        if doomed {
            cuts.push(element.clone());
        }
        let end = spans
            .elements
            .get(index + 1)
            .map_or(spans.array.end - 1, |next| next.start);
        let gap = &source[element.end..end];
        let mut offset = element.end;
        for line in gap.split_inclusive('\n') {
            let before_comment = line.split('#').next().unwrap_or("");
            if let Some(comma) = before_comment.find(',') {
                let later_survivor = standards[index + 1..].iter().any(|id| !ids.contains(id));
                let trailing = index + 1 == standards.len();
                if doomed || (!later_survivor && !trailing) {
                    cuts.push(offset + comma..offset + comma + 1);
                }
            }
            offset += line.len();
        }
    }
    let mut text = String::with_capacity(source.len());
    let mut at = 0;
    for cut in cuts {
        text.push_str(&source[at..cut.start]);
        at = cut.end;
    }
    text.push_str(&source[at..]);
    text
}

/// `source` with `range` replaced by `with`.
fn splice(source: &str, range: &Range<usize>, with: &str) -> String {
    let mut text = String::with_capacity(source.len() + with.len());
    text.push_str(&source[..range.start]);
    text.push_str(with);
    text.push_str(&source[range.end..]);
    text
}

/// The text with a new `[adopt]` table for `url` and `ids` at its end.
fn start(source: &str, url: &str, ids: &[String]) -> String {
    let quoted: Vec<String> = ids.iter().map(|id| format!("\"{id}\"")).collect();
    let mut text = source.to_owned();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if !text.is_empty() {
        text.push('\n');
    }
    let url = url.replace('\\', "\\\\").replace('"', "\\\"");
    text.push_str(&format!(
        "[adopt]\ncanon = \"{url}\"\nstandards = [{}]\n",
        quoted.join(", ")
    ));
    text
}
