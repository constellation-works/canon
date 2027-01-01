//! The change `amend` is asked to write, as its input file spells it
//! (docs/reference.md), and the checks of its shape made before anything is
//! read.

use serde::Deserialize;
use std::collections::BTreeMap;

use super::Error;
use crate::format::index::{Check, Origin};
use crate::format::principle;
use crate::format::rule;
use crate::format::vocabulary;
use crate::worktree::Worktree;

/// The part name `place` takes for the common part.
pub(super) const COMMON: &str = "common";

/// What a change does to a standard.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    /// A new standard from `_template/`, at version 1.
    Create,
    /// A new rule.
    Add,
    /// New text for a rule.
    Change,
    /// A rule retired in place.
    Retire,
    /// One rule takes new text; the rules it absorbs are retired into it.
    Merge,
    /// Wording, `binds` or an example; the version stays.
    Editorial,
    /// Format 2: a format 1 standard split into parts along its own
    /// *Applies to*.
    Convert,
    /// Format 2: a rule moved between the common part and a subgroup, or
    /// between clusters.
    Place,
    /// Format 2: a rule retired here and added to another standard.
    Transfer,
    /// Format 2: a rule split in two inside its standard.
    Split,
    /// Format 2: a subgroup created, deprecated or retired.
    Subgroup,
    /// Format 2: a standard or a subgroup moved forward in its status.
    Status,
    /// Format 2: a canon principle added, reworded, moved or retired.
    Principle,
    /// Format 2: the one renumbering of standards.
    Renumber,
    /// Format 2: a standard retired, with where each of its rules went.
    #[serde(rename = "retire-standard")]
    RetireStandard,
}

impl Op {
    /// Whether the op bumps the version.
    #[must_use]
    pub fn normative(self) -> bool {
        matches!(self, Self::Add | Self::Change | Self::Retire | Self::Merge)
    }

    /// Whether the op is one format 2 adds: it needs a format 2 canon and
    /// has a flow of its own.
    #[must_use]
    pub fn structural(self) -> bool {
        match self {
            Self::Create
            | Self::Add
            | Self::Change
            | Self::Retire
            | Self::Merge
            | Self::Editorial => false,
            Self::Convert
            | Self::Place
            | Self::Transfer
            | Self::Split
            | Self::Subgroup
            | Self::Status
            | Self::Principle
            | Self::Renumber
            | Self::RetireStandard => true,
        }
    }

    /// The op's name, as the input spells it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Add => "add",
            Self::Change => "change",
            Self::Retire => "retire",
            Self::Merge => "merge",
            Self::Editorial => "editorial",
            Self::Convert => "convert",
            Self::Place => "place",
            Self::Transfer => "transfer",
            Self::Split => "split",
            Self::Subgroup => "subgroup",
            Self::Status => "status",
            Self::Principle => "principle",
            Self::Renumber => "renumber",
            Self::RetireStandard => "retire-standard",
        }
    }
}

