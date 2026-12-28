//! The lint of a canon (docs/format.md §8): every problem in `canon.toml`
//! and in each standard, as one line with a stable code. A format 1 canon
//! is linted here; a format 2 canon's standards and root by `structure`,
//! and a format 2 adopter's record against what it vendors and the canon by
//! [`adopter`].

pub mod adopter;
mod structure;

use std::collections::{BTreeMap, BTreeSet};

use crate::format::adopt;
use crate::format::config::{self, Adopt, Canon, Config};
use crate::format::index::{self, Check, Dated, Entry, Index, Stamp, State};
use crate::format::rule::{self, Bullet};
use crate::format::{FileKind, Tree, date, frontmatter, wrap};

pub use structure::{Gone, PartSummary, Summary, View, view};

/// The prose files every standard holds, the rules file aside.
pub(crate) const PROSE_FILES: [&str; 4] = ["why.md", "checks.md", "exemplars.md", "CHANGELOG.md"];

/// The frontmatter fields every rules file carries.
const REQUIRED_FIELDS: [&str; 8] = [
    "id",
    "title",
    "summary",
    "tags",
    "version",
    "created_date",
    "updated_date",
    "last_validated",
];

/// The code of a key Canon accepts for one more release and does not use.
pub(crate) const KEY_RETIRED: &str = "key_retired";

/// Whether a problem fails the lint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Fails the lint.
    Error,
    /// Reported; does not fail the lint.
    Warning,
    /// Information that needs no change now (format 2); does not fail the
    /// lint.
    Note,
}

/// Which numbered list a `rule_gap` names.
///
/// The public code stays `rule_gap`. A caller tells a principle-number gap
/// from a rule-number gap by this series, not by [`Problem::message`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapSeries {
    /// Rule numbers, `Rn`.
    Rule,
    /// A standard's own principle numbers, `Pn`.
    Principle,
}

impl GapSeries {
    /// The marker a gap sentence renders: `R` or `P`.
    fn marker(self) -> char {
        match self {
            Self::Rule => 'R',
            Self::Principle => 'P',
        }
    }
}

/// One problem the lint found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The standard it is in, `STD-nn`, or `canon` for the canon as a whole.
    pub standard: String,
    /// The stable code.
    pub code: &'static str,
    /// Whether it fails the lint.
    pub severity: Severity,
    /// One line saying what is wrong.
    pub message: String,
    /// The numbered list a `rule_gap` names. `None` for every other code.
    pub series: Option<GapSeries>,
}

impl Problem {
    /// A problem that is not a number gap.
    pub(crate) fn new(
        standard: impl Into<String>,
        code: &'static str,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            standard: standard.into(),
            code,
            severity,
            message: message.into(),
            series: None,
        }
    }

    /// Whether this is a principle-number `rule_gap`.
    ///
    /// [`Self::message`] is not read. A sentence that names `P` does not make
    /// a rule-number gap a principle gap, and a sentence that does not name
    /// `P` does not hide one.
    #[must_use]
    pub fn principle_number_gap(&self) -> bool {
        self.code == "rule_gap" && self.series == Some(GapSeries::Principle)
    }
}

/// What the lint read: the standards it found, and every problem.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Each standard found, in id order.
    pub standards: Vec<Standard>,
    /// Every problem, in the order found.
    pub problems: Vec<Problem>,
}

impl Report {
    /// Whether any problem fails the lint.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.problems
            .iter()
            .any(|problem| problem.severity == Severity::Error)
    }

    /// A findings collector for `standard`.
    fn findings(&mut self, standard: &str) -> Findings<'_> {
        Findings {
            standard: standard.to_owned(),
            problems: &mut self.problems,
        }
    }
}

/// A standard as the lint read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// The directory name, `STD-nn-<slug>`.
    pub directory: String,
    /// The frontmatter version, when valid.
    pub version: Option<u32>,
    /// The frontmatter title.
    pub title: Option<String>,
    /// The number of live rules.
    pub live: usize,
}

