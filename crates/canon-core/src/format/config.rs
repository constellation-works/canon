//! `canon.toml` (docs/format.md §2): the `[canon]` table of a repository
//! that hosts a canon and the `[adopt]` table of one that adopts, in format
//! 1 and in format 2, which adds keys to both.

/// What a format 1 table holds: the shapes format 1 defines, read strictly
/// before the format 2 superset, so a format 2 key in a format 1 table is an
/// unknown key as it always was.
mod one {
    use serde::Deserialize;
    use serde::de::IgnoredAny;
    use std::collections::BTreeMap;

    use super::{Adopter, Budget, Unused};

    /// The whole file, both tables format 1.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "read only to refuse what format 1 lacks")]
    pub(super) struct Both {
        /// `[canon]`.
        canon: Option<Canon>,
        /// `[adopt]`.
        adopt: Option<Adopt>,
    }

    /// The whole file, `[canon]` format 1 and `[adopt]` later.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "read only to refuse what format 1 lacks")]
    pub(super) struct CanonOnly {
        /// `[canon]`.
        canon: Option<Canon>,
        /// `[adopt]`, read by its own format.
        adopt: Option<IgnoredAny>,
    }

    /// The whole file, `[adopt]` format 1 and `[canon]` later.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "read only to refuse what format 1 lacks")]
    pub(super) struct AdoptOnly {
        /// `[canon]`, read by its own format.
        canon: Option<IgnoredAny>,
        /// `[adopt]`.
        adopt: Option<Adopt>,
    }

    /// `[canon]` in format 1.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "read only to refuse what format 1 lacks")]
    struct Canon {
        /// The format version.
        format: u32,
        /// The canon's name.
        name: String,
        /// The standards directory.
        path: Option<String>,
        /// Retired ids.
        #[serde(default)]
        retired: Vec<Retired>,
        /// Budget lines.
        #[serde(default)]
        budget: BTreeMap<String, Budget>,
        /// No longer used.
        upkeep: Option<Unused>,
        /// The adopters.
        #[serde(default)]
        adopter: Vec<Adopter>,
    }

    /// One retired id in format 1.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "read only to refuse what format 1 lacks")]
    struct Retired {
        /// The id.
        id: String,
        /// Where its rules went.
        into: Option<String>,
    }

    /// `[adopt]` in format 1.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "read only to refuse what format 1 lacks")]
    struct Adopt {
        /// The format version.
        format: Option<u32>,
        /// The canon URL.
        canon: String,
        /// The adopted ids.
        standards: Vec<String>,
        /// The vendored copy.
        path: Option<String>,
        /// The instruction file.
        instruction_file: Option<String>,
        /// Added globs.
        #[serde(default)]
        binds: BTreeMap<String, Vec<String>>,
        /// Local gates.
        #[serde(default)]
        gates: BTreeMap<String, String>,
        /// Deviations.
        #[serde(default)]
        deviation: Vec<Deviation>,
    }

    /// One deviation in format 1.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "read only to refuse what format 1 lacks")]
    struct Deviation {
        /// The rule.
        rule: String,
        /// The decision.
        decision: String,
    }
}

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

use super::{Unused, toml_error};

/// The original format, used when an adopter omits its format and when starting a new canon.
pub const FORMAT: u32 = 1;

/// The latest format `lint` reads (docs/format.md §1): format 2 adds
/// subgroups, the vocabulary, the canon principles and the adopter's
/// profile, declines and deviation kinds.
pub const LATEST: u32 = 2;

/// The file a repository holds its declaration in.
pub const FILE: &str = "canon.toml";

/// The standards directory when none is named.
pub const DEFAULT_DIRECTORY: &str = "docs/standards";

/// The whole of `canon.toml`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The canon this repository hosts.
    pub canon: Option<Canon>,
    /// What this repository adopts.
    pub adopt: Option<Adopt>,
}

/// `[canon]`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Canon {
    /// The format version the canon follows.
    pub format: u32,
    /// The canon's name.
    pub name: String,
    /// The directory holding the standards.
    #[serde(default = "default_path")]
    pub path: String,
    /// Standard ids that are never reused.
    #[serde(default)]
    pub retired: Vec<Retired>,
    /// Live-rule lines per standard id.
    #[serde(default)]
    pub budget: BTreeMap<String, Budget>,
    /// `[canon.upkeep]`, no longer used; the release after 0.2.0 refuses it.
    pub upkeep: Option<Unused>,
    /// The repositories that adopt the canon.
    #[serde(default)]
    pub adopter: Vec<Adopter>,
    /// Format 2: the sizes the charter warns on.
    pub charter: Option<Charter>,
    /// Format 2: the one renumbering of standards.
    pub renumbering: Option<Renumbering>,
}

