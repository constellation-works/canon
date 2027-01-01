//! The format 2 lint of a canon (docs/format.md §9.9): the vocabulary and
//! the principles at its root, each standard's parts and the facts that
//! place and forward its rules, and the forwarding across the canon.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{
    Findings, GapSeries, PROSE_FILES, Report, RuleEntryContext, Standard, lint_budget,
    lint_changelog, lint_frontmatter, lint_rule_entry, lint_rule_gaps, stamp_problems,
};
use crate::format::adopt::{self, Citation};
use crate::format::config::{Canon, Retired};
use crate::format::index::{self, Facts, PrincipleEntry, Stamp, State};
use crate::format::part::{self, Part, STANDARD_STATUSES, SUBGROUP_FILES, SUBGROUP_STATUSES};
use crate::format::principle::{self, Principles};
use crate::format::vocabulary::{self, Vocabulary};
use crate::format::{FileKind, Tree, date, frontmatter, listing, rule};

/// The name problems of the canon root are reported under.
const ROOT: &str = "canon";

/// The name problems of the principles are reported under.
const PRINCIPLES: &str = "principles";

/// What the lint of a format 2 canon carries from its root to each standard
/// and from the standards to the canon-wide checks.
pub(super) struct Context<'canon> {
    /// The declaration.
    canon: &'canon Canon,
    /// The canon's files.
    tree: &'canon Tree,
    /// The vocabulary; empty when the file is missing or unreadable.
    vocabulary: Vocabulary,
    /// The principles, when the canon has them.
    principles: Option<Principles>,
    /// The id of every standard directory.
    ids: BTreeSet<String>,
    /// Each standard's facts, as linted.
    facts: BTreeMap<String, Facts>,
}

impl<'canon> Context<'canon> {
    /// Read and lint the root: `vocabulary.toml` and `principles/`.
    pub(super) fn new(canon: &'canon Canon, tree: &'canon Tree, report: &mut Report) -> Self {
        let vocabulary = read_vocabulary(tree, report);
        let principles = read_principles(tree, report);
        let ids = tree
            .files
            .keys()
            .filter_map(|path| path.split_once('/'))
            .filter_map(|(directory, _)| crate::format::standard_id(directory))
            .collect();
        Self {
            canon,
            tree,
            vocabulary,
            principles,
            ids,
            facts: BTreeMap::new(),
        }
    }

    /// The canon-wide checks: each retired standard's `rules` map, every
    /// `moved_to` target and every forwarding cycle.
    pub(super) fn canon_wide(&self, report: &mut Report) {
        let mut findings = report.findings(ROOT);
        for entry in &self.canon.retired {
            let id = &entry.id;
            let Some(rules) = &entry.rules else {
                if !entry.relocated.is_empty() {
                    findings.error(
                        "forward_invalid",
                        format!("canon.toml: retired {id} has relocated but no rules map"),
                    );
                }
                continue;
            };
            let mut numbers: BTreeMap<char, BTreeSet<u32>> = BTreeMap::new();
            for (key, targets) in rules {
                let number = rule::parse_rule_number(key)
                    .map(|number| ('R', number))
                    .or_else(|| rule::parse_principle_number(key).map(|number| ('P', number)));
                let Some((letter, number)) = number else {
                    findings.error(
                        "forward_invalid",
                        format!("canon.toml: retired {id} rules key {key:?} is not Rn or Pn"),
                    );
                    continue;
                };
                numbers.entry(letter).or_default().insert(number);
                for target in targets.iter().filter(|target| !self.defined(target)) {
                    findings.error(
                        "forward_invalid",
                        format!(
                            "canon.toml: retired {id} {key} goes to {target}, which is not a rule or canon principle the canon defined"
                        ),
                    );
                }
            }
            for (letter, seen) in &numbers {
                let mut below = 0;
                for &number in seen {
                    if number - below > 1 {
                        findings.error(
                            "forward_invalid",
                            format!(
                                "canon.toml: retired {id} rules misses {letter}{}; the map names every number the standard defined",
                                below + 1
                            ),
                        );
                    }
                    below = number;
                }
            }
            for key in entry
                .relocated
                .keys()
                .filter(|key| !rules.contains_key(*key))
            {
                findings.error(
                    "forward_invalid",
                    format!("canon.toml: retired {id} relocates {key}, which its rules map lacks"),
                );
            }
        }
        for (id, facts) in &self.facts {
            for (number, reach) in &facts.reach {
                for target in reach.moved_to.iter().filter(|target| !self.defined(target)) {
                    findings.error(
                        "forward_invalid",
                        format!(
                            "{id}: R{number} moved_to {target}, which is not a rule or canon principle the canon defined"
                        ),
                    );
                }
            }
        }
        for cycle in cycles(&edges(self.canon, &self.facts, self.principles.as_ref())) {
            findings.error(
                "forward_cycle",
                format!("following {} returns to {}", cycle.join(" → "), cycle[0]),
            );
        }
        for problem in renumbering_problems(self.canon) {
            findings.error("renumbering_invalid", problem);
        }
    }

    /// Whether `target` names a rule (`STD-mm §Rk`) or a canon principle
    /// (`CP-n`) the canon ever defined, live or retired.
    fn defined(&self, target: &str) -> bool {
        if let Some(number) = principle::parse_id(target) {
            return self
                .principles
                .as_ref()
                .is_some_and(|principles| principles.defines(number));
        }
        let Some(Citation { id, version, rule }) = adopt::parse_citation(target) else {
            return false;
        };
        let key = format!("R{rule}");
        let gone = |entry: &&Retired| {
            entry.id == id
                && match (version, entry.until) {
                    // A version names the standard that held the number then.
                    (Some(cited), Some(until)) => cited <= until,
                    (None, None) => true,
                    (Some(_), None) | (None, Some(_)) => false,
                }
        };
        if version.is_none()
            && let Some(facts) = self.facts.get(&id)
        {
            return facts.rules.contains_key(&rule);
        }
        self.canon
            .retired
            .iter()
            .filter(gone)
            .filter_map(|entry| entry.rules.as_ref())
            .any(|rules| rules.contains_key(&key))
    }