/// Inputs shared by the per-rule checks.
struct RuleEntryContext<'a> {
    id: &'a str,
    parsed: &'a Index,
    version: Option<u32>,
    script_files: &'a BTreeSet<String>,
}

/// The problems of one standard, collected under its id.
struct Findings<'report> {
    standard: String,
    problems: &'report mut Vec<Problem>,
}

impl Findings<'_> {
    /// Record an error.
    fn error(&mut self, code: &'static str, message: String) {
        self.push(code, Severity::Error, message);
    }

    /// Record a warning.
    fn warning(&mut self, code: &'static str, message: String) {
        self.push(code, Severity::Warning, message);
    }

    /// Record a note.
    fn note(&mut self, code: &'static str, message: String) {
        self.push(code, Severity::Note, message);
    }

    /// Record a problem that is not a number gap.
    fn push(&mut self, code: &'static str, severity: Severity, message: String) {
        self.problems
            .push(Problem::new(self.standard.clone(), code, severity, message));
    }

    /// Record a `rule_gap` in `series`. The sentence is rendered from `series`;
    /// it is not what a caller uses to tell the two lists apart.
    fn gap(&mut self, series: GapSeries, message: String) {
        self.problems.push(Problem {
            standard: self.standard.clone(),
            code: "rule_gap",
            severity: Severity::Error,
            message,
            series: Some(series),
        });
    }
}

/// Lint a repository's `canon.toml`: `config` is its text, `tree` the
/// files of the directory its `[canon] path` names. A `[canon]` table is
/// linted with its standards; an `[adopt]` table's declaration is linted
/// under `adopt`; a file may hold both, and must hold one. Each table is
/// read in format 1 or 2 ([`config::read`]).
#[must_use]
pub fn canon(config: &str, tree: &Tree) -> Report {
    let (mut report, parsed) = canon_without_adopt(config, tree);
    if let Some(adopt) = parsed.as_ref().and_then(|parsed| parsed.adopt.as_ref()) {
        report.problems.extend(adopt_problems(adopt));
    }
    report
}

/// Lint `canon.toml` and any `[canon]` standards in `tree`, returning the
/// parsed configuration so the caller can lint `[adopt]` together with the
/// files beside it.
pub(crate) fn canon_without_adopt(config: &str, tree: &Tree) -> (Report, Option<Config>) {
    let mut report = Report::default();
    let parsed = match config::read(config) {
        Ok(parsed) => parsed,
        Err(refusal) => {
            let message = refusal.message_for(config::LATEST);
            report.findings("canon").error(refusal.code(), message);
            return (report, None);
        }
    };
    if parsed.canon.is_none() && parsed.adopt.is_none() {
        report.findings("canon").error(
            "config_invalid",
            "canon.toml: there is neither a [canon] nor an [adopt] table".to_owned(),
        );
    }
    if let Some(canon) = &parsed.canon {
        lint_canon(canon, tree, &mut report);
    }
    (report, Some(parsed))
}

/// The problems of an `[adopt]` table alone, under `adopt`.
#[must_use]
pub(crate) fn adopt_problems(adopt: &Adopt) -> Vec<Problem> {
    adopt::lint(adopt)
        .into_iter()
        .map(|finding| {
            Problem::new(
                "adopt",
                finding.code,
                if finding.warning {
                    Severity::Warning
                } else {
                    Severity::Error
                },
                finding.message,
            )
        })
        .collect()
}