/// One change to one standard.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// What it does.
    pub op: Option<Op>,
    /// `STD-nn`; for `create`, the id to take instead of the next free one.
    pub standard: Option<String>,
    /// The version at `HEAD` the change was prepared against; `0` for a
    /// standard not committed yet. `create` takes none.
    pub expect_version: Option<u32>,
    /// `Rn`: the rule changed, or for `add` the number to take; for
    /// `merge`, the rule that survives.
    pub rule: Option<String>,
    /// `merge`: the rules retired into `rule`, each `Rn`.
    pub absorbs: Option<Vec<String>>,
    /// `add`: the `###` cluster the rule goes under.
    pub cluster: Option<String>,
    /// The rule's words, without its `- **Rn.**` lead.
    pub text: Option<String>,
    /// Its reason, for `why.md`.
    pub why: Option<String>,
    /// Its `checks.md` gate cell: the gate, or `review-only`.
    pub check: Option<String>,
    /// What enforces it, for `rules.toml`.
    pub kind: Option<Check>,
    /// A portable rule's script, `checks/<name>.sh` or `checks/<name>.py`.
    pub script: Option<String>,
    /// A local gate covers only part of the rule.
    pub partial: Option<bool>,
    /// Why the rule exists.
    pub origin: Option<Origin>,
    /// The records behind its origin, cited in its reason.
    pub refs: Option<Vec<String>>,
    /// A pointer for `exemplars.md`.
    pub exemplar: Option<String>,
    /// `editorial` and `create`: the frontmatter `binds`.
    pub binds: Option<Binds>,
    /// The changelog entry's text.
    pub changelog: Option<String>,
    /// Where the owner asked for the change, written into the changelog
    /// entry.
    pub source: Option<String>,
    /// `create`: the directory's slug, `STD-nn-<slug>`.
    pub slug: Option<String>,
    /// `create`: the title, `<name> — <scope>`.
    pub title: Option<String>,
    /// `create`: the one-line summary.
    pub summary: Option<String>,
    /// `create`: a paragraph before the standard's opening one.
    pub intro: Option<String>,
    /// `create`: the `Applies to` items.
    pub applies_to: Option<Vec<String>>,
    /// `create`: frontmatter tags after `standard`.
    pub tags: Option<Vec<String>>,
    /// `create`: frontmatter `related`.
    pub related: Option<Vec<String>>,
    /// `create`: the rules, in the order given; grouped by cluster in the
    /// order each cluster first appears.
    pub rules: Option<Vec<NewRule>>,
    /// `create`: the standard to copy from another canon, instead of
    /// `rules`.
    pub from: Option<Seed>,
    /// Format 2: the subgroup's profile key; `common` names the common
    /// part where a part is chosen (`place`).
    pub subgroup: Option<String>,
    /// Format 2, a subgroup rule: the common rules it enforces, each `Rn`.
    pub realizes: Option<Vec<String>>,
    /// Format 2: where the rule goes: for `transfer` the standard that
    /// takes it, `STD-nn`; for `retire` the canon principle it gives way
    /// to, `CP-n`.
    pub to: Option<String>,
    /// Format 2: the status to take (`status`, `convert`, and a new
    /// `subgroup`).
    pub status: Option<String>,
    /// Format 2, `status`: the standard that replaces a deprecated one.
    pub successor: Option<String>,
    /// Format 2, `convert`: the question a reviewer asks of a change.
    pub concern: Option<String>,
    /// Format 2: what a `subgroup` or a `principle` change does.
    pub action: Option<String>,
    /// Format 2: a standard's own principle, `Pn` (`next` on `add`), or a
    /// canon principle, `CP-n`.
    pub principle: Option<String>,
    /// Format 2, a standard's own principle: the canon principles it
    /// applies, each `CP-n`.
    pub refines: Option<Vec<String>>,
    /// Format 2, `principle`: the canon principle the new or moved one
    /// goes before; the last place when absent.
    pub before: Option<String>,
    /// Format 2, `principle` retiring one: the principles that took it
    /// over, each `CP-n`.
    pub replaced_by: Option<Vec<String>>,
    /// Format 2, `retire-standard`: every rule and principle number the
    /// standard ever defined, with the ids that took it over.
    pub successors: Option<BTreeMap<String, Vec<String>>>,
    /// Format 2, `retire-standard`: for a number, where its text went
    /// outside the canon.
    pub relocated: Option<BTreeMap<String, String>>,
    /// Format 2, `retire-standard`: the one standard that took its rules.
    pub into: Option<String>,
    /// Format 2, `renumber`: each old standard id with its new one.
    pub map: Option<BTreeMap<String, String>>,
    /// Format 2, `renumber`: the last version a retired standard held, for
    /// a number given out again whose last text is not under `retired/`.
    pub until: Option<BTreeMap<String, u32>>,
    /// Format 2, `renumber`: the directory holding the adopters' clones,
    /// one per name, relative to the canon's root unless absolute.
    pub clones: Option<String>,
}

impl Change {
    /// The op, refused as `invalid_input` when absent.
    pub(super) fn op(&self) -> Result<Op, Error> {
        self.op.ok_or_else(|| invalid("op is required"))
    }