impl Canon {
    /// Whether `id` is a retired number today: retired, and not given out
    /// again by the renumbering (an entry with `until`).
    #[must_use]
    pub fn is_retired(&self, id: &str) -> bool {
        self.retired
            .iter()
            .any(|entry| entry.id == id && entry.until.is_none())
    }

    /// The retired entry for `id` that applies to an adopter holding
    /// `pinned` (`None` when the adopter holds no pin for `id`): an entry
    /// for a reissued number when `pinned <= until`, or an entry whose
    /// number was not given out again (`until` is `None`).
    #[must_use]
    pub fn retired_for(&self, id: &str, pinned: Option<u32>) -> Option<&Retired> {
        pinned
            .and_then(|version| {
                self.retired.iter().find(|entry| {
                    entry.id == id && entry.until.is_some_and(|until| version <= until)
                })
            })
            .or_else(|| {
                self.retired
                    .iter()
                    .find(|entry| entry.id == id && entry.until.is_none())
            })
    }
}

/// One retired standard id.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Retired {
    /// The retired id, `STD-nn`.
    pub id: String,
    /// The standard that took its rules, if one did.
    pub into: Option<String>,
    /// Format 2: every rule and principle number the standard defined, `Rn`
    /// or `Pn`, with the ids that took it over (`STD-nn §Rn` or `CP-n`).
    pub rules: Option<BTreeMap<String, Vec<String>>>,
    /// Format 2: where the text of a number went outside the canon.
    #[serde(default)]
    pub relocated: BTreeMap<String, String>,
    /// Format 2: the last version the id held before it was given out again.
    pub until: Option<u32>,
}

/// `[canon.charter]` (format 2): the canon's own thresholds; the tool ships
/// none.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Charter {
    /// The fewest live rules a standard is created with.
    pub standard_min: Option<u32>,
    /// The fewest live rules a subgroup is created with.
    pub subgroup_min: Option<u32>,
}

/// `[canon.renumbering]` (format 2).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Renumbering {
    /// When it took effect, `YYYY-MM-DD`.
    pub date: String,
    /// Each old standard id with its new one.
    pub map: BTreeMap<String, String>,
}

/// A standard's budget line.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// The number of live rules past which the tool warns.
    pub rules: u32,
}

/// One `[[canon.adopter]]`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Adopter {
    /// The adopter's name.
    pub name: String,
    /// Its repository URL.
    pub url: String,
    /// The branch it integrates on.
    pub branch: Option<String>,
}

/// `[adopt]`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Adopt {
    /// The format version the declaration follows; absent means
    /// [`FORMAT`].
    pub format: Option<u32>,
    /// The canon's repository URL.
    pub canon: String,
    /// The adopted standard ids.
    pub standards: Vec<String>,
    /// Where the vendored copy lives.
    #[serde(default = "default_path")]
    pub path: String,
    /// The file that carries the managed block.
    #[serde(default = "default_instruction_file")]
    pub instruction_file: String,
    /// Globs added to a standard's own binds.
    #[serde(default)]
    pub binds: BTreeMap<String, Vec<String>>,
    /// The gate of each `local` rule here, by citation.
    #[serde(default)]
    pub gates: BTreeMap<String, String>,
    /// Recorded deviations.
    #[serde(default)]
    pub deviation: Vec<Deviation>,
    /// Format 2: the profile keys the repository declares; `None` puts every
    /// key in effect.
    pub profile: Option<Vec<String>>,
    /// Format 2: the standards and subgroups declined.
    #[serde(default)]
    pub declined: Vec<Declined>,
    /// Format 2: project data for the shared workspace dependency check.
    pub facts: Option<Facts>,
}

impl Adopt {
    /// Read subgroup declines and local globs under their current vocabulary keys.
    pub(crate) fn canonical_parts(&self, vocabulary: &super::vocabulary::Vocabulary) -> Self {
        let mut record = self.clone();
        for decline in &mut record.declined {
            if let Some(key) = decline
                .subgroup
                .as_deref()
                .and_then(|key| vocabulary.profile_key(key))
            {
                decline.subgroup = Some(key.to_owned());
            }
        }
        for (name, globs) in std::mem::take(&mut record.binds) {
            let target = name
                .split_once('/')
                .and_then(|(id, key)| vocabulary.profile_key(key).map(|key| format!("{id}/{key}")))
                .unwrap_or(name);
            record.binds.entry(target).or_default().extend(globs);
        }
        record
    }