/// Each key `canon` and the `rules.toml` files in `tree` hold that Canon no
/// longer uses, as a warning that names it. Such a key is accepted for one
/// release and otherwise ignored (STD-01 R35).
#[must_use]
pub(crate) fn retired_keys(canon: &Canon, tree: &Tree) -> Vec<Problem> {
    let mut report = Report::default();
    if canon.upkeep.is_some() {
        report.findings("canon").warning(
            KEY_RETIRED,
            "canon.toml: [canon.upkeep] is no longer used and is ignored; delete it, because the next \
             release refuses it"
                .to_owned(),
        );
    }
    for path in tree.files.keys() {
        let Some((directory, index::FILE)) = path.split_once('/') else {
            continue;
        };
        let (Some(id), Some(text)) = (super::standard_id(directory), tree.text(path)) else {
            continue;
        };
        let parsed = if canon.format >= 2 {
            index::parse_facts(&text).map(|facts| facts.rules)
        } else {
            index::parse(&text)
        };
        let kept: Vec<String> = parsed
            .unwrap_or_default()
            .iter()
            .filter(|(_, entry)| entry.kept.is_some())
            .map(|(number, _)| format!("R{number}"))
            .collect();
        if !kept.is_empty() {
            report.findings(&id).warning(
                KEY_RETIRED,
                format!(
                    "{id}: rules.toml: `kept` on {} is no longer used and is ignored; delete it, because the next release refuses it",
                    kept.join(", ")
                ),
            );
        }
    }
    report.problems
}

/// Lint the canon `[canon]` declares and the standards in `tree`.
fn lint_canon(canon: &Canon, tree: &Tree, report: &mut Report) {
    report.problems.extend(retired_keys(canon, tree));
    let mut format_two = (canon.format >= 2).then(|| structure::Context::new(canon, tree, report));
    let retired: BTreeSet<&str> = canon
        .retired
        .iter()
        .filter(|entry| entry.until.is_none())
        .map(|entry| entry.id.as_str())
        .collect();
    let mut by_id: BTreeMap<(usize, String, String), Vec<String>> = BTreeMap::new();
    let mut misnamed = BTreeSet::new();
    for path in tree.files.keys() {
        let Some((directory, _)) = path.split_once('/') else {
            // The tree holds no directory, so a first-level entry named like a
            // standard is a link, a fifo or a file where the directory belongs.
            if numbered_id(path).is_some() {
                report.findings("canon").error(
                    "layout_extra",
                    format!("{path} is not a directory, so it is not read as a standard"),
                );
            }
            continue;
        };
        if let Some((id, digits)) = numbered_id(directory) {
            let significant = digits.trim_start_matches('0');
            let significant = if significant.is_empty() {
                "0"
            } else {
                significant
            };
            let dirs = by_id
                .entry((significant.len(), significant.to_owned(), id))
                .or_default();
            if !dirs.iter().any(|known| known == directory) {
                dirs.push(directory.to_owned());
            }
        } else if directory.starts_with("STD-") {
            misnamed.insert(directory.to_owned());
        }
    }
    for directory in misnamed {
        report.findings("canon").error(
            "layout_extra",
            format!("{directory} is not named STD-nn-<slug>, so it is not read as a standard"),
        );
    }
    for ((_, _, id), directories) in &by_id {
        let mut findings = report.findings(id);
        if directories.len() > 1 {
            findings.error(
                "id_mismatch",
                format!("{id}: {} directories share the id", directories.join(", ")),
            );
        }
        if retired.contains(id.as_str()) {
            findings.error(
                "id_retired",
                format!("{id}: the id is retired in canon.toml and is never reused"),
            );
        }
        for directory in directories {
            let standard = match format_two.as_mut() {
                Some(context) => context.standard(id, directory, report),
                None => lint_standard(canon, tree, id, directory, report),
            };
            report.standards.push(standard);
        }
    }
    if let Some(context) = &format_two {
        context.canon_wide(report);
    }
    for (path, file) in &tree.files {
        let is_index = path
            .split_once('/')
            .is_some_and(|(directory, rel)| numbered_id(directory).is_some() && rel == index::FILE);
        let is_prose = path.ends_with(".md");
        if file.kind == FileKind::Other || !(is_prose || is_index) {
            continue;
        }
        let owner = path
            .split_once('/')
            .and_then(|(directory, _)| numbered_id(directory))
            .map_or_else(|| "canon".to_owned(), |(id, _)| id);
        if let Err(err) = std::str::from_utf8(&file.bytes) {
            report.findings(&owner).error(
                "utf8_invalid",
                format!(
                    "{path}: is not valid UTF-8 (invalid byte at offset {})",
                    err.valid_up_to()
                ),
            );
        }
        if !is_prose {
            continue;
        }
        for (line, block) in wrap::wrapped(&String::from_utf8_lossy(&file.bytes)) {
            report.findings(&owner).error(
                "line_wrapped",
                format!(
                    "{path}:{line}: {} spans more than one source line",
                    block.label()
                ),
            );
        }
    }
}