    /// The citations a reason and the changelog entry carry: the rule's
    /// `refs`.
    pub(super) fn refs(&self) -> Vec<String> {
        self.refs.clone().unwrap_or_default()
    }

    /// The changelog text with its citations and its source.
    pub(super) fn changelog_text(&self, cites: &[String]) -> String {
        let text = super::text::cite(self.changelog.as_deref().unwrap_or_default(), cites);
        match &self.source {
            Some(source) => with_source(&text, source),
            None => text,
        }
    }

    /// Check what a format 1 op needs, before anything is read. The ops
    /// format 2 adds, and a standard's own principle, are checked by
    /// `shape`, which calls this for the rest.
    pub(super) fn check_shape(&self, op: Op) -> Result<(), Error> {
        if op == Op::Create {
            self.check_classic()?;
            return self.check_create();
        }
        self.check_classic()?;
        if op == Op::Editorial && (self.kind.is_some() || self.script.is_some()) {
            return Err(invalid(
                "editorial cannot change kind or script without a version bump; use op change for a versioned amend",
            ));
        }
        self.check_reach(op)?;
        let create_only = [
            ("slug", self.slug.is_some()),
            ("title", self.title.is_some()),
            ("summary", self.summary.is_some()),
            ("intro", self.intro.is_some()),
            ("applies_to", self.applies_to.is_some()),
            ("tags", self.tags.is_some()),
            ("related", self.related.is_some()),
            ("rules", self.rules.is_some()),
            ("from", self.from.is_some()),
        ];
        if let Some((key, _)) = create_only.iter().find(|(_, given)| *given) {
            return Err(invalid(&format!("{key} applies to create only")));
        }
        if op != Op::Editorial && self.binds.is_some() {
            return Err(invalid(
                "binds is editorial metadata and applies to editorial or create only; use op editorial",
            ));
        }
        if let Some(binds) = &self.binds {
            binds.check()?;
        }
        let rule_field = self.text.is_some()
            || self.why.is_some()
            || self.check.is_some()
            || self.exemplar.is_some()
            || self.facts_given();
        let mut missing = Vec::new();
        if self.standard.as_deref().is_none_or(str::is_empty) {
            missing.push("standard");
        }
        if self.expect_version.is_none() {
            missing.push("expect_version");
        }
        let gives_way = op == Op::Retire && self.to.is_some();
        if op.normative() && !gives_way && self.text.as_deref().is_none_or(str::is_empty) {
            missing.push("text");
        }
        if self.changelog.as_deref().is_none_or(str::is_empty) {
            missing.push("changelog");
        }
        if op == Op::Merge && self.absorbs.is_none() {
            missing.push("absorbs");
        }
        if op != Op::Add
            && (op != Op::Editorial || rule_field)
            && self.rule.as_deref().is_none_or(str::is_empty)
        {
            missing.push("rule");
        }
        if !missing.is_empty() {
            return Err(invalid(&format!(
                "{} needs {}",
                op.name(),
                missing.join(", ")
            )));
        }
        if op == Op::Add {
            self.check_new_rule()?;
        }
        if op == Op::Editorial && !rule_field && self.binds.is_none() {
            return Err(invalid(
                "editorial needs at least one of binds, text, why, check, exemplar or a rules.toml fact to change",
            ));
        }
        if op != Op::Merge && self.absorbs.is_some() {
            return Err(invalid("absorbs applies to merge only"));
        }
        if op != Op::Add && self.cluster.is_some() {
            return Err(invalid(
                "cluster applies to add only; a rule keeps its cluster",
            ));
        }
        if op == Op::Retire && self.facts_given() {
            return Err(invalid(
                "retire takes no kind, script, partial, origin or refs; a retired rule keeps its facts",
            ));
        }
        if let Some(rule) = &self.rule
            && rule::parse_rule_number(rule).is_none()
        {
            return Err(invalid(&format!("rule {rule:?} is not a rule such as R12")));
        }
        for (key, value) in [
            ("text", &self.text),
            ("why", &self.why),
            ("changelog", &self.changelog),
            ("check", &self.check),
            ("source", &self.source),
            ("script", &self.script),
        ] {
            one_line(key, value.as_deref(), false)?;
        }
        one_line("exemplar", self.exemplar.as_deref(), true)?;
        for reference in self.refs.iter().flatten() {
            one_line("refs entry", Some(reference), false)?;
        }
        for absorbed in self.absorbs.iter().flatten() {
            one_line("absorbs entry", Some(absorbed), false)?;
        }
        if self.text.as_deref().is_some_and(has_lead) {
            return Err(invalid(
                "text is the rule's words only; the tool writes the `- **Rn.**` lead",
            ));
        }
        Ok(())
    }