    /// Check the standard's entries and its subgroups' entries; whether it
    /// has `rules.toml` and `INDEX.md`, and its scripts.
    fn layout(
        &self,
        findings: &mut Findings<'_>,
        directory: &str,
        rules_file: &str,
        keys: &BTreeSet<String>,
    ) -> (bool, bool, BTreeSet<String>) {
        let prefix = format!("{directory}/");
        let entries: BTreeMap<&str, FileKind> = self
            .tree
            .files
            .iter()
            .filter_map(|(path, file)| path.strip_prefix(&prefix).map(|rel| (rel, file.kind)))
            .collect();
        let required: Vec<&str> = std::iter::once(rules_file)
            .chain(PROSE_FILES)
            .chain([index::FILE, listing::FILE])
            .collect();
        for missing in required.iter().filter(|name| !entries.contains_key(**name)) {
            findings.error("layout_missing", format!("{directory} has no {missing}"));
        }
        let mut scripts = BTreeSet::new();
        for (rel, kind) in &entries {
            if let Some((first, rest)) = rel.split_once('/')
                && first != "checks"
            {
                if *kind == FileKind::Other || !SUBGROUP_FILES.contains(&rest) {
                    findings.error(
                        "subgroup_layout",
                        format!(
                            "{directory}/{rel}: a subgroup directory holds exactly rules.md, why.md, checks.md and exemplars.md"
                        ),
                    );
                }
                continue;
            }
            let is_script = index::is_script_path(rel);
            if *kind == FileKind::Other {
                findings.error(
                    "layout_extra",
                    format!("{directory}/{rel} is not a regular file"),
                );
            } else if is_script {
                scripts.insert((*rel).to_owned());
            } else if !required.contains(rel) {
                findings.error(
                    "layout_extra",
                    format!("{directory} holds {rel}, which format 2 does not list"),
                );
            }
        }
        for key in keys {
            for file in SUBGROUP_FILES {
                if !entries.contains_key(format!("{key}/{file}").as_str()) {
                    findings.error(
                        "subgroup_layout",
                        format!("{directory}/{key} has no {file}"),
                    );
                }
            }
            if !self.vocabulary.profile.contains_key(key) {
                findings.error(
                    "subgroup_unknown_key",
                    format!(
                        "{directory}/{key}: {key:?} is not a [profile] key of vocabulary.toml, so it names no subgroup"
                    ),
                );
            }
        }
        (
            entries.contains_key(index::FILE),
            entries.contains_key(listing::FILE),
            scripts,
        )
    }

    /// Check the format 2 fields of `STD-nn.md`: `status`, `successor`,
    /// `applies`, `tags` and `concern`.
    fn standard_fields(
        &self,
        findings: &mut Findings<'_>,
        id: &str,
        main: &str,
        fields: &BTreeMap<String, String>,
    ) {
        let status = fields.get("status").filter(|status| !status.is_empty());
        match status {
            None => findings.error(
                "status_invalid",
                format!("{id}: frontmatter has no status; it is draft, active or deprecated"),
            ),
            Some(status) if !STANDARD_STATUSES.contains(&status.as_str()) => findings.error(
                "status_invalid",
                format!("{id}: frontmatter status {status:?} is not draft, active or deprecated"),
            ),
            Some(_) => {}
        }
        if let Some(successor) = fields.get("successor").filter(|value| !value.is_empty()) {
            let reason = if !adopt::is_standard_id(successor) {
                Some("is not a standard id STD-nn")
            } else if status.map(String::as_str) != Some("deprecated") {
                Some("is only for a deprecated standard")
            } else if successor == id || !self.ids.contains(successor) {
                Some("names no other standard of the canon")
            } else {
                None
            };
            if let Some(reason) = reason {
                findings.error(
                    "successor_invalid",
                    format!("{id}: frontmatter successor {successor:?} {reason}"),
                );
            }
        }
        if fields.contains_key("applies") {
            match frontmatter::items(main, "applies") {
                None => findings.error(
                    "frontmatter_invalid",
                    format!("{id}: frontmatter applies is not a list"),
                ),
                Some(keys) => {
                    for key in keys
                        .iter()
                        .filter(|key| !self.vocabulary.profile.contains_key(*key))
                    {
                        findings.error(
                            "applies_unknown",
                            format!(
                                "{id}: frontmatter applies {key:?}, which is not a [profile] key"
                            ),
                        );
                    }
                }
            }
        }
        for tag in frontmatter::items(main, "tags")
            .unwrap_or_default()
            .iter()
            .skip(1)
        {
            if !self.vocabulary.knows(tag) {
                findings.error(
                    "tag_unknown",
                    format!("{id}: frontmatter tag {tag:?} is not a key of vocabulary.toml"),
                );
            }
        }
        if fields
            .get("concern")
            .is_none_or(|concern| concern.trim().is_empty())
        {
            findings.error(
                "concern_missing",
                format!(
                    "{id}: frontmatter has no concern, the question a reviewer asks of a change"
                ),
            );
        }
    }

    /// Check a subgroup's `rules.md` frontmatter.
    fn subgroup_fields(&self, findings: &mut Findings<'_>, id: &str, subgroup: &Part) {
        let file = &subgroup.file;
        let Some(key) = subgroup.key.as_deref() else {
            return;
        };
        if subgroup.text.is_empty() {
            return;
        }
        let opens = subgroup
            .text
            .lines()
            .next()
            .map(|line| line.trim_end_matches('\r'))
            == Some("---");
        if !opens {
            findings.error(
                "subgroup_invalid",
                format!("{id}: {file} has no frontmatter"),
            );
            return;
        }
        if frontmatter::is_unterminated(&subgroup.text) {
            findings.error(
                "subgroup_invalid",
                format!("{id}: {file} frontmatter has no closing --- line"),
            );
        }
        let fields = frontmatter::fields(&subgroup.text);
        for required in ["subgroup", "title", "status"] {
            if fields.get(required).is_none_or(String::is_empty) {
                findings.error(
                    "subgroup_invalid",
                    format!("{id}: {file} frontmatter has no {required}"),
                );
            }
        }
        if let Some(named) = fields
            .get("subgroup")
            .filter(|named| !named.is_empty() && *named != key)
        {
            findings.error(
                "subgroup_invalid",
                format!("{id}: {file} names subgroup {named:?}, not its directory {key}"),
            );
        }
        if let Some(status) = subgroup
            .status
            .as_ref()
            .filter(|status| !SUBGROUP_STATUSES.contains(&status.as_str()))
        {
            findings.error(
                "status_invalid",
                format!(
                    "{id}: {file} status {status:?} is not draft, active, deprecated or retired"
                ),
            );
        }
        for tag in frontmatter::items(&subgroup.text, "tags").unwrap_or_default() {
            if !self.vocabulary.knows(&tag) {
                findings.error(
                    "tag_unknown",
                    format!("{id}: {file} tag {tag:?} is not a key of vocabulary.toml"),
                );
            }
        }
        if let Err(reason) = frontmatter::binds(&subgroup.text) {
            findings.error(
                "binds_invalid",
                format!("{id}: {file} frontmatter {reason}"),
            );
        }
    }