/// `(STD-nn, digits)` for a directory named `STD-nn-<slug>`.
fn numbered_id(directory: &str) -> Option<(String, String)> {
    let id = super::standard_id(directory)?;
    let digits = id[4..].to_owned();
    Some((id, digits))
}

/// Lint one standard directory.
fn lint_standard(
    canon: &Canon,
    tree: &Tree,
    id: &str,
    directory: &str,
    report: &mut Report,
) -> Standard {
    let rules_file = format!("STD-{}.md", &id[4..]);
    let mut findings = report.findings(id);
    let (has_index, script_files) = lint_layout(&mut findings, tree, directory, &rules_file);
    let text = |name: &str| {
        tree.text(&format!("{directory}/{name}"))
            .unwrap_or_default()
    };
    let main = text(&rules_file);
    let (fields, version) = lint_frontmatter(&mut findings, id, directory, &main);
    let bullets = rule::bullets(&main);
    let seen = lint_rule_numbers(&mut findings, id, &main, &bullets);
    let why = rule::why_entries(&text("why.md"));
    let checks = rule::in_checks(&text("checks.md"));
    lint_prose_coverage(&mut findings, id, &seen, &why, &checks);
    lint_changelog(&mut findings, id, version, &text("CHANGELOG.md"));
    if has_index {
        match index::parse(&text(index::FILE)) {
            Ok(parsed) => lint_index(
                &mut findings,
                id,
                &parsed,
                &bullets,
                version,
                &why,
                &script_files,
            ),
            Err(reason) => findings.error("index_invalid", format!("{id}: rules.toml: {reason}")),
        }
    }
    let live = bullets.iter().filter(|bullet| !bullet.retired).count();
    lint_budget(&mut findings, canon, id, live);
    Standard {
        id: id.to_owned(),
        directory: directory.to_owned(),
        version,
        title: fields
            .get("title")
            .cloned()
            .filter(|title| !title.is_empty()),
        live,
    }
}

/// Check the standard's required paths and its layout.
fn lint_layout(
    findings: &mut Findings<'_>,
    tree: &Tree,
    directory: &str,
    rules_file: &str,
) -> (bool, BTreeSet<String>) {
    let prefix = format!("{directory}/");
    let entries: BTreeMap<&str, FileKind> = tree
        .files
        .iter()
        .filter_map(|(path, file)| path.strip_prefix(&prefix).map(|rel| (rel, file.kind)))
        .collect();
    let required: Vec<&str> = std::iter::once(rules_file)
        .chain(PROSE_FILES)
        .chain([index::FILE])
        .collect();
    let mut scripts = BTreeSet::new();
    for missing in required.iter().filter(|name| !entries.contains_key(**name)) {
        findings.error("layout_missing", format!("{directory} has no {missing}"));
    }
    for (rel, kind) in &entries {
        let is_script = index::is_script_path(rel);
        if *kind == FileKind::Other {
            findings.error(
                "layout_extra",
                format!("{directory}/{rel} is not a regular file"),
            );
        } else if is_script {
            scripts.insert((*rel).to_owned());
            if index::is_hidden_script(rel) {
                findings.error(
                    "layout_extra",
                    format!("{directory} holds {rel}, which format 1 does not list"),
                );
            }
        } else if !required.contains(rel) {
            findings.error(
                "layout_extra",
                format!("{directory} holds {rel}, which format 1 does not list"),
            );
        }
    }
    (entries.contains_key(index::FILE), scripts)
}