    /// Refuse a field only a format 2 structural op takes on an op that
    /// never reads it.
    pub(super) fn check_classic(&self) -> Result<(), Error> {
        let structural = [
            ("status", self.status.is_some()),
            ("successor", self.successor.is_some()),
            ("concern", self.concern.is_some()),
            ("action", self.action.is_some()),
            ("before", self.before.is_some()),
            ("replaced_by", self.replaced_by.is_some()),
            ("successors", self.successors.is_some()),
            ("relocated", self.relocated.is_some()),
            ("into", self.into.is_some()),
            ("map", self.map.is_some()),
            ("until", self.until.is_some()),
            ("clones", self.clones.is_some()),
        ];
        match structural.iter().find(|(_, given)| *given) {
            Some((key, _)) => Err(invalid(&format!(
                "{key} does not apply to this op; docs/reference/amend.md lists each op's fields"
            ))),
            None => Ok(()),
        }
    }

    /// Whether a `rules.toml` fact is given: kind, script, partial, origin
    /// or refs.
    pub(super) fn facts_given(&self) -> bool {
        self.kind.is_some()
            || self.script.is_some()
            || self.partial.is_some()
            || self.origin.is_some()
            || self.refs.is_some()
    }

    /// Check the format 2 fields a rule op takes: `subgroup` and `realizes`
    /// on `add`, `to` (a canon principle) on `retire`.
    fn check_reach(&self, op: Op) -> Result<(), Error> {
        if op != Op::Add && (self.subgroup.is_some() || self.realizes.is_some()) {
            return Err(invalid(
                "subgroup and realizes apply to add; op place moves a rule to another part",
            ));
        }
        if self.refines.is_some() {
            return Err(invalid(
                "refines applies to a standard's own principle; name it with principle",
            ));
        }
        if let Some(key) = &self.subgroup
            && (!vocabulary::is_key(key) || key == COMMON)
        {
            return Err(invalid(&format!(
                "subgroup {key:?} is not a profile key such as rust; omit it for the common part"
            )));
        }
        for target in self.realizes.iter().flatten() {
            if rule::parse_rule_number(target).is_none() {
                return Err(invalid(&format!(
                    "realizes entry {target:?} is not a rule of the standard such as R3"
                )));
            }
        }
        match &self.to {
            Some(_) if op != Op::Retire => Err(invalid(
                "to applies to retire (the canon principle the rule gives way to) and to transfer",
            )),
            Some(to) if principle::parse_id(to).is_none() => Err(invalid(&format!(
                "to {to:?} is not a canon principle such as CP-3; op transfer moves a rule to another standard"
            ))),
            Some(_) | None => Ok(()),
        }
    }

    /// What a new rule needs: an origin, a check kind, a reason and a gate.
    fn check_new_rule(&self) -> Result<(), Error> {
        new_rule_facts(
            "add",
            self.origin,
            self.kind,
            self.why.as_deref(),
            self.check.as_deref(),
        )
    }