    /// Hold `rules.toml` and the parts in step.
    fn facts_lint(
        &self,
        findings: &mut Findings<'_>,
        id: &str,
        facts: &Facts,
        parts: &[Part],
        version: Option<u32>,
        scripts: &BTreeSet<String>,
    ) {
        let mut rules: BTreeMap<u32, (&Part, &rule::Bullet)> = BTreeMap::new();
        let mut principles: BTreeMap<u32, (&Part, &rule::Bullet)> = BTreeMap::new();
        for part in parts {
            for bullet in &part.rules {
                rules.entry(bullet.number).or_insert((part, bullet));
            }
            for bullet in &part.principles {
                principles.entry(bullet.number).or_insert((part, bullet));
            }
        }
        for number in rules
            .keys()
            .filter(|number| !facts.rules.contains_key(number))
        {
            findings.error(
                "index_missing",
                format!("{id}: R{number} has no table in rules.toml"),
            );
        }
        for number in principles
            .keys()
            .filter(|number| !facts.principles.contains_key(number))
        {
            findings.error(
                "index_missing",
                format!("{id}: P{number} has no table in rules.toml"),
            );
        }
        let mut named: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (number, entry) in &facts.rules {
            let rule = rules.get(number);
            let reach = facts.reach.get(number).cloned().unwrap_or_default();
            lint_rule_entry(
                findings,
                &RuleEntryContext {
                    id,
                    parsed: &facts.rules,
                    version,
                    script_files: scripts,
                },
                *number,
                entry,
                rule.map(|(_, bullet)| *bullet),
                (
                    rule.is_some_and(|(part, _)| reach.subgroup != part.key),
                    "state, cluster or subgroup",
                ),
                rule.and_then(|(part, _)| part.why.get(number))
                    .map_or("", String::as_str),
            );
            let Some((part, _)) = rule else { continue };
            if let Some(script) = &entry.script {
                named
                    .entry(script.as_str())
                    .or_default()
                    .insert(part.name());
            }
            reach_lint(findings, id, *number, entry.state, &reach, facts, part);
        }
        for (number, entry) in &facts.principles {
            let Some((part, bullet)) = principles.get(number) else {
                findings.error(
                    "index_extra",
                    format!("{id}: rules.toml has [P{number}], which no principle bullet defines"),
                );
                continue;
            };
            for reason in principle_problems(entry, version) {
                findings.error(
                    "index_invalid",
                    format!("{id}: rules.toml [P{number}]: {reason}"),
                );
            }
            let state_matches = (entry.state == State::Retired) == bullet.retired;
            if !state_matches || entry.subgroup != part.key {
                findings.error(
                    "index_mismatch",
                    format!(
                        "{id}: rules.toml [P{number}] disagrees with its bullet on state or \
                        subgroup"
                    ),
                );
            }
            for target in &entry.refines {
                let live = principle::parse_id(target).is_some_and(|cp| {
                    self.principles
                        .as_ref()
                        .is_some_and(|principles| principles.is_live(cp))
                });
                if !live {
                    findings.error(
                        "refines_invalid",
                        format!(
                            "{id}: P{number} refines {target:?}, which is not a live canon \
                            principle"
                        ),
                    );
                }
            }
        }
        for script in scripts
            .iter()
            .filter(|script| !named.contains_key(script.as_str()))
        {
            findings.error(
                "script_unused",
                format!("{id}: {script} is named by no rule"),
            );
        }
        for (script, owners) in named.iter().filter(|(_, owners)| owners.len() > 1) {
            let owners: Vec<&str> = owners.iter().copied().collect();
            findings.error(
                "script_parts",
                format!(
                    "{id}: {script} is named by rules of {}; a script serves one part",
                    owners.join(" and ")
                ),
            );
        }
    }

    /// Warn on a standard or a subgroup with fewer live rules than
    /// `[canon.charter]` asks.
    fn sizes(&self, findings: &mut Findings<'_>, id: &str, parts: &[Part], total: usize) {
        let Some(charter) = self.canon.charter else {
            return;
        };
        let wide = |min: u32| usize::try_from(min).unwrap_or(usize::MAX);
        if let Some(min) = charter.standard_min.filter(|min| total < wide(*min)) {
            findings.warning(
                "standard_small",
                format!(
                    "{id}: {total} live rules, fewer than the {min} [canon.charter] asks of a \
                    standard"
                ),
            );
        }
        let Some(min) = charter.subgroup_min else {
            return;
        };
        for subgroup in parts
            .iter()
            .filter(|part| part.key.is_some() && !part.is_draft() && !part.is_retired())
        {
            let live = subgroup
                .rules
                .iter()
                .filter(|bullet| !bullet.retired)
                .count();
            if live < wide(min) {
                findings.warning(
                    "subgroup_small",
                    format!(
                        "{id}/{}: {live} live rules, fewer than the {min} [canon.charter] asks of a subgroup",
                        subgroup.name()
                    ),
                );
            }
        }
    }