/// Check the standard rules file's frontmatter.
fn lint_frontmatter(
    findings: &mut Findings<'_>,
    id: &str,
    directory: &str,
    main: &str,
) -> (BTreeMap<String, String>, Option<u32>) {
    if frontmatter::is_unterminated(main) {
        findings.error(
            "frontmatter_invalid",
            format!("{id}: frontmatter has no closing --- line"),
        );
    }
    let fields = frontmatter::fields(main);
    let first_tag = frontmatter::first_item(main, "tags");
    for field in REQUIRED_FIELDS {
        if field == "tags" && first_tag.is_none() && fields.contains_key(field) {
            findings.error(
                "frontmatter_invalid",
                format!("{id}: frontmatter tags is not a list"),
            );
        } else if fields.get(field).is_none_or(String::is_empty)
            && !(field == "tags" && first_tag.is_some())
        {
            findings.error(
                "frontmatter_invalid",
                format!("{id}: frontmatter has no {field}"),
            );
        }
    }
    for field in ["created_date", "updated_date", "last_validated"] {
        if let Some(value) = fields
            .get(field)
            .filter(|value| !value.is_empty() && !date::is_date(value))
        {
            findings.error(
                "frontmatter_invalid",
                format!("{id}: frontmatter {field} {value:?} is not YYYY-MM-DD"),
            );
        }
    }
    if let Some(first) = first_tag
        && first != "standard"
    {
        findings.error(
            "frontmatter_invalid",
            format!("{id}: the first tag is {first:?}, not standard"),
        );
    }
    let version = frontmatter::version(&fields);
    if version.is_none() {
        findings.error(
            "version_invalid",
            format!(
                "{id}: frontmatter version {:?} is not a positive integer",
                fields.get("version").map_or("", String::as_str)
            ),
        );
    }
    if let Some(declared) = fields
        .get("id")
        .filter(|declared| !declared.is_empty() && declared.as_str() != directory)
    {
        findings.error(
            "id_mismatch",
            format!("{id}: frontmatter id {declared:?} is not the directory name {directory}"),
        );
    }
    if let Err(reason) = frontmatter::binds(main) {
        findings.error("binds_invalid", format!("{id}: frontmatter {reason}"));
    }
    (fields, version)
}

/// Check rule numbering and return the numbers that are present.
fn lint_rule_numbers(
    findings: &mut Findings<'_>,
    id: &str,
    main: &str,
    bullets: &[Bullet],
) -> BTreeSet<u32> {
    let mut seen = BTreeSet::new();
    for bullet in bullets {
        if !seen.insert(bullet.number) {
            findings.error(
                "rule_reused",
                format!("{id}: R{} is defined more than once", bullet.number),
            );
        }
    }
    if !seen.is_empty() {
        lint_rule_gaps(findings, id, GapSeries::Rule, &seen);
    } else if !main.is_empty() {
        findings.error(
            "rules_missing",
            format!("{id}: its ## Rules section defines no rule"),
        );
    }
    seen
}

/// Report each run of numbers that no rule ([`GapSeries::Rule`]) or principle
/// ([`GapSeries::Principle`]) defines: below the lowest, or between two defined
/// ones. One problem per run, so the work and the report follow the defined
/// numbers, not the size of the gaps: a typo such as `R100000000` yields one
/// problem naming the run it opens. The series is stored on the problem; the
/// sentence only renders it.
fn lint_rule_gaps(findings: &mut Findings<'_>, id: &str, series: GapSeries, seen: &BTreeSet<u32>) {
    let letter = series.marker();
    let mut below = 0;
    for &number in seen {
        if number - below > 1 {
            let (first, last) = (below + 1, number - 1);
            let missing = if first == last {
                format!("{letter}{first} is")
            } else {
                format!("{letter}{first} to {letter}{last} are")
            };
            findings.gap(
                series,
                format!("{id}: {missing} not defined; a number is retired in place, never removed"),
            );
        }
        below = number;
    }
}