    /// What `create` needs.
    fn check_create(&self) -> Result<(), Error> {
        if self.expect_version.is_some_and(|version| version != 0) {
            return Err(invalid(
                "create takes no expect_version (or 0); a new standard starts at version 1",
            ));
        }
        let single = [
            ("rule", self.rule.is_some()),
            ("absorbs", self.absorbs.is_some()),
            ("cluster", self.cluster.is_some()),
            ("text", self.text.is_some()),
            ("why", self.why.is_some()),
            ("check", self.check.is_some()),
            ("exemplar", self.exemplar.is_some()),
            ("kind", self.kind.is_some()),
            ("script", self.script.is_some()),
            ("partial", self.partial.is_some()),
            ("origin", self.origin.is_some()),
            ("refs", self.refs.is_some()),
        ];
        if let Some((key, _)) = single.iter().find(|(_, given)| *given) {
            return Err(invalid(&format!(
                "create takes rules[], slug, title and summary instead of single-rule field {key}"
            )));
        }
        let unsupported = [
            ("subgroup", self.subgroup.is_some()),
            ("realizes", self.realizes.is_some()),
            ("to", self.to.is_some()),
            ("principle", self.principle.is_some()),
            ("refines", self.refines.is_some()),
        ];
        if let Some((key, _)) = unsupported.iter().find(|(_, given)| *given) {
            return Err(invalid(&format!(
                "{key} does not apply to create; docs/reference/amend.md lists each op's fields"
            )));
        }
        if let Some(id) = &self.standard
            && canonical_id(id).is_none()
        {
            let message = if exceeds_max_standard_id(id) {
                format!("standard {id:?} exceeds canon amend's maximum id, STD-4294967295")
            } else {
                format!("standard {id:?} must be canonical, such as STD-13")
            };
            return Err(invalid(&message));
        }
        if let Some(seed) = &self.from {
            seed.check()?;
            let drafted = [
                ("rules", self.rules.is_some()),
                ("intro", self.intro.is_some()),
                ("applies_to", self.applies_to.is_some()),
                ("tags", self.tags.is_some()),
                ("related", self.related.is_some()),
                ("binds", self.binds.is_some()),
            ];
            if let Some((key, _)) = drafted.iter().find(|(_, given)| *given) {
                return Err(invalid(&format!(
                    "{key} applies to create without from; a copy keeps the source's"
                )));
            }
        }
        let drafting = self.from.is_none();
        let missing: Vec<&str> = [
            (
                "slug",
                drafting && self.slug.as_deref().is_none_or(str::is_empty),
            ),
            (
                "title",
                drafting && self.title.as_deref().is_none_or(str::is_empty),
            ),
            (
                "summary",
                drafting && self.summary.as_deref().is_none_or(str::is_empty),
            ),
            (
                "rules",
                drafting && self.rules.as_ref().is_none_or(Vec::is_empty),
            ),
            (
                "changelog",
                self.changelog.as_deref().is_none_or(str::is_empty),
            ),
        ]
        .into_iter()
        .filter_map(|(key, absent)| absent.then_some(key))
        .collect();
        if !missing.is_empty() {
            return Err(invalid(&format!("create needs {}", missing.join(", "))));
        }
        if let Some(slug) = &self.slug
            && crate::format::standard_id(&format!("STD-01-{slug}")).is_none()
        {
            return Err(invalid(&format!(
                "slug {slug:?} is not lowercase letters, digits and hyphens"
            )));
        }
        for (key, value) in [
            ("title", &self.title),
            ("summary", &self.summary),
            ("intro", &self.intro),
            ("changelog", &self.changelog),
            ("source", &self.source),
        ] {
            one_line(key, value.as_deref(), false)?;
        }
        for item in self.applies_to.iter().flatten() {
            one_line("applies_to entry", Some(item), false)?;
        }
        for tag in self.tags.iter().flatten() {
            one_line("tags entry", Some(tag), false)?;
        }
        for item in self.related.iter().flatten() {
            one_line("related entry", Some(item), false)?;
        }
        if let Some(binds) = &self.binds {
            binds.check()?;
        }
        let rules = self.rules.as_deref().unwrap_or_default();
        let clustered = rules.iter().filter(|rule| rule.cluster.is_some()).count();
        if clustered != 0 && clustered != rules.len() {
            return Err(invalid(
                "either every rule in rules[] carries a cluster or none does",
            ));
        }
        for (at, rule) in rules.iter().enumerate() {
            rule.check(at)?;
        }
        Ok(())
    }
}

