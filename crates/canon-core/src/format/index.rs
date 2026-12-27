//! `rules.toml` (docs/format.md §4): the facts a machine needs about each
//! rule of a standard, one table per rule number; in format 2 also the keys
//! that place a rule in a part and forward a retired one, and a table per
//! principle ([`Facts`]).

use serde::Deserialize;
use std::collections::BTreeMap;

use super::{Tree, rule, standard_id, toml_error, toml_string as quoted, toml_value_error};

/// The file a standard holds its index in.
pub const FILE: &str = "rules.toml";

/// The script languages a standard's `checks/` admits: the file extensions,
/// POSIX `sh` and Python 3.
const SCRIPT_EXTENSIONS: [&str; 2] = ["sh", "py"];

/// The keys format 2 adds to a rule's table, read into [`Reach`].
const REACH_KEYS: [&str; 6] = [
    "subgroup",
    "realizes",
    "moved_to",
    "moved_from",
    "split_from",
    "relocated",
];

/// A standard's index: each rule's facts by its number.
pub type Index = BTreeMap<u32, Entry>;

/// A format 2 `rules.toml`: each rule's format 1 facts, the keys format 2
/// adds to it, and each principle's table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Each rule's format 1 facts.
    pub rules: Index,
    /// Each rule's format 2 keys; a rule with none has a default entry.
    pub reach: BTreeMap<u32, Reach>,
    /// Each `[Pn]` table.
    pub principles: BTreeMap<u32, PrincipleEntry>,
}

/// The keys format 2 adds to a rule's table.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Reach {
    /// The subgroup the rule is in; absent for a common rule.
    pub subgroup: Option<String>,
    /// The common rules of the standard this subgroup rule enforces, `Rn`.
    #[serde(default)]
    pub realizes: Vec<String>,
    /// On a retired rule: the rules of other standards (`STD-mm §Rk`) or
    /// the canon principle (`CP-n`) that took it over.
    #[serde(default)]
    pub moved_to: Vec<String>,
    /// On a live rule: the retired rules it took over, `STD-mm §Rk`.
    #[serde(default)]
    pub moved_from: Vec<String>,
    /// On a live rule: the rule of this standard it was split out of, `Rn`.
    #[serde(default)]
    pub split_from: Vec<String>,
    /// On a retired rule: where its text went outside the canon.
    pub relocated: Option<String>,
}

/// One `[Pn]` table: a standard's principle.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PrincipleEntry {
    /// Live or retired.
    pub state: State,
    /// When it entered.
    pub added: Stamp,
    /// The last change of meaning.
    pub changed: Option<Dated>,
    /// When it was retired.
    pub retired: Option<Dated>,
    /// The subgroup it is in; absent for a common principle.
    pub subgroup: Option<String>,
    /// The canon principles it applies to the standard's concern, `CP-n`.
    #[serde(default)]
    pub refines: Vec<String>,
}

/// The facts of one rule.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Live or retired.
    pub state: State,
    /// The `###` heading the bullet sits under.
    pub cluster: Option<String>,
    /// When the rule entered.
    pub added: Stamp,
    /// The last normative change.
    pub changed: Option<Dated>,
    /// When it was retired.
    pub retired: Option<Dated>,
    /// The rule that absorbed it, `Rn`.
    pub merged_into: Option<String>,
    /// Why the rule exists.
    pub origin: Origin,
    /// The records behind the origin.
    #[serde(default)]
    pub refs: Vec<String>,
    /// What enforces it.
    pub check: Check,
    /// The local gate covers part of the rule.
    #[serde(default)]
    pub partial: bool,
    /// The script under `checks/` that enforces a portable rule.
    pub script: Option<String>,
    /// The last upkeep pass kept it.
    pub kept: Option<Kept>,
}

/// A rule's state.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// In force.
    Live,
    /// Retired in place; its number is never reused.
    Retired,
}

/// Why a rule exists.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// Something went wrong, or had to be done twice.
    Incident,
    /// The owner stated it.
    Direction,
    /// It answers a foresight question.
    Foresight,
    /// Copied from another canon.
    Seeded,
    /// It predates the field.
    Unrecorded,
}

impl Origin {
    /// The name `rules.toml` spells it with.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Incident => "incident",
            Self::Direction => "direction",
            Self::Foresight => "foresight",
            Self::Seeded => "seeded",
            Self::Unrecorded => "unrecorded",
        }
    }
}