/// Check that every numbered rule has its prose entries.
fn lint_prose_coverage(
    findings: &mut Findings<'_>,
    id: &str,
    seen: &BTreeSet<u32>,
    why: &BTreeMap<u32, String>,
    checks: &BTreeSet<u32>,
) {
    for number in seen {
        if !why.contains_key(number) {
            findings.error(
                "why_missing",
                format!("{id}: R{number} has no entry in why.md"),
            );
        }
        if !checks.contains(number) {
            findings.error(
                "check_missing",
                format!("{id}: R{number} has no row in checks.md"),
            );
        }
    }
}

/// Check that the current frontmatter version is listed in the changelog.
fn lint_changelog(findings: &mut Findings<'_>, id: &str, version: Option<u32>, changelog: &str) {
    if let Some(current) =
        version.filter(|current| !rule::changelog_versions(changelog).contains(current))
    {
        findings.error(
            "changelog_missing",
            format!("{id}: version {current} has no entry in CHANGELOG.md"),
        );
    }
}

/// Report a standard that exceeds its configured live-rule budget.
fn lint_budget(findings: &mut Findings<'_>, canon: &Canon, id: &str, live: usize) {
    if let Some(budget) = canon
        .budget
        .get(id)
        .filter(|budget| live > usize::try_from(budget.rules).unwrap_or(usize::MAX))
    {
        findings.push(
            "over_budget",
            Severity::Warning,
            format!(
                "{id}: {live} live rules, past its budget of {}",
                budget.rules
            ),
        );
    }
}

/// Hold `rules.toml` and the prose in step.
fn lint_index(
    findings: &mut Findings<'_>,
    id: &str,
    parsed: &Index,
    bullets: &[Bullet],
    version: Option<u32>,
    why: &BTreeMap<u32, String>,
    script_files: &BTreeSet<String>,
) {
    let by_number: BTreeMap<u32, &Bullet> = bullets
        .iter()
        .map(|bullet| (bullet.number, bullet))
        .collect();
    for number in by_number
        .keys()
        .filter(|number| !parsed.contains_key(number))
    {
        findings.error(
            "index_missing",
            format!("{id}: R{number} has no table in rules.toml"),
        );
    }
    let mut named_scripts = BTreeSet::new();
    for (number, entry) in parsed {
        let bullet = by_number.get(number).copied();
        if let Some(script) = entry
            .script
            .as_ref()
            .filter(|script| index::is_hidden_script(script))
        {
            findings.error(
                "index_invalid",
                format!(
                    "{id}: rules.toml [R{number}]: script {script:?} starts with a dot, so format 1's check.sh never runs it"
                ),
            );
        }
        lint_rule_entry(
            findings,
            &RuleEntryContext {
                id,
                parsed,
                version,
                script_files,
            },
            *number,
            entry,
            bullet,
            (false, "state or cluster"),
            why.get(number).map_or("", String::as_str),
        );
        if bullet.is_some()
            && let Some(script) = &entry.script
        {
            named_scripts.insert(script.clone());
        }
    }
    for script in script_files
        .difference(&named_scripts)
        .filter(|script| !index::is_hidden_script(script))
    {
        findings.error(
            "script_unused",
            format!("{id}: {script} is named by no rule"),
        );
    }
}

/// Check the facts shared by both formats, leaving script ownership to the caller.
fn lint_rule_entry(
    findings: &mut Findings<'_>,
    context: &RuleEntryContext<'_>,
    number: u32,
    entry: &Entry,
    bullet: Option<&Bullet>,
    mismatch: (bool, &str),
    entry_text: &str,
) {
    let RuleEntryContext {
        id,
        parsed,
        version,
        script_files,
    } = context;
    let Some(bullet) = bullet else {
        findings.error(
            "index_extra",
            format!("{id}: rules.toml has [R{number}], which no rule bullet defines"),
        );
        return;
    };
    for reason in entry_problems(entry, *version) {
        findings.error(
            "index_invalid",
            format!("{id}: rules.toml [R{number}]: {reason}"),
        );
    }
    let state_matches = (entry.state == State::Retired) == bullet.retired;
    if !state_matches || entry.cluster != bullet.cluster || mismatch.0 {
        findings.error(
            "index_mismatch",
            format!(
                "{id}: rules.toml [R{number}] disagrees with its bullet on {}",
                mismatch.1
            ),
        );
    }
    if entry.state == State::Live && entry.merged_into.is_some() {
        findings.error(
            "merge_invalid",
            format!("{id}: R{number} is live, so it cannot be merged into another rule"),
        );
    } else if let Some(target) = &entry.merged_into
        && let Err(reason) = merge_chain(parsed, number, target)
    {
        findings.error(
            "merge_invalid",
            format!("{id}: R{number} merged_into {target}: {reason}"),
        );
    }
    if let Some(script) = &entry.script
        && !script_files.contains(script)
    {
        findings.error(
            "script_missing",
            format!("{id}: R{number} names {script}, which does not exist"),
        );
    }
    for reference in entry
        .refs
        .iter()
        .filter(|reference| !entry_text.contains(reference.as_str()))
    {
        findings.error(
            "ref_unstated",
            format!("{id}: R{number} ref {reference:?} is not in its why.md entry"),
        );
    }
}