    /// Lint one standard directory in format 2.
    pub(super) fn standard(&mut self, id: &str, directory: &str, report: &mut Report) -> Standard {
        let tree = self.tree;
        let rules_file = format!("STD-{}.md", &id[4..]);
        let mut findings = report.findings(id);
        let keys = part::subgroups(tree, directory);
        let (has_index, has_listing, scripts) =
            self.layout(&mut findings, directory, &rules_file, &keys);
        let text = |name: &str| {
            tree.text(&format!("{directory}/{name}"))
                .unwrap_or_default()
        };
        let main = text(&rules_file);
        let (fields, version) = lint_frontmatter(&mut findings, id, directory, &main);
        self.standard_fields(&mut findings, id, &main, &fields);
        let parts = part::parts(tree, directory, &rules_file);
        for subgroup in parts.iter().filter(|part| part.key.is_some()) {
            self.subgroup_fields(&mut findings, id, subgroup);
        }
        numbering(&mut findings, id, &main, &parts);
        coverage(&mut findings, id, &parts);
        lint_changelog(&mut findings, id, version, &text("CHANGELOG.md"));
        let facts = if has_index {
            match index::parse_facts(&text(index::FILE)) {
                Ok(facts) => {
                    self.facts_lint(&mut findings, id, &facts, &parts, version, &scripts);
                    Some(facts)
                }
                Err(reason) => {
                    findings.error("index_invalid", format!("{id}: rules.toml: {reason}"));
                    None
                }
            }
        } else {
            None
        };
        if let Some(facts) = facts.as_ref().filter(|_| has_listing) {
            let current = text(listing::FILE);
            match listing::generator(&current) {
                Some(listing::GENERATOR) => {
                    let fresh = listing::render(id, &parts, facts);
                    if let Some(difference) = listing::first_difference(&current, &fresh) {
                        findings.error(
                            "index_stale",
                            format!(
                                "{id}: INDEX.md differs from a fresh generation at {}; run an editorial 'canon amend --input <FILE>' on {id} (restating an existing field such as binds) to rewrite it",
                                difference.describe()
                            ),
                        );
                    }
                }
                // Another generator's copy is not compared: an older one was
                // valid when written, and a newer one is not this binary's to judge.
                Some(_) => {}
                None => {
                    let fresh = listing::render(id, &parts, facts);
                    let difference = listing::first_difference(&current, &fresh).map_or_else(
                        || "the text is unexpectedly identical".to_owned(),
                        |item| item.describe(),
                    );
                    findings.error(
                        "index_stale",
                        format!(
                            "{id}: INDEX.md does not open with the generator line canon writes; differs at {difference}; run an editorial 'canon amend --input <FILE>' on {id} (restating an existing field such as binds) to rewrite it"
                        ),
                    );
                }
            }
        }
        let live = |part: &Part| part.rules.iter().filter(|bullet| !bullet.retired).count();
        let total: usize = parts.iter().filter(|part| !part.is_draft()).map(live).sum();
        self.sizes(&mut findings, id, &parts, total);
        lint_budget(&mut findings, self.canon, id, total);
        if let Some(facts) = facts {
            self.facts.insert(id.to_owned(), facts);
        }
        Standard {
            id: id.to_owned(),
            directory: directory.to_owned(),
            version,
            title: fields
                .get("title")
                .cloned()
                .filter(|title| !title.is_empty()),
            live: total,
        }
    }
}

/// What a format 2 canon says about the standards an adopter may adopt:
/// each live standard's status, reach and latest change per part, each
/// retired standard's map, and where every retired id ends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// Each live standard by id.
    pub standards: BTreeMap<String, Summary>,
    /// Each retired standard by id.
    pub retired: BTreeMap<String, Gone>,
    /// Each reissued number with the last version its retired holder had.
    pub until: BTreeMap<String, u32>,
    /// Each retired id (`STD-nn §Rn`, `STD-nn §Pn`, `CP-n`, or
    /// `STD-nn@<until> §Rn`/`§Pn` for a reissued number) with the live
    /// ids it ends in after every hop; empty when nothing took it over.
    pub forward: BTreeMap<String, Vec<String>>,
    /// Locations outside the canon reached through each retired citation.
    pub relocated: BTreeMap<String, Vec<String>>,
}

impl View {
    /// The key under which `id` (optionally cited at `version`) and member
    /// `key` (such as `R1` or `P1`) appear in [`Self::forward`] and
    /// [`Self::relocated`]: `STD-nn@<until> §<key>` when `id` was reissued
    /// and `version <= until`, otherwise `STD-nn §<key>`.
    #[must_use]
    pub fn forward_key(&self, id: &str, version: Option<u32>, key: &str) -> String {
        match version.and_then(|cited| self.until.get(id).filter(|until| cited <= **until)) {
            Some(until) => format!("{id}@{until} §{key}"),
            None => format!("{id} §{key}"),
        }
    }
}

/// A retired standard in a [`View`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gone {
    /// The standard that took its rules, if one did.
    pub into: Option<String>,
    /// Each number it defined with the ids that took it over.
    pub rules: BTreeMap<String, Vec<String>>,
}

/// One live standard as an adopter's record is checked against it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Its `status`.
    pub status: Option<String>,
    /// Its `applies`; `None` concerns every repository.
    pub applies: Option<Vec<String>>,
    /// Each part, the common part first.
    pub parts: Vec<PartSummary>,
}

/// One part of a standard in a [`View`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartSummary {
    /// The subgroup's key; `None` for the common part.
    pub key: Option<String>,
    /// Its `status`.
    pub status: Option<String>,
    /// The highest version at which a rule or principle of the part was
    /// added, changed or retired.
    pub latest: u32,
}