/// One rule of a `create`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NewRule {
    /// Its `###` cluster.
    pub cluster: Option<String>,
    /// Its words.
    pub text: String,
    /// Its reason.
    pub why: Option<String>,
    /// A topic for its `why.md` lead.
    pub topic: Option<String>,
    /// Its `checks.md` gate cell.
    pub check: Option<String>,
    /// What enforces it.
    pub kind: Option<Check>,
    /// A portable rule's script.
    pub script: Option<String>,
    /// A local gate covers only part of it.
    pub partial: Option<bool>,
    /// Why it exists.
    pub origin: Option<Origin>,
    /// The records behind its origin.
    pub refs: Option<Vec<String>>,
    /// A pointer for `exemplars.md`.
    pub exemplar: Option<String>,
}

impl NewRule {
    /// Check rule `at` of `rules[]`.
    fn check(&self, at: usize) -> Result<(), Error> {
        new_rule_facts(
            &format!("rules[{at}]"),
            self.origin,
            self.kind,
            self.why.as_deref(),
            self.check.as_deref(),
        )?;
        for (key, value) in [
            ("cluster", self.cluster.as_deref()),
            ("text", Some(self.text.as_str())),
            ("why", self.why.as_deref()),
            ("topic", self.topic.as_deref()),
            ("check", self.check.as_deref()),
            ("script", self.script.as_deref()),
            ("exemplar", self.exemplar.as_deref()),
        ] {
            one_line(&format!("rules[{at}].{key}"), value, false)?;
        }
        for reference in self.refs.iter().flatten() {
            one_line(&format!("rules[{at}].refs entry"), Some(reference), false)?;
        }
        if self.text.is_empty() || has_lead(&self.text) {
            return Err(invalid(&format!(
                "rules[{at}].text is the rule's words only; the tool writes the `- **Rn.**` lead"
            )));
        }
        Ok(())
    }
}

/// `create`'s source: a standard of another canon at a commit, read from
/// git objects.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    /// The other canon's root, a git checkout, relative to the amended
    /// canon's root unless absolute.
    pub canon: String,
    /// The commit to copy at: a commit id, branch or tag.
    pub rev: String,
    /// The standard there, `STD-nn`.
    pub standard: String,
}

impl Seed {
    /// Each field is one non-empty line; the standard is `STD-nn`.
    fn check(&self) -> Result<(), Error> {
        for (key, value) in [
            ("from.canon", &self.canon),
            ("from.rev", &self.rev),
            ("from.standard", &self.standard),
        ] {
            if value.is_empty() {
                return Err(invalid(&format!("{key} is empty")));
            }
            one_line(key, Some(value), false)?;
        }
        if canonical_id(&self.standard).is_none() {
            return Err(invalid(&format!(
                "from.standard {:?} must be canonical, such as STD-07",
                self.standard
            )));
        }
        Ok(())
    }
}

/// The frontmatter `binds`: task tags and path globs. An absent list is
/// empty.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Binds {
    /// Task tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Path globs.
    #[serde(default)]
    pub globs: Vec<String>,
}

impl Binds {
    /// Refuse a tag with whitespace or an empty or multi-line glob.
    pub(super) fn check(&self) -> Result<(), Error> {
        if self
            .tags
            .iter()
            .any(|tag| tag.is_empty() || tag.contains(char::is_whitespace))
        {
            return Err(invalid(
                "binds.tags must be a list of non-empty tag strings without whitespace",
            ));
        }
        if self
            .globs
            .iter()
            .any(|glob| glob.trim().is_empty() || glob.contains(['\n', '\r']))
        {
            return Err(invalid(
                "binds.globs must be a list of non-empty single-line glob strings",
            ));
        }
        Ok(())
    }
}

/// Read the change from `input`: a JSON object of the fields above, no
/// other key.
pub(super) fn read(input: &super::Input) -> Result<Change, Error> {
    parse(&bytes(input)?)
}

/// The change `bytes` hold.
pub(super) fn parse(bytes: &[u8]) -> Result<Change, Error> {
    serde_json::from_slice(bytes).map_err(|err| {
        invalid(&format!(
            "the change is not a JSON object of amend's fields: {err}"
        ))
    })
}