/// Check dates, versions and retirement state for either kind of entry.
fn stamp_problems(
    added: &Stamp,
    changed: Option<&Dated>,
    retired: Option<&Dated>,
    state: State,
    version: Option<u32>,
    noun: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut dated = Vec::new();
    if let Stamp::Known(added) = added {
        dated.push(("added", added));
    }
    dated.extend(changed.map(|changed| ("changed", changed)));
    dated.extend(retired.map(|retired| ("retired", retired)));
    for (name, stamp) in dated {
        if !date::is_date(&stamp.date) {
            problems.push(format!("{name}.date {:?} is not YYYY-MM-DD", stamp.date));
        }
        if version.is_some_and(|current| stamp.version > current || stamp.version == 0) {
            problems.push(format!(
                "{name}.version {} is not between 1 and the standard's version",
                stamp.version
            ));
        }
    }
    match state {
        State::Live if retired.is_some() => {
            problems.push(format!("a live {noun} has no retired date"))
        }
        State::Retired if retired.is_none() => {
            problems.push(format!("a retired {noun} needs retired"))
        }
        State::Live | State::Retired => {}
    }
    problems
}

/// What is wrong with one index entry on its own.
fn entry_problems(entry: &Entry, version: Option<u32>) -> Vec<String> {
    let mut problems = stamp_problems(
        &entry.added,
        entry.changed.as_ref(),
        entry.retired.as_ref(),
        entry.state,
        version,
        "rule",
    );
    match entry.check {
        Check::Portable if entry.script.is_none() => {
            problems.push("a portable rule needs script".to_owned())
        }
        Check::Local | Check::Review if entry.script.is_some() => {
            problems.push("only a portable rule names a script".to_owned())
        }
        Check::Portable | Check::Local | Check::Review => {}
    }
    if entry.partial && entry.check != Check::Local {
        problems.push("partial is only for a local check".to_owned());
    }
    if let Some(script) = entry
        .script
        .as_ref()
        .filter(|script| !index::is_script_path(script))
    {
        problems.push(format!(
            "script {script:?} is not checks/<name>.sh or checks/<name>.py"
        ));
    }
    problems
}

/// Follow `merged_into` from `start` to a live rule.
fn merge_chain(parsed: &Index, start: u32, first: &str) -> Result<(), String> {
    let mut visited = BTreeSet::from([start]);
    let mut target = first.to_owned();
    loop {
        let number = rule::parse_rule_number(&target)
            .ok_or_else(|| format!("{target:?} is not a rule such as R12"))?;
        if !visited.insert(number) {
            return Err("the chain loops".to_owned());
        }
        let entry = parsed
            .get(&number)
            .ok_or_else(|| format!("R{number} is not a rule of this standard"))?;
        match (&entry.state, &entry.merged_into) {
            (State::Live, _) => return Ok(()),
            (State::Retired, Some(next)) => target.clone_from(next),
            (State::Retired, None) => {
                return Err(format!("R{number} is retired and merged into nothing"));
            }
        }
    }
}