/// The [`View`] of a format 2 canon: `canon` its declaration, `tree` the
/// files under its `path`. A standard whose `rules.toml` does not read has
/// no rules in it; `lint` reports why.
#[must_use]
pub fn view(canon: &Canon, tree: &Tree) -> View {
    let mut facts_by_id = BTreeMap::new();
    let mut standards = BTreeMap::new();
    let directories: BTreeSet<&str> = tree
        .files
        .keys()
        .filter_map(|path| path.split_once('/').map(|(directory, _)| directory))
        .collect();
    for directory in directories {
        let Some(id) = crate::format::standard_id(directory) else {
            continue;
        };
        let rules_file = format!("STD-{}.md", &id[4..]);
        let main = tree
            .text(&format!("{directory}/{rules_file}"))
            .unwrap_or_default();
        let fields = frontmatter::fields(&main);
        let facts = tree
            .text(&format!("{directory}/{}", index::FILE))
            .and_then(|text| index::parse_facts(&text).ok())
            .unwrap_or_default();
        let parts = part::parts(tree, directory, &rules_file)
            .into_iter()
            .map(|part| {
                let latest = latest(&facts, part.key.as_deref());
                PartSummary {
                    key: part.key,
                    status: part.status,
                    latest,
                }
            })
            .collect();
        standards.insert(
            id.clone(),
            Summary {
                status: fields
                    .get("status")
                    .filter(|status| !status.is_empty())
                    .cloned(),
                applies: frontmatter::items(&main, "applies"),
                parts,
            },
        );
        facts_by_id.insert(id, facts);
    }
    let principles = tree
        .text(principle::FILE)
        .map(|text| principle::parse(&text).0);
    let retired = canon
        .retired
        .iter()
        .filter(|entry| entry.until.is_none())
        .map(|entry| {
            let gone = Gone {
                into: entry.into.clone(),
                rules: entry.rules.clone().unwrap_or_default(),
            };
            (entry.id.clone(), gone)
        })
        .collect();
    let graph = edges(canon, &facts_by_id, principles.as_ref());
    let is_live = |node: &str| {
        if let Some(number) = principle::parse_id(node) {
            return principles
                .as_ref()
                .is_some_and(|principles| principles.is_live(number));
        }
        let Some((id, rest)) = node.split_once(" §") else {
            return false;
        };
        let Some(facts) = facts_by_id.get(id) else {
            return false;
        };
        if let Some(number) = rule::parse_rule_number(rest) {
            return facts
                .rules
                .get(&number)
                .is_some_and(|entry| entry.state == State::Live);
        }
        rule::parse_principle_number(rest).is_some_and(|number| {
            facts
                .principles
                .get(&number)
                .is_some_and(|entry| entry.state == State::Live)
        })
    };
    let mut locations = BTreeMap::new();
    for entry in &canon.retired {
        for (number, line) in &entry.relocated {
            locations.insert(format!("{} §{number}", gone_name(entry)), line);
        }
    }
    for (id, facts) in &facts_by_id {
        for (number, reach) in &facts.reach {
            if let Some(line) = &reach.relocated {
                locations.insert(format!("{id} §R{number}"), line);
            }
        }
    }
    let mut relocated = BTreeMap::new();
    let mut forward = BTreeMap::new();
    let mut retired_nodes: BTreeSet<String> = graph.keys().cloned().collect();
    for (id, facts) in &facts_by_id {
        for (number, entry) in &facts.rules {
            if entry.state == State::Retired {
                retired_nodes.insert(format!("{id} §R{number}"));
            }
        }
        for (number, entry) in &facts.principles {
            if entry.state == State::Retired {
                retired_nodes.insert(format!("{id} §P{number}"));
            }
        }
    }
    for node in retired_nodes.into_iter().filter(|node| !is_live(node)) {
        let mut ends = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut queue = vec![node.clone()];
        while let Some(next) = queue.pop() {
            if !seen.insert(next.clone()) {
                continue;
            }
            if next != node && is_live(&next) {
                ends.insert(next);
            } else if let Some(targets) = graph.get(&next) {
                queue.extend(targets.iter().map(|(target, _)| target.clone()));
            }
        }
        let lines: BTreeSet<_> = seen
            .iter()
            .filter_map(|id| locations.get(id).map(|line| (*line).clone()))
            .collect();
        if !lines.is_empty() {
            relocated.insert(node.clone(), lines.into_iter().collect());
        }
        forward.insert(node, ends.into_iter().collect());
    }
    let until = canon
        .retired
        .iter()
        .filter_map(|entry| Some((entry.id.clone(), entry.until?)))
        .collect();
    View {
        standards,
        retired,
        until,
        forward,
        relocated,
    }
}

/// The highest version at which a rule or principle of the part `key` was
/// added, changed or retired.
fn latest(facts: &Facts, key: Option<&str>) -> u32 {
    let stamps = |added: &Stamp, changed: Option<u32>, retired: Option<u32>| {
        let added = added.version().unwrap_or(0);
        added.max(changed.unwrap_or(0)).max(retired.unwrap_or(0))
    };
    let rules = facts
        .rules
        .iter()
        .filter(|(number, _)| {
            facts
                .reach
                .get(number)
                .and_then(|reach| reach.subgroup.as_deref())
                == key
        })
        .map(|(_, entry)| {
            stamps(
                &entry.added,
                entry.changed.as_ref().map(|dated| dated.version),
                entry.retired.as_ref().map(|dated| dated.version),
            )
        });
    let principles = facts
        .principles
        .values()
        .filter(|entry| entry.subgroup.as_deref() == key)
        .map(|entry| {
            stamps(
                &entry.added,
                entry.changed.as_ref().map(|dated| dated.version),
                entry.retired.as_ref().map(|dated| dated.version),
            )
        });
    rules.chain(principles).max().unwrap_or(0)
}

/// What is wrong with `[canon.renumbering]` and the `until` of each
/// retired entry: a date or an id the format does not read, two standards
/// given one number, and an `until` on a number no standard was given.
fn renumbering_problems(canon: &Canon) -> Vec<String> {
    let mut problems = Vec::new();
    let mut given: BTreeSet<&str> = BTreeSet::new();
    if let Some(renumbering) = &canon.renumbering {
        if !date::is_date(&renumbering.date) {
            problems.push(format!(
                "canon.toml: [canon.renumbering] date {:?} is not YYYY-MM-DD",
                renumbering.date
            ));
        }
        for (old, new) in &renumbering.map {
            if !adopt::is_standard_id(old) || !adopt::is_standard_id(new) || old == new {
                problems.push(format!(
                    "canon.toml: [canon.renumbering] map {old:?} = {new:?} does not move one standard id to another"
                ));
            }
            if !given.insert(new.as_str()) {
                problems.push(format!(
                    "canon.toml: [canon.renumbering] map gives {new} to two standards"
                ));
            }
        }
    }
    for entry in canon.retired.iter().filter(|entry| entry.until.is_some()) {
        if !given.contains(entry.id.as_str()) {
            problems.push(format!(
                "canon.toml: retired {} has until, but [canon.renumbering] gives its number to no standard",
                entry.id
            ));
        }
    }
    problems
}

