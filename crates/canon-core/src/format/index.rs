//! `rules.toml` (docs/format.md §4): the facts a machine needs about each
//! rule of a standard, one table per rule number.

use super::{Tree, rule, standard_id};
use serde::Deserialize;
use std::collections::BTreeMap;

/// The file a standard holds its index in.
pub const FILE: &str = "rules.toml";

/// A standard's index: each rule's facts by its number.
pub type Index = BTreeMap<u32, Entry>;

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

/// Parse `rules.toml`.
///
/// # Errors
///
/// A one-line reason when the file is not TOML, a table is not named `Rn`,
/// or a table breaks the shape above.
pub fn parse(text: &str) -> Result<Index, String> {
    let raw: BTreeMap<String, Entry> = toml::from_str(text).map_err(|err| {
        err.to_string()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    })?;
    let mut index = Index::new();
    for (key, entry) in raw {
        let number = rule::parse_rule_number(&key)
            .ok_or_else(|| format!("table [{key}] is not a rule number such as [R1]"))?;
        index.insert(number, entry);
    }
    Ok(index)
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

/// `text` as a TOML basic string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            plain => out.push(plain),
        }
    }
    out.push('"');
    out
}
