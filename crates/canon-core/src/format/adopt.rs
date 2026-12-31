//! An adopter's `[adopt]` declaration (docs/format.md §2.2): the problems
//! the lint reports in it, and the edit `canon adopt` makes to its
//! `standards` list, spliced into the text so every other byte is kept, and
//! refused when it would give the table a lint error it did not have.

/// The stable codes of the `[adopt]` declaration's lint findings and of
/// `canon adopt`'s refusals, in one place (docs/format.md §8, docs/reference.md).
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
    /// Format 2: a decline lacks a required field or holds a bad one.
    pub const DECLINED_INVALID: &str = "declined_invalid";
    /// Format 2: a profile key that is not a key.
    pub const PROFILE_UNKNOWN: &str = "profile_unknown";
    /// `canon adopt` found no `[adopt]` table and no canon URL.
    pub const ADOPT_NOT_DECLARED: &str = "adopt_not_declared";
    /// `canon adopt --remove` named an id not declared.
    pub const STANDARD_NOT_ADOPTED: &str = "standard_not_adopted";
    /// `canon adopt` needs at least one id to change.
    pub const ADOPT_IDS_EMPTY: &str = "adopt_ids_empty";
    /// `--canon-url` cannot be combined with `--remove`.
    pub const ADOPT_REMOVE_CANON_URL_CONFLICT: &str = "adopt_remove_canon_url_conflict";
}

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::config::{self, Adopt, Declined, Deviation};
use super::{date, frontmatter, vocabulary};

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