/// The name a retired standard's ids go by: `STD-nn`, or `STD-nn@<until>`
/// once the renumbering gave its number to another standard, so the two
/// are told apart.
fn gone_name(entry: &Retired) -> String {
    match entry.until {
        Some(until) => format!("{}@{until}", entry.id),
        None => entry.id.clone(),
    }
}

/// Rewrite a versioned target `STD-nn@v §Rn` or `STD-nn@v §Pn` whose version
/// lies at or below a reissued retired standard's `until` to that retired
/// holder's canonical node `STD-nn@<until> §Rn`/`§Pn`.
fn normalize_target(canon: &Canon, target: &str) -> String {
    let Some((standard, rest)) = target.split_once(" §") else {
        return target.to_owned();
    };
    let is_member =
        rule::parse_rule_number(rest).is_some() || rule::parse_principle_number(rest).is_some();
    if !is_member {
        return target.to_owned();
    }
    let Some((id, version)) = standard.split_once('@') else {
        return target.to_owned();
    };
    if !adopt::is_standard_id(id) {
        return target.to_owned();
    }
    let Some(version) = frontmatter::positive(version) else {
        return target.to_owned();
    };
    let Some(until) = canon
        .retired_for(id, Some(version))
        .and_then(|entry| entry.until)
    else {
        return target.to_owned();
    };
    format!("{id}@{until} §{rest}")
}

/// Every forwarding edge of the canon, by the id it leaves: `merged_into`
/// (flagged `true`), `moved_to`, a retired standard's `rules` map and a
/// retired canon principle's `Replaced by`.
fn edges(
    canon: &Canon,
    facts: &BTreeMap<String, Facts>,
    principles: Option<&Principles>,
) -> BTreeMap<String, Vec<(String, bool)>> {
    let mut graph: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    for (id, facts) in facts {
        for (number, entry) in &facts.rules {
            let from = format!("{id} §R{number}");
            if let Some(target) = entry
                .merged_into
                .as_deref()
                .and_then(rule::parse_rule_number)
            {
                graph
                    .entry(from.clone())
                    .or_default()
                    .push((format!("{id} §R{target}"), true));
            }
            if let Some(reach) = facts.reach.get(number) {
                for target in &reach.moved_to {
                    graph
                        .entry(from.clone())
                        .or_default()
                        .push((normalize_target(canon, target), false));
                }
            }
        }
    }
    for entry in &canon.retired {
        for (key, targets) in entry.rules.iter().flatten() {
            let from = format!("{} §{key}", gone_name(entry));
            graph.entry(from.clone()).or_default();
            for target in targets {
                graph
                    .entry(from.clone())
                    .or_default()
                    .push((normalize_target(canon, target), false));
            }
        }
    }
    for retired in principles.iter().flat_map(|principles| &principles.retired) {
        graph.entry(format!("CP-{}", retired.number)).or_default();
        for target in &retired.replaced_by {
            graph
                .entry(format!("CP-{}", retired.number))
                .or_default()
                .push((format!("CP-{target}"), false));
        }
    }
    graph
}

/// Each strongly connected component of `graph` that holds an edge other
/// than `merged_into` (a loop of merges alone is left to per-member
/// `merge_invalid` diagnosis in `lint_rule_entry`: a member with no rule
/// bullet is skipped there as `index_extra` and not merge-checked, a live
/// member with a bullet draws `merge_invalid`, and a retired member draws
/// `merge_invalid` only when its `merge_chain` does not stop at a live
/// entry — so a retired member whose chain stops at a live entry draws
/// none even with a bullet, and a merge-only loop draws no
/// `merge_invalid` at all if every live member lacks a bullet and every
/// retired member's chain stops at a live entry, or if all members lack
/// bullets), reported as one simple cycle rotated to its least id.
///
/// Uses iterative Tarjan's SCC with an explicit heap stack: native
/// call-stack depth stays bounded however deep a forwarding chain runs,
/// and the SCC walk examines each edge once instead of enumerating paths,
/// so a diamond DAG with exponentially many paths costs one visit per
/// vertex and edge. `BTreeMap` lookups during the walk and sorting each
/// component's members add logarithmic factors on top of that walk.
fn cycles(graph: &BTreeMap<String, Vec<(String, bool)>>) -> Vec<Vec<String>> {
    let nodes: Vec<&str> = graph.keys().map(String::as_str).collect();
    let node_ids: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(position, node)| (*node, position))
        .collect();
    let (components, component_of) = strongly_connected(graph, &nodes, &node_ids);
    let mut found: BTreeSet<Vec<String>> = BTreeSet::new();
    for (component_id, mut members) in components.into_iter().enumerate() {
        members.sort_unstable();
        let Some((source, target)) = first_non_merge_edge(
            graph,
            &nodes,
            &node_ids,
            &component_of,
            component_id,
            &members,
        ) else {
            continue;
        };
        let mut ids: Vec<String> = if source == target {
            vec![nodes[source].to_owned()]
        } else {
            shortest_path(graph, &nodes, &node_ids, &component_of, target, source)
                .into_iter()
                .map(|member| nodes[member].to_owned())
                .collect()
        };
        let least = ids
            .iter()
            .enumerate()
            .min_by(|left, right| left.1.cmp(right.1))
            .map_or(0, |(position, _)| position);
        ids.rotate_left(least);
        found.insert(ids);
    }
    found.into_iter().collect()
}