    /// The format the declaration follows: its `format`, or 1 when absent.
    #[must_use]
    pub fn format(&self) -> u32 {
        self.format.unwrap_or(FORMAT)
    }
}

/// The only project fact in format 2 is the Cargo workspace table.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    /// One row per workspace package, keyed by Cargo package name.
    pub crates: BTreeMap<String, CrateEdges>,
}

impl Facts {
    fn validate(&self, table: &toml::Table) -> Result<(), Refusal> {
        // Serde also accepts positional arrays for structs. Only tables
        // carry the field names the shared checker reads from TOML.
        let rows = table
            .get("adopt")
            .and_then(|adopt| adopt.get("facts"))
            .and_then(|facts| facts.get("crates"))
            .and_then(toml::Value::as_table);
        let Some(rows) = rows else {
            return Err(Refusal::Invalid(
                "[adopt.facts.crates] must be a table of package tables".to_owned(),
            ));
        };
        if let Some((row, _)) = rows.iter().find(|(_, value)| !value.is_table()) {
            return Err(Refusal::Invalid(format!(
                "[adopt.facts.crates] row {row:?} must be a table"
            )));
        }
        for (name, edges) in &self.crates {
            validate_package_name(
                name,
                &format!("[adopt.facts.crates] row {name:?} requires a Cargo package name"),
            )?;
            edges.validate(name)?;
        }
        Ok(())
    }
}

/// Direct dependencies permitted for one package, separately by kind.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CrateEdges {
    /// Ordinary dependencies, including target-specific ones.
    pub normal: Vec<String>,
    /// Build dependencies.
    pub build: Vec<String>,
    /// Development dependencies, including explicit self references.
    pub dev: Vec<String>,
}

impl CrateEdges {
    fn validate(&self, row: &str) -> Result<(), Refusal> {
        for (kind, targets) in [
            ("normal", &self.normal),
            ("build", &self.build),
            ("dev", &self.dev),
        ] {
            let mut seen = BTreeSet::new();
            for target in targets {
                validate_package_name(
                    target,
                    &format!(
                        "[adopt.facts.crates] row {row:?} {kind} target {target:?} \
                         requires a Cargo package name"
                    ),
                )?;
                if !seen.insert(target) {
                    return Err(Refusal::Invalid(format!(
                        "[adopt.facts.crates] row {row:?} repeats package {target:?} \
                         in a {kind} list"
                    )));
                }
            }
        }
        Ok(())
    }
}

/// One `[[adopt.deviation]]`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Deviation {
    /// The rule at the version decided against, `STD-nn@v §Rn`.
    pub rule: String,
    /// The decision's path, with an optional anchor. Format 1 requires the
    /// key; in format 2 an absent one reads as empty, which the lint refuses
    /// (`deviation_invalid`).
    #[serde(default)]
    pub decision: String,
    /// Format 2: `waiver` or `debt`; a waiver when absent.
    pub kind: Option<String>,
    /// Format 2: one line on where the deviation holds.
    pub scope: Option<String>,
    /// Format 2: the task or date a debt is due by.
    pub until: Option<String>,
    /// Format 2: the repository whose decision this one copies.
    pub from: Option<String>,
}

/// One `[[adopt.declined]]` (format 2). Every key reads as empty when absent,
/// so the lint names each missing one (`declined_invalid`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Declined {
    /// The standard declined, `STD-nn`.
    #[serde(default)]
    pub standard: String,
    /// The subgroup declined, when only one is.
    pub subgroup: Option<String>,
    /// The version of the standard it was decided against.
    pub version: Option<u32>,
    /// One line on why.
    #[serde(default)]
    pub reason: String,
    /// The decision's path, with an optional anchor.
    #[serde(default)]
    pub decision: String,
}

/// Why `canon.toml` could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `[canon] format` is missing or names a version this tool does not read.
    FormatUnsupported(Option<i64>),
    /// `[adopt] format` names a version this tool does not read.
    AdoptFormatUnsupported(i64),
    /// The file is not TOML, or breaks the shape above.
    Invalid(String),
}

