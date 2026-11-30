//! `rules.toml` (docs/format.md §4): the facts a machine needs about each
//! rule of a standard, one table per rule number.

use serde::Deserialize;
use std::collections::BTreeMap;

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
        let number = key
            .strip_prefix('R')
            .filter(|digits| {
                !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
            .and_then(|digits| digits.parse::<u32>().ok())
            .filter(|number| *number > 0)
            .ok_or_else(|| format!("table [{key}] is not a rule number such as [R1]"))?;
        index.insert(number, entry);
    }
    Ok(index)
}

/// Whether a date is `YYYY-MM-DD`.
#[must_use]
pub fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(offset, byte)| offset == 4 || offset == 7 || byte.is_ascii_digit())
}