/// The change `bytes` hold, as plain JSON.
pub(super) fn value(bytes: &[u8]) -> Result<serde_json::Value, Error> {
    serde_json::from_slice(bytes).map_err(|err| invalid(&format!("the change is not JSON: {err}")))
}

/// The bytes `input` holds, read once.
pub(super) fn bytes(input: &super::Input) -> Result<Vec<u8>, Error> {
    Ok(match input {
        super::Input::Json(bytes) => bytes.clone(),
        super::Input::File(path) => {
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map_or_else(
                    || std::path::PathBuf::from("."),
                    std::path::Path::to_path_buf,
                );
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .ok_or_else(|| invalid(&format!("{} names no file", path.display())))?;
            Worktree::new(parent).read(&name)?
        }
    })
}

/// `STD-nn` in its canonical form: two digits at least, no leading zero
/// past them, above zero.
pub(super) fn canonical_id(id: &str) -> Option<u32> {
    let digits = id.strip_prefix("STD-")?;
    let number: u32 = digits.parse().ok()?;
    (number > 0
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && id == format!("STD-{number:02}"))
    .then_some(number)
}

/// Whether a decimal standard id is above amend's supported `u32` range.
fn exceeds_max_standard_id(id: &str) -> bool {
    let Some(digits) = id.strip_prefix("STD-") else {
        return false;
    };
    if digits.len() < 2 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let significant = digits.trim_start_matches('0');
    significant.len() > 10 || (significant.len() == 10 && significant > "4294967295")
}

/// The `invalid_input` refusal.
pub(super) fn invalid(message: &str) -> Error {
    Error::Refused {
        code: "invalid_input",
        message: message.to_owned(),
    }
}

/// What a new rule must say: where it came from, how it is checked, why,
/// and its gate.
pub(super) fn new_rule_facts(
    owner: &str,
    origin: Option<Origin>,
    kind: Option<Check>,
    why: Option<&str>,
    gate: Option<&str>,
) -> Result<(), Error> {
    if origin.is_none() {
        return Err(Error::Refused {
            code: "origin_required",
            message: format!(
                "{owner} needs origin (incident, direction, foresight, seeded or unrecorded): a rule enters saying where it came from"
            ),
        });
    }
    if kind.is_none() {
        return Err(Error::Refused {
            code: "check_required",
            message: format!(
                "{owner} needs kind (portable, local or review): a rule enters saying how it is checked"
            ),
        });
    }
    let missing: Vec<&str> = [("why", why.is_none()), ("check", gate.is_none())]
        .into_iter()
        .filter_map(|(key, absent)| absent.then_some(key))
        .collect();
    if !missing.is_empty() {
        return Err(Error::Refused {
            code: "rule_incomplete",
            message: format!(
                "{owner} needs {}: a rule is never left without its text, a why.md entry and a checks.md row",
                missing.join(", ")
            ),
        });
    }
    Ok(())
}

/// Refuse a value with whitespace at its ends or a blank line, and, unless
/// `multiline`, any line break: one value is one block on one line.
pub(super) fn one_line(key: &str, value: Option<&str>, multiline: bool) -> Result<(), Error> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim() != value {
        return Err(invalid(&format!(
            "{key} has leading or trailing whitespace; pass the words only"
        )));
    }
    if value.contains("\n\n") {
        return Err(invalid(&format!(
            "{key} holds a blank line; one entry is one paragraph"
        )));
    }
    if !multiline && value.contains(['\n', '\r']) {
        return Err(invalid(&format!("{key} is one line")));
    }
    Ok(())
}

/// Whether a rule's text starts with a bullet or a lead the tool writes.
pub(super) fn has_lead(text: &str) -> bool {
    text.starts_with("- ") || text.starts_with("**R") || text.starts_with("* ")
}

/// `text` naming `source`, before a closing full stop when it ends with
/// one.
fn with_source(text: &str, source: &str) -> String {
    match text.strip_suffix('.') {
        Some(stem) => format!("{stem} (source: {source})."),
        None => format!("{text} (source: {source})"),
    }
}