impl Refusal {
    /// The lint code of the refusal.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::FormatUnsupported(_) | Self::AdoptFormatUnsupported(_) => "format_unsupported",
            Self::Invalid(_) => "config_invalid",
        }
    }

    /// A one-line message, from a reader of format 1 ([`parse`]).
    #[must_use]
    pub fn message(&self) -> String {
        self.message_for(FORMAT)
    }

    /// A one-line message from a reader of every format up to `newest`
    /// ([`read`] reads up to [`LATEST`]).
    #[must_use]
    pub fn message_for(&self, newest: u32) -> String {
        if newest != FORMAT {
            let reads = format!("formats {FORMAT} to {newest}");
            let reads = if newest == FORMAT + 1 {
                format!("formats {FORMAT} and {newest}")
            } else {
                reads
            };
            match self {
                Self::FormatUnsupported(Some(found)) => {
                    return format!(
                        "canon.toml: format {found} is not supported; this tool reads {reads}"
                    );
                }
                Self::FormatUnsupported(None) => {
                    return format!("canon.toml: [canon] has no format; this tool reads {reads}");
                }
                Self::AdoptFormatUnsupported(found) => {
                    return format!(
                        "canon.toml: [adopt] format {found} is not supported; this tool reads {reads}"
                    );
                }
                Self::Invalid(_) => {}
            }
        }
        match self {
            Self::FormatUnsupported(Some(found)) => {
                format!(
                    "canon.toml: format {found} is not supported; this tool needs format {FORMAT}"
                )
            }
            Self::FormatUnsupported(None) => {
                format!("canon.toml: [canon] has no format; this tool needs format {FORMAT}")
            }
            Self::AdoptFormatUnsupported(found) => {
                format!(
                    "canon.toml: [adopt] format {found} is not supported; this tool needs format {FORMAT}"
                )
            }
            Self::Invalid(reason) => format!("canon.toml: {reason}"),
        }
    }
}

/// Parse `canon.toml` in format 1. Read each table's format before its fields
/// are parsed strictly, so a later format's new keys are reported as the
/// format, not as unknown keys. `[canon]` is read first; `[adopt]`'s `format`
/// may be absent, which means [`FORMAT`].
///
/// # Errors
///
/// A [`Refusal`] naming what is wrong.
pub fn parse(text: &str) -> Result<Config, Refusal> {
    parse_up_to(text, FORMAT)
}

/// Parse `canon.toml` as `lint` reads it: each table in format 1 or 2, a
/// format 1 table holding only format 1's keys.
///
/// # Errors
///
/// A [`Refusal`] naming what is wrong; a format past [`LATEST`] is refused
/// by name.
pub fn read(text: &str) -> Result<Config, Refusal> {
    parse_up_to(text, LATEST)
}

/// Parse `canon.toml`, each table in a format from 1 to `newest`.
pub(crate) fn parse_up_to(text: &str, newest: u32) -> Result<Config, Refusal> {
    let table: toml::Table =
        toml::from_str(text).map_err(|err| Refusal::Invalid(toml_error(text, err)))?;
    let known = |found: i64| (1..=i64::from(newest)).contains(&found);
    let canon_format = match table.get("canon").and_then(toml::Value::as_table) {
        Some(canon) => {
            let format = canon.get("format").and_then(toml::Value::as_integer);
            match format {
                Some(found) if known(found) => Some(found),
                _ => return Err(Refusal::FormatUnsupported(format)),
            }
        }
        None => None,
    };
    let adopt_format = match table.get("adopt").and_then(toml::Value::as_table) {
        Some(adopt) => match adopt.get("format") {
            None => Some(i64::from(FORMAT)),
            Some(format) => match format.as_integer() {
                Some(found) if known(found) => Some(found),
                Some(found) => return Err(Refusal::AdoptFormatUnsupported(found)),
                None => {
                    return Err(Refusal::Invalid(
                        "[adopt] format must be an integer".to_owned(),
                    ));
                }
            },
        },
        None => None,
    };
    let first = i64::from(FORMAT);
    let strict = match (canon_format == Some(first), adopt_format == Some(first)) {
        (true, true) => toml::from_str::<one::Both>(text).map(drop),
        (true, false) => toml::from_str::<one::CanonOnly>(text).map(drop),
        (false, true) => toml::from_str::<one::AdoptOnly>(text).map(drop),
        (false, false) => Ok(()),
    };
    strict.map_err(|err| Refusal::Invalid(toml_error(text, err)))?;
    let config: Config =
        toml::from_str(text).map_err(|err| Refusal::Invalid(toml_error(text, err)))?;
    if let Some(facts) = config.adopt.as_ref().and_then(|adopt| adopt.facts.as_ref()) {
        facts.validate(&table)?;
    }
    if let Some(canon) = &config.canon {
        if !valid_name(&canon.name) {
            return Err(Refusal::Invalid(name_rule(&canon.name)));
        }
        if !beneath(&canon.path) {
            return Err(Refusal::Invalid(path_rule(&canon.path)));
        }
        for retired in &canon.retired {
            if let Some(reason) = retired_control_error(retired) {
                return Err(Refusal::Invalid(reason));
            }
        }
    }
    Ok(config)
}