/// What enforces a rule.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Check {
    /// A script the canon ships.
    Portable,
    /// A gate each adopter owns.
    Local,
    /// A reviewer.
    Review,
}

impl Check {
    /// The name `rules.toml` spells it with.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Local => "local",
            Self::Review => "review",
        }
    }
}

/// A version with its date.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Dated {
    /// The standard's version.
    pub version: u32,
    /// `YYYY-MM-DD`.
    pub date: String,
}

/// When a rule entered: dated, or `"unknown"`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Stamp {
    /// A known version and date.
    Known(Dated),
    /// The literal `"unknown"`.
    Unknown(Unknown),
}

impl Stamp {
    /// The version the stamp records: `Some` for a known stamp, `None` for
    /// `"unknown"`.
    #[must_use]
    pub(crate) fn version(&self) -> Option<u32> {
        match self {
            Self::Known(dated) => Some(dated.version),
            Self::Unknown(_) => None,
        }
    }
}

/// The literal `"unknown"`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Unknown {
    /// `"unknown"`.
    #[serde(rename = "unknown")]
    Unknown,
}

/// An upkeep pass's decision to keep a rule.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// Why it was kept.
    pub reason: String,
}

/// Each standard's parsed index in the tree, keyed by `STD-nn`; an
/// unparsable file counts as none, as lint reports it.
pub(crate) fn indexes(tree: &Tree) -> BTreeMap<String, Index> {
    tree.files
        .keys()
        .filter_map(|path| {
            let (directory, file) = path.split_once('/')?;
            (file == "rules.toml").then_some(())?;
            let id = standard_id(directory)?;
            let parsed = parse(&tree.text(path)?).ok()?;
            Some((id, parsed))
        })
        .collect()
}

/// Whether `name` is a non-hidden check script's file name, `<name>.sh` or
/// `<name>.py`; format 1's shell glob skips names beginning with `.`.
#[must_use]
pub fn is_script_name(name: &str) -> bool {
    !name.contains('/')
        && !name.starts_with('.')
        && !name.chars().any(char::is_control)
        && SCRIPT_EXTENSIONS.iter().any(|extension| {
            name.strip_suffix(extension)
                .is_some_and(|stem| stem.len() > 1 && stem.ends_with('.'))
        })
}

/// Whether `path` is `checks/<name>.sh` or `checks/<name>.py`, relative to a
/// standard's directory.
#[must_use]
pub fn is_script_path(path: &str) -> bool {
    path.strip_prefix("checks/").is_some_and(is_script_name)
}

/// Parse `rules.toml`.
///
/// # Errors
///
/// A one-line reason when the file is not TOML, a table is not named `Rn`,
/// a table breaks the shape above, or a value a command prints (`merged_into`,
/// `script` or a `refs` entry) holds a control character.
pub fn parse(text: &str) -> Result<Index, String> {
    let raw: BTreeMap<String, Entry> = toml::from_str(text).map_err(|err| toml_error(text, err))?;
    let mut index = Index::new();
    for (key, entry) in raw {
        let number = rule::parse_rule_number(&key)
            .ok_or_else(|| format!("table [{key}] is not a rule number such as [R1]"))?;
        entry_text(&key, &entry)?;
        index.insert(number, entry);
    }
    Ok(index)
}