/// Partition the keyed nodes of `graph` into strongly connected components
/// using iterative Tarjan's algorithm.
fn strongly_connected(
    graph: &BTreeMap<String, Vec<(String, bool)>>,
    nodes: &[&str],
    node_ids: &BTreeMap<&str, usize>,
) -> (Vec<Vec<usize>>, Vec<usize>) {
    let count = nodes.len();
    let mut visit_order = vec![None; count];
    let mut lowlink = vec![0usize; count];
    let mut on_stack = vec![false; count];
    let mut tarjan_stack = Vec::new();
    let mut call_stack: Vec<(usize, usize)> = Vec::new();
    let mut next_order = 0usize;
    let mut components: Vec<Vec<usize>> = Vec::new();
    let mut component_of = vec![0usize; count];

    for root in 0..count {
        if visit_order[root].is_some() {
            continue;
        }
        visit_order[root] = Some(next_order);
        lowlink[root] = next_order;
        next_order += 1;
        tarjan_stack.push(root);
        on_stack[root] = true;
        call_stack.push((root, 0));

        while let Some((current, edge_pos)) = call_stack.last_mut() {
            let current_id = *current;
            let outgoing = graph.get(nodes[current_id]).map_or(&[][..], Vec::as_slice);
            if *edge_pos < outgoing.len() {
                let (target, _) = &outgoing[*edge_pos];
                *edge_pos += 1;
                let Some(&next) = node_ids.get(target.as_str()) else {
                    continue;
                };
                if let Some(target_order) = visit_order[next] {
                    if on_stack[next] {
                        lowlink[current_id] = lowlink[current_id].min(target_order);
                    }
                } else {
                    visit_order[next] = Some(next_order);
                    lowlink[next] = next_order;
                    next_order += 1;
                    tarjan_stack.push(next);
                    on_stack[next] = true;
                    call_stack.push((next, 0));
                }
                continue;
            }
            call_stack.pop();
            if let Some(&(parent, _)) = call_stack.last() {
                lowlink[parent] = lowlink[parent].min(lowlink[current_id]);
            }
            if Some(lowlink[current_id]) == visit_order[current_id] {
                let component_id = components.len();
                let mut members = Vec::new();
                while let Some(member) = tarjan_stack.pop() {
                    on_stack[member] = false;
                    component_of[member] = component_id;
                    members.push(member);
                    if member == current_id {
                        break;
                    }
                }
                components.push(members);
            }
        }
    }
    (components, component_of)
}

/// The first non-merge edge `(source, target)` staying within `component_id`.
fn first_non_merge_edge(
    graph: &BTreeMap<String, Vec<(String, bool)>>,
    nodes: &[&str],
    node_ids: &BTreeMap<&str, usize>,
    component_of: &[usize],
    component_id: usize,
    members: &[usize],
) -> Option<(usize, usize)> {
    for &source in members {
        let Some(outgoing) = graph.get(nodes[source]) else {
            continue;
        };
        let mut best: Option<usize> = None;
        for (target, merge) in outgoing {
            if *merge {
                continue;
            }
            let Some(&next) = node_ids.get(target.as_str()) else {
                continue;
            };
            if component_of[next] == component_id {
                best = Some(best.map_or(next, |current| current.min(next)));
            }
        }
        if let Some(target) = best {
            return Some((source, target));
        }
    }
    None
}

/// Shortest directed path from `from` to `to` within `from`'s component.
fn shortest_path(
    graph: &BTreeMap<String, Vec<(String, bool)>>,
    nodes: &[&str],
    node_ids: &BTreeMap<&str, usize>,
    component_of: &[usize],
    from: usize,
    to: usize,
) -> Vec<usize> {
    let component_id = component_of[from];
    let mut parent = BTreeMap::new();
    let mut queue = VecDeque::from([from]);
    parent.insert(from, from);
    while let Some(current) = queue.pop_front() {
        if current == to {
            break;
        }
        let Some(outgoing) = graph.get(nodes[current]) else {
            continue;
        };
        for (target, _) in outgoing {
            let Some(&next) = node_ids.get(target.as_str()) else {
                continue;
            };
            if component_of[next] != component_id || parent.contains_key(&next) {
                continue;
            }
            parent.insert(next, current);
            queue.push_back(next);
        }
    }
    let mut path = vec![to];
    let mut cursor = to;
    while cursor != from {
        let Some(&prev) = parent.get(&cursor) else {
            break;
        };
        path.push(prev);
        cursor = prev;
    }
    path.reverse();
    path
}

/// Read and lint `vocabulary.toml`; an empty vocabulary when it is missing
/// or does not read.
fn read_vocabulary(tree: &Tree, report: &mut Report) -> Vocabulary {
    let mut findings = report.findings(vocabulary::FILE);
    let Some(file) = tree.files.get(vocabulary::FILE) else {
        findings.error(
            "layout_missing",
            format!(
                "the canon root has no {}; format 2 declares its keys there",
                vocabulary::FILE
            ),
        );
        return Vocabulary::default();
    };
    let text = match std::str::from_utf8(&file.bytes) {
        Ok(text) if file.kind != FileKind::Other => text,
        Ok(_) => {
            findings.error(
                "vocabulary_invalid",
                format!("{}: is not a regular file", vocabulary::FILE),
            );
            return Vocabulary::default();
        }
        Err(err) => {
            findings.error(
                "vocabulary_invalid",
                format!(
                    "{}: is not valid UTF-8 (invalid byte at offset {})",
                    vocabulary::FILE,
                    err.valid_up_to()
                ),
            );
            return Vocabulary::default();
        }
    };
    let (vocabulary, problems) = vocabulary::parse(text);
    for problem in problems {
        findings.error("vocabulary_invalid", problem);
    }
    vocabulary
}

/// Read and lint `principles/`, when the canon has it.
fn read_principles(tree: &Tree, report: &mut Report) -> Option<Principles> {
    let prefix = format!("{}/", principle::DIRECTORY);
    let entries: Vec<(&str, FileKind)> = tree
        .files
        .iter()
        .filter_map(|(path, file)| path.strip_prefix(&prefix).map(|rel| (rel, file.kind)))
        .collect();
    if entries.is_empty() {
        return None;
    }
    let mut findings = report.findings(PRINCIPLES);
    for &(entry, kind) in &entries {
        if kind == FileKind::Other {
            let path = format!("{prefix}{entry}");
            if path == principle::FILE {
                findings.error(
                    "principles_invalid",
                    format!("{path}: is not a regular file"),
                );
            } else {
                findings.error("layout_extra", format!("{path} is not a regular file"));
            }
        } else if !principle::FILES.contains(&entry) {
            findings.error(
                "layout_extra",
                format!(
                    "{prefix}{entry}: principles/ holds principles.md, CHANGELOG.md and why.md"
                ),
            );
        }
    }
    let Some(file) = tree.files.get(principle::FILE) else {
        findings.error(
            "principles_invalid",
            format!("{}: is missing", principle::FILE),
        );
        return None;
    };
    if file.kind == FileKind::Other {
        return None;
    }
    let text = String::from_utf8_lossy(&file.bytes);
    let (principles, problems) = principle::parse(&text);
    for problem in problems {
        findings.error("principles_invalid", problem);
    }
    match tree.files.get(principle::CHANGELOG) {
        None => findings.error(
            "layout_missing",
            format!("{} is missing", principle::CHANGELOG),
        ),
        Some(file) if file.kind == FileKind::Other => {}
        Some(file) => {
            let changelog = String::from_utf8_lossy(&file.bytes);
            if let Some(version) = principles
                .version
                .filter(|version| !principle::changelog_has(*version, &changelog))
            {
                findings.error(
                    "changelog_missing",
                    format!(
                        "principles: version {version} has no entry in {}",
                        principle::CHANGELOG
                    ),
                );
            }
        }
    }
    Some(principles)
}