/// Whether `name` is a canon name: 1 to 64 lowercase letters, digits and
/// single hyphens.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// The sentence refusing `name` as a canon name.
#[must_use]
pub fn name_rule(name: &str) -> String {
    format!("canon name {name:?} must be 1 to 64 lowercase letters, digits and single hyphens")
}

/// The sentence refusing `path` as a canon path.
#[must_use]
pub fn path_rule(path: &str) -> String {
    format!("canon path {path:?} must name a directory beneath the canon root")
}

/// Whether `path` names a directory beneath the canon's root: not empty,
/// no control character, and no segment empty, `.`, `..` or `.git` in any
/// case.
#[must_use]
pub fn beneath(path: &str) -> bool {
    !path.is_empty()
        && !path.chars().any(char::is_control)
        && path.split('/').all(super::is_plain_segment)
}

/// The `[canon]` declaration of a new canon named `name` with its
/// standards under `path`, once both are ones the format accepts and the
/// text parses back to them.
///
/// # Errors
///
/// The one-line reason when the name or the path is refused.
pub fn declaration(name: &str, path: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err(name_rule(name));
    }
    if !beneath(path) || path.contains(['"', '\\']) {
        return Err(format!(
            "--path {path:?} must name a directory beneath the root"
        ));
    }
    let text = format!("[canon]\nformat = {FORMAT}\nname = \"{name}\"\npath = \"{path}\"\n");
    let parsed = parse(&text).map_err(|refusal| refusal.message())?;
    let same = parsed
        .canon
        .is_some_and(|canon| canon.name == name && canon.path == path);
    if same { Ok(text) } else { Err(name_rule(name)) }
}

/// Cargo accepts Unicode identifiers with hyphens after the first character.
/// `refusal` names the rejected row or target.
fn validate_package_name(name: &str, refusal: &str) -> Result<(), Refusal> {
    let mut chars = name.chars();
    if chars
        .next()
        .is_some_and(|first| first == '_' || unicode_ident::is_xid_start(first))
        && chars.all(|ch| ch == '-' || unicode_ident::is_xid_continue(ch))
    {
        return Ok(());
    }
    Err(Refusal::Invalid(refusal.to_owned()))
}

/// A refusal reason when a retired standard's entry carries a control
/// character in its id, successor, citation keys, targets or destinations.
fn retired_control_error(retired: &Retired) -> Option<String> {
    let has_control = |text: &str| text.chars().any(char::is_control);
    if has_control(&retired.id) {
        return Some(format!(
            "retired id {:?} must not contain control characters",
            retired.id
        ));
    }
    if let Some(into) = retired.into.as_deref().filter(|into| has_control(into)) {
        return Some(format!(
            "retired {} into {into:?} must not contain control characters",
            retired.id
        ));
    }
    if let Some(rules) = &retired.rules {
        for (key, targets) in rules {
            if has_control(key) {
                return Some(format!(
                    "retired {} rules key {key:?} must not contain control characters",
                    retired.id
                ));
            }
            if let Some(target) = targets.iter().find(|target| has_control(target)) {
                return Some(format!(
                    "retired {} {key} target {target:?} must not contain control characters",
                    retired.id
                ));
            }
        }
    }
    for (key, place) in &retired.relocated {
        if has_control(key) {
            return Some(format!(
                "retired {} relocated key {key:?} must not contain control characters",
                retired.id
            ));
        }
        if has_control(place) {
            return Some(format!(
                "retired {} relocated {key} {place:?} must not contain control characters",
                retired.id
            ));
        }
    }
    None
}

/// The default directory of a canon's or an adopter's standards.
fn default_path() -> String {
    DEFAULT_DIRECTORY.to_owned()
}

/// The default instruction file.
fn default_instruction_file() -> String {
    "AGENTS.md".to_owned()
}