/// A changed `canon.toml`, not yet written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    /// The whole new text.
    pub text: String,
    /// The `[adopt]` table the new text reads back as.
    pub adopt: Adopt,
    /// Whether the change started the table.
    pub started: bool,
    /// The lint warnings the table did not have before the change.
    pub warnings: Vec<Finding>,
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
    /// The change would give the table this lint error.
    Lint(Finding),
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
            Self::Lint(finding) => finding.code,
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Config(refusal) => refusal.message_for(config::LATEST),
            Self::NotDeclared => {
                "canon.toml has no [adopt] table; pass --canon-url <url> to start one".to_owned()
            }
            Self::NoIds => "at least one standard id is required".to_owned(),
            Self::CanonUrlWithRemove => "--canon-url cannot be used with --remove".to_owned(),
            Self::Invalid(id) => format!("{id:?} is not a standard id STD-nn"),
            Self::Duplicate(id) => format!("{id} is already in [adopt] standards"),
            Self::NotAdopted(id) => format!("{id} is not in [adopt] standards"),
            Self::Unsupported(reason) => format!("canon.toml: {reason}"),
            Self::Lint(finding) => format!(
                "the change would give canon.toml a lint error: {}",
                finding.message
            ),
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
    let second = adopt.format() >= 2;
    for (key, globs) in &adopt.binds {
        let id = match key.split_once('/') {
            Some((id, subgroup)) if second && vocabulary::is_key(subgroup) => id,
            _ => key.as_str(),
        };
        if !is_standard_id(id) {
            let shape = if second {
                "STD-nn or STD-nn/<key>"
            } else {
                "STD-nn"
            };
            findings.push(Finding::error(
                code::STANDARD_INVALID,
                format!("canon.toml: [adopt.binds] key {key:?} is not a standard id {shape}"),
            ));
            continue;
        }
        if globs.iter().any(|glob| glob.trim().is_empty()) {
            findings.push(Finding::error(
                code::CONFIG_INVALID,
                format!("canon.toml: [adopt.binds] {id} holds an empty glob"),
            ));
        }
        named.push(("[adopt.binds]", id.to_owned()));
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
                if second && deviation.decision.is_empty() {
                    findings.push(Finding::error(
                        code::DEVIATION_INVALID,
                        format!(
                            "canon.toml: [[adopt.deviation]] {}: has no decision; a deviation names the decision that allows it",
                            deviation.rule
                        ),
                    ));
                } else if !decision_path(&deviation.decision) {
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
    if second {
        findings.extend(adopt.deviation.iter().flat_map(deviation_keys));
        findings.extend(profile(adopt));
        findings.extend(declines(adopt, &declared));
        named.extend(
            adopt
                .declined
                .iter()
                .filter(|declined| declined.subgroup.is_some())
                .map(|declined| ("[[adopt.declined]]", declined.standard.clone())),
        );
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

/// The format 2 keys of one deviation: `kind`, `scope`, `until` and `from`.
fn deviation_keys(deviation: &Deviation) -> Vec<Finding> {
    let mut reasons = Vec::new();
    let kind = deviation.kind.as_deref().unwrap_or("waiver");
    if !matches!(kind, "waiver" | "debt") {
        reasons.push(format!("kind {kind:?} is not waiver or debt"));
    }
    match deviation.until.as_deref() {
        None if kind == "debt" => reasons.push("a debt needs until, a task or a date".to_owned()),
        Some(until) if !date::is_date(until) && !is_task(until) => {
            reasons.push(format!(
                "until {until:?} is not a task id or a YYYY-MM-DD date"
            ));
        }
        None | Some(_) => {}
    }
    if let Some(scope) = deviation.scope.as_deref().filter(|scope| !one_line(scope)) {
        reasons.push(format!("scope {scope:?} is not one non-empty line"));
    }
    if deviation
        .from
        .as_deref()
        .is_some_and(|from| from.trim().is_empty())
    {
        reasons.push("from is empty".to_owned());
    }
    reasons
        .into_iter()
        .map(|reason| {
            Finding::error(
                code::DEVIATION_INVALID,
                format!(
                    "canon.toml: [[adopt.deviation]] {}: {reason}",
                    deviation.rule
                ),
            )
        })
        .collect()
}

/// The problems of `[adopt] profile` that need no vocabulary: a key that is
/// not a key, or one listed twice.
fn profile(adopt: &Adopt) -> Vec<Finding> {
    let mut seen = BTreeSet::new();
    let mut findings = Vec::new();
    for key in adopt.profile.iter().flatten() {
        if !vocabulary::is_key(key) {
            findings.push(Finding::error(
                code::PROFILE_UNKNOWN,
                format!(
                    "canon.toml: [adopt] profile: {key:?} is not a key of lowercase letters, \
                    digits and hyphens"
                ),
            ));
        } else if !seen.insert(key.as_str()) {
            findings.push(Finding::error(
                code::PROFILE_UNKNOWN,
                format!("canon.toml: [adopt] profile lists {key} more than once"),
            ));
        }
    }
    findings
}

/// The problems of each `[[adopt.declined]]`: a missing or malformed field,
/// a whole standard both adopted and declined, or one decline twice.
fn declines(adopt: &Adopt, declared: &BTreeSet<&str>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut seen = BTreeSet::new();
    for declined in &adopt.declined {
        let Declined {
            standard,
            subgroup,
            version,
            reason,
            decision,
        } = declined;
        let mut reasons = Vec::new();
        if !is_standard_id(standard) {
            reasons.push(format!("standard {standard:?} is not a standard id STD-nn"));
        }
        if let Some(key) = subgroup.as_ref().filter(|key| !vocabulary::is_key(key)) {
            reasons.push(format!("subgroup {key:?} is not a key"));
        }
        if version.is_none_or(|version| version == 0) {
            reasons.push("has no version, the positive version it was decided against".to_owned());
        }
        if !one_line(reason) {
            reasons.push("has no reason of one line".to_owned());
        }
        if decision.is_empty() {
            reasons.push("has no decision".to_owned());
        } else if !decision_path(decision) {
            reasons.push(format!(
                "decision {decision:?} must be a path beneath the repository root, with an optional #anchor"
            ));
        }
        if subgroup.is_none() && declared.contains(standard.as_str()) {
            reasons.push("the standard is both adopted and declined".to_owned());
        }
        if !seen.insert((standard.as_str(), subgroup.as_deref())) {
            reasons.push("is declined more than once".to_owned());
        }
        let what = subgroup
            .as_ref()
            .map_or_else(|| standard.clone(), |key| format!("{standard}/{key}"));
        findings.extend(reasons.into_iter().map(|reason| {
            Finding::error(
                code::DECLINED_INVALID,
                format!("canon.toml: [[adopt.declined]] {what}: {reason}"),
            )
        }));
    }
    findings
}

/// Whether `text` is one non-empty line.
fn one_line(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains(['\n', '\r'])
}

/// Whether `text` is a task id: uppercase letters, `-` and digits, as
/// `TEAM-12`.
fn is_task(text: &str) -> bool {
    text.split_once('-').is_some_and(|(prefix, number)| {
        !prefix.is_empty()
            && prefix.bytes().all(|byte| byte.is_ascii_uppercase())
            && !number.is_empty()
            && number.bytes().all(|byte| byte.is_ascii_digit())
    })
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

/// The live rule `cited` covers, `STD-nn §Rn`, or `None` when `cited` names
/// the retired holder of a reissued number.
///
/// `until` is `[renumbering].until` from a format 2 `canon.lock`
/// (docs/format.md §9.6). A version at or below the limit for `cited`'s id
/// names the retired holder and covers no live baseline rule. An unversioned
/// citation, a version above that limit, and a version of an id the map does
/// not list all name the live rule.
#[must_use]
pub(crate) fn live_rule(cited: &Citation, until: &BTreeMap<String, u32>) -> Option<String> {
    match (cited.version, until.get(&cited.id).copied()) {
        (Some(version), Some(limit)) if version <= limit => None,
        (Some(_) | None, Some(_) | None) => Some(format!("{} §R{}", cited.id, cited.rule)),
    }
}

/// Whether `decision` is a path beneath the repository root, optionally
/// followed by `#anchor`.
fn decision_path(decision: &str) -> bool {
    let path = decision.split_once('#').map_or(decision, |(path, _)| path);
    config::beneath(path)
}

/// `text` (the whole of `canon.toml`, or `None` when there is none) with
/// `ids` added to or removed from `[adopt] standards`, in a table of format
/// 1 or 2. Only the list's bytes change: an id is appended after the last
/// element, or removed with its separating comma, so comments, order and
/// layout elsewhere are kept. With no `[adopt]` table, `canon` starts one of
/// format `format` at the end of the file; `format` is otherwise unused.
///
/// The table is linted ([`lint`]) before and after: an error only the new one
/// has refuses the change, and a warning only the new one has is returned.
/// The lint's other checks of a record read the files beside it against keys
/// other than `standards`, so this edit cannot change what they report.
///
/// # Errors
///
/// A [`Refusal`]; the caller writes nothing.
pub fn change(
    text: Option<&str>,
    change: Change,
    ids: &[String],
    canon: Option<&str>,
    format: u32,
) -> Result<Edited, Refusal> {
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
    let parsed = config::read(source).map_err(Refusal::Config)?;
    let started = parsed.adopt.is_none();
    let before = parsed.adopt.as_ref().map(lint).unwrap_or_default();
    let (text, expected) = match parsed.adopt {
        None => match (change, canon) {
            (Change::Add, Some(url)) => {
                if url.trim().is_empty() || url.chars().any(char::is_control) {
                    // The address is not repeated: it may hold credentials.
                    return Err(Refusal::Unsupported(
                        "--canon-url must be a URL without control characters".to_owned(),
                    ));
                }
                (start(source, url, ids, format), ids.to_vec())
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
    let reread = config::read(&text).ok().and_then(|config| config.adopt);
    let Some(adopt) = reread.filter(|adopt| adopt.standards == expected) else {
        return Err(Refusal::Unsupported(
            "[adopt] standards could not be changed in place".to_owned(),
        ));
    };
    let mut warnings = Vec::new();
    for finding in lint(&adopt) {
        if before.contains(&finding) {
            continue;
        }
        if !finding.warning {
            return Err(Refusal::Lint(finding));
        }
        // Two deviations of one dropped standard are one line.
        if !warnings.contains(&finding) {
            warnings.push(finding);
        }
    }
    Ok(Edited {
        text,
        adopt,
        started,
        warnings,
    })
}

/// Remove retired standards in place, preserving the rest of the adopter's declaration.
pub(crate) fn remove_retired(
    source: &str,
    standards: &[String],
    ids: &[String],
) -> Result<String, Refusal> {
    let edited = remove(source, &spans(source)?, standards, ids);
    let expected: Vec<_> = standards
        .iter()
        .filter(|id| !ids.contains(id))
        .cloned()
        .collect();
    if config::read(&edited)
        .ok()
        .and_then(|config| config.adopt)
        .is_none_or(|adopt| adopt.standards != expected)
    {
        return Err(Refusal::Unsupported(
            "could not remove retired standards in place".into(),
        ));
    }
    Ok(edited)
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

/// The text with a new `[adopt]` table for `url` and `ids` at its end. A
/// table of the first format leaves `format` out, and no table declares a
/// `profile`, so every part applies.
fn start(source: &str, url: &str, ids: &[String], format: u32) -> String {
    let quoted: Vec<String> = ids.iter().map(|id| format!("\"{id}\"")).collect();
    let mut text = source.to_owned();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if !text.is_empty() {
        text.push('\n');
    }
    let url = url.replace('\\', "\\\\").replace('"', "\\\"");
    let format = if format > config::FORMAT {
        format!("format = {format}\n")
    } else {
        String::new()
    };
    text.push_str(&format!(
        "[adopt]\n{format}canon = \"{url}\"\nstandards = [{}]\n",
        quoted.join(", ")
    ));
    text
}