/// Check that each rule and principle number is defined once, in one file,
/// with no gap over every part of the standard.
fn numbering(findings: &mut Findings<'_>, id: &str, main: &str, parts: &[Part]) {
    for series in [GapSeries::Rule, GapSeries::Principle] {
        let letter = series.marker();
        let mut places: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
        for part in parts {
            let bullets = if series == GapSeries::Rule {
                &part.rules
            } else {
                &part.principles
            };
            for bullet in bullets {
                places
                    .entry(bullet.number)
                    .or_default()
                    .push(part.file.as_str());
            }
        }
        for (number, files) in &places {
            let distinct: BTreeSet<&str> = files.iter().copied().collect();
            if distinct.len() > 1 {
                let files: Vec<&str> = distinct.into_iter().collect();
                findings.error(
                    "rule_two_places",
                    format!(
                        "{id}: {letter}{number} is defined in {}; a number lives in one file",
                        files.join(" and ")
                    ),
                );
            } else if files.len() > 1 {
                findings.error(
                    "rule_reused",
                    format!("{id}: {letter}{number} is defined more than once"),
                );
            }
        }
        let seen: BTreeSet<u32> = places.keys().copied().collect();
        if !seen.is_empty() {
            lint_rule_gaps(findings, id, series, &seen);
        } else if series == GapSeries::Rule && !main.is_empty() {
            findings.error(
                "rules_missing",
                format!("{id}: no ## Rules section of its parts defines a rule"),
            );
        }
    }
}

/// Check that every rule has its entries in its own part's `why.md` and
/// `checks.md`.
fn coverage(findings: &mut Findings<'_>, id: &str, parts: &[Part]) {
    for part in parts {
        let prefix = part
            .key
            .as_ref()
            .map_or_else(String::new, |key| format!("{key}/"));
        for bullet in &part.rules {
            let number = bullet.number;
            if !part.why.contains_key(&number) {
                findings.error(
                    "why_missing",
                    format!("{id}: R{number} has no entry in {prefix}why.md"),
                );
            }
            if !part.checks.contains(&number) {
                findings.error(
                    "check_missing",
                    format!("{id}: R{number} has no row in {prefix}checks.md"),
                );
            }
        }
    }
}

/// Check one rule's format 2 keys.
fn reach_lint(
    findings: &mut Findings<'_>,
    id: &str,
    number: u32,
    state: State,
    reach: &index::Reach,
    facts: &Facts,
    part: &Part,
) {
    if !reach.realizes.is_empty() && part.key.is_none() {
        findings.error(
            "realizes_invalid",
            format!("{id}: R{number} is a common rule, so it realizes nothing"),
        );
    } else {
        for target in &reach.realizes {
            let found = rule::parse_rule_number(target).and_then(|realized| {
                let entry = facts.rules.get(&realized)?;
                let common = facts
                    .reach
                    .get(&realized)
                    .is_none_or(|reach| reach.subgroup.is_none());
                (entry.state == State::Live && common).then_some(entry)
            });
            let Some(realized) = found else {
                findings.error(
                    "realizes_invalid",
                    format!(
                        "{id}: R{number} realizes {target:?}, which is not a live common rule \
                        of {id}"
                    ),
                );
                continue;
            };
            let own = facts.rules.get(&number).map_or(0, |entry| {
                let added = entry.added.version().unwrap_or(0);
                added.max(entry.changed.as_ref().map_or(0, |dated| dated.version))
            });
            if let Some(changed) = realized
                .changed
                .as_ref()
                .filter(|changed| changed.version > own)
            {
                findings.note(
                    "realizes_stale",
                    format!(
                        "{id}: R{number} realizes {target}, which changed in v{} after R{number} last did",
                        changed.version
                    ),
                );
            }
        }
    }
    if state == State::Live && !reach.moved_to.is_empty() {
        findings.error(
            "forward_invalid",
            format!("{id}: R{number} is live, so it moved nowhere"),
        );
    }
    let retired_only = [("relocated", reach.relocated.is_some())];
    let live_only = [
        ("moved_from", !reach.moved_from.is_empty()),
        ("split_from", !reach.split_from.is_empty()),
    ];
    for (key, _) in retired_only
        .iter()
        .filter(|(_, set)| *set && state == State::Live)
    {
        findings.error(
            "index_invalid",
            format!("{id}: rules.toml [R{number}]: {key} is only for a retired rule"),
        );
    }
    for (key, _) in live_only
        .iter()
        .filter(|(_, set)| *set && state == State::Retired)
    {
        findings.error(
            "index_invalid",
            format!("{id}: rules.toml [R{number}]: {key} is only for a live rule"),
        );
    }
    for source in &reach.moved_from {
        if adopt::parse_citation(source).is_none() {
            findings.error(
                "index_invalid",
                format!("{id}: rules.toml [R{number}]: moved_from {source:?} is not STD-nn §Rn"),
            );
        }
    }
    for source in &reach.split_from {
        let live = rule::parse_rule_number(source).is_some_and(|split| {
            split != number
                && facts
                    .rules
                    .get(&split)
                    .is_some_and(|entry| entry.state == State::Live)
        });
        if !live {
            findings.error(
                "index_invalid",
                format!(
                    "{id}: rules.toml [R{number}]: split_from {source:?} is not another live \
                    rule of {id}"
                ),
            );
        }
    }
}

/// What is wrong with one principle's table on its own.
fn principle_problems(entry: &PrincipleEntry, version: Option<u32>) -> Vec<String> {
    stamp_problems(
        &entry.added,
        entry.changed.as_ref(),
        entry.retired.as_ref(),
        entry.state,
        version,
        "principle",
    )
}