/// Parse a format 2 `rules.toml`: tables `[Rn]` with format 1's keys and
/// [`Reach`]'s, and tables `[Pn]`.
///
/// # Errors
///
/// A one-line reason when the file is not TOML, a table is not named `Rn`
/// or `Pn`, a table breaks its shape, or a value a command prints holds a
/// control character: `merged_into`, `script`, `refs`, `relocated`, a name in
/// `realizes`, `moved_to`, `moved_from` or `split_from`, or a `refines` entry.
pub fn parse_facts(text: &str) -> Result<Facts, String> {
    let raw: toml::Table = toml::from_str(text).map_err(|err| toml_error(text, err))?;
    let mut facts = Facts::default();
    for (key, value) in raw {
        let toml::Value::Table(mut table) = value else {
            return Err(format!("[{key}] is not a table"));
        };
        if let Some(number) = rule::parse_rule_number(&key) {
            let mut reach = toml::Table::new();
            for name in REACH_KEYS {
                if let Some(value) = table.remove(name) {
                    reach.insert(name.to_owned(), value);
                }
            }
            let entry: Entry = toml::Value::Table(table)
                .try_into()
                .map_err(|err: toml::de::Error| format!("[{key}]: {}", toml_value_error(err)))?;
            let reach: Reach = toml::Value::Table(reach)
                .try_into()
                .map_err(|err: toml::de::Error| format!("[{key}]: {}", toml_value_error(err)))?;
            entry_text(&key, &entry)?;
            reach_text(&key, &reach)?;
            facts.rules.insert(number, entry);
            facts.reach.insert(number, reach);
        } else if let Some(number) = rule::parse_principle_number(&key) {
            let entry: PrincipleEntry = toml::Value::Table(table)
                .try_into()
                .map_err(|err: toml::de::Error| format!("[{key}]: {}", toml_value_error(err)))?;
            entry
                .refines
                .iter()
                .try_for_each(|target| refuse_control(&key, "refines", target))?;
            facts.principles.insert(number, entry);
        } else {
            return Err(format!(
                "table [{key}] is not a rule or principle number such as [R1] or [P1]"
            ));
        }
    }
    Ok(facts)
}

/// Refuse the free text of a rule's [`Entry`] that a command prints:
/// `merged_into`, `script` and each of `refs`. Lint's messages print
/// `merged_into` and `script` as they are, so a control character would reach
/// the terminal, and print each `refs` entry with `{:?}`, which escapes it.
fn entry_text(key: &str, entry: &Entry) -> Result<(), String> {
    if let Some(target) = &entry.merged_into {
        refuse_control(key, "merged_into", target)?;
    }
    if let Some(script) = &entry.script {
        refuse_control(key, "script", script)?;
    }
    entry
        .refs
        .iter()
        .try_for_each(|reference| refuse_control(key, "refs", reference))
}

/// Refuse the format 2 values of a rule's [`Reach`] that a command prints:
/// `relocated`, which sync prints and writes into `canon.lock` for resolve to
/// print, and each name in `realizes`, `moved_to`, `moved_from` and
/// `split_from`, which lint's messages print.
fn reach_text(key: &str, reach: &Reach) -> Result<(), String> {
    if let Some(relocated) = &reach.relocated {
        refuse_control(key, "relocated", relocated)?;
    }
    for (field, names) in [
        ("realizes", &reach.realizes),
        ("moved_to", &reach.moved_to),
        ("moved_from", &reach.moved_from),
        ("split_from", &reach.split_from),
    ] {
        names
            .iter()
            .try_for_each(|name| refuse_control(key, field, name))?;
    }
    Ok(())
}

/// Refuse `value` when it holds a control character: the reason names the
/// table's key and field, and the value as `{:?}` shows it.
fn refuse_control(key: &str, field: &str, value: &str) -> Result<(), String> {
    if value.chars().any(char::is_control) {
        return Err(format!(
            "[{key}]: {field} {value:?} holds a control character"
        ));
    }
    Ok(())
}

/// The text of `rules.toml` for `index`: one table per rule, the rules in
/// `order` first (the order of their bullets), then any others by number.
/// Each table lists its keys in the order of docs/format.md §4.
#[must_use]
pub fn render(index: &Index, order: &[u32]) -> String {
    let mut numbers: Vec<u32> = order
        .iter()
        .copied()
        .filter(|number| index.contains_key(number))
        .collect();
    numbers.extend(index.keys().filter(|number| !order.contains(number)));
    let mut tables = Vec::with_capacity(numbers.len());
    for number in numbers {
        if let Some(entry) = index.get(&number) {
            tables.push(table(number, entry));
        }
    }
    tables.join("\n")
}

/// The text of a format 2 `rules.toml` for `facts`: one table per rule as
/// [`render`] writes it, followed by the keys format 2 adds, then one table
/// per principle by number. With no format 2 key and no principle it is
/// [`render`]'s text.
#[must_use]
pub fn render_facts(facts: &Facts, order: &[u32]) -> String {
    let mut numbers: Vec<u32> = order
        .iter()
        .copied()
        .filter(|number| facts.rules.contains_key(number))
        .collect();
    numbers.extend(facts.rules.keys().filter(|number| !order.contains(number)));
    let mut tables = Vec::with_capacity(numbers.len() + facts.principles.len());
    for number in numbers {
        if let Some(entry) = facts.rules.get(&number) {
            let mut out = table(number, entry);
            if let Some(reach) = facts.reach.get(&number) {
                out.push_str(&reach_lines(reach));
            }
            tables.push(out);
        }
    }
    for (number, entry) in &facts.principles {
        tables.push(principle_table(*number, entry));
    }
    tables.join("\n")
}

/// The lines of a rule's format 2 keys, in the order of docs/format.md §9.5.
fn reach_lines(reach: &Reach) -> String {
    let list = |values: &[String]| {
        let quoted: Vec<String> = values.iter().map(|value| quoted(value)).collect();
        format!("[{}]", quoted.join(", "))
    };
    let mut out = String::new();
    if let Some(subgroup) = &reach.subgroup {
        out.push_str(&format!("subgroup = {}\n", quoted(subgroup)));
    }
    for (key, values) in [
        ("realizes", &reach.realizes),
        ("moved_to", &reach.moved_to),
        ("moved_from", &reach.moved_from),
        ("split_from", &reach.split_from),
    ] {
        if !values.is_empty() {
            out.push_str(&format!("{key} = {}\n", list(values)));
        }
    }
    if let Some(relocated) = &reach.relocated {
        out.push_str(&format!("relocated = {}\n", quoted(relocated)));
    }
    out
}

/// One principle's table.
fn principle_table(number: u32, entry: &PrincipleEntry) -> String {
    let state = match entry.state {
        State::Live => "live",
        State::Retired => "retired",
    };
    let mut out = format!("[P{number}]\nstate = {}\n", quoted(state));
    let added = match &entry.added {
        Stamp::Known(added) => dated(added),
        Stamp::Unknown(_) => quoted("unknown"),
    };
    out.push_str(&format!("added = {added}\n"));
    if let Some(changed) = &entry.changed {
        out.push_str(&format!("changed = {}\n", dated(changed)));
    }
    if let Some(retired) = &entry.retired {
        out.push_str(&format!("retired = {}\n", dated(retired)));
    }
    if let Some(subgroup) = &entry.subgroup {
        out.push_str(&format!("subgroup = {}\n", quoted(subgroup)));
    }
    if !entry.refines.is_empty() {
        let refines: Vec<String> = entry.refines.iter().map(|value| quoted(value)).collect();
        out.push_str(&format!("refines = [{}]\n", refines.join(", ")));
    }
    out
}

/// One rule's table.
fn table(number: u32, entry: &Entry) -> String {
    let mut out = format!("[R{number}]\n");
    let state = match entry.state {
        State::Live => "live",
        State::Retired => "retired",
    };
    let mut line = |key: &str, value: String| {
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(&value);
        out.push('\n');
    };
    line("state", quoted(state));
    if let Some(cluster) = &entry.cluster {
        line("cluster", quoted(cluster));
    }
    line(
        "added",
        match &entry.added {
            Stamp::Known(added) => dated(added),
            Stamp::Unknown(_) => quoted("unknown"),
        },
    );
    if let Some(changed) = &entry.changed {
        line("changed", dated(changed));
    }
    if let Some(retired) = &entry.retired {
        line("retired", dated(retired));
    }
    if let Some(merged_into) = &entry.merged_into {
        line("merged_into", quoted(merged_into));
    }
    line("origin", quoted(entry.origin.name()));
    if !entry.refs.is_empty() {
        let refs: Vec<String> = entry.refs.iter().map(|value| quoted(value)).collect();
        line("refs", format!("[{}]", refs.join(", ")));
    }
    line("check", quoted(entry.check.name()));
    if entry.partial {
        line("partial", "true".to_owned());
    }
    if let Some(script) = &entry.script {
        line("script", quoted(script));
    }
    if let Some(kept) = &entry.kept {
        line(
            "kept",
            format!(
                "{{ date = {}, reason = {} }}",
                quoted(&kept.date),
                quoted(&kept.reason)
            ),
        );
    }
    out
}

/// A dated stamp as an inline table.
fn dated(stamp: &Dated) -> String {
    format!(
        "{{ version = {}, date = {} }}",
        stamp.version,
        quoted(&stamp.date)
    )
}
