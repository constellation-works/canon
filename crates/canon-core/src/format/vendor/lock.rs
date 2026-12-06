//! `canon.lock`: what a sync vendored, written by it and read by the next.
//!
//! TOML: the format, the tool that wrote it, the canon's url, name and
//! commit, and each standard's id, version and git tree id. No date, so
//! the same sync writes the same bytes.

use super::{Source, Standard};
use crate::format::config::FORMAT;
use serde::Deserialize;

/// The pins a lock records.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Lock {
    /// The format of the canon vendored.
    pub format: u32,
    /// The tool that wrote it, `canon <version>`.
    pub tool: String,
    /// The canon.
    pub canon: Canon,
    /// Each vendored standard, by id number.
    #[serde(default)]
    pub standard: Vec<Pin>,
}

impl Lock {
    /// The lock for `standards` vendored from `source` by `tool`.
    #[must_use]
    pub fn new(source: &Source<'_>, standards: &[Standard], tool: &str) -> Self {
        Self {
            format: FORMAT,
            tool: tool.to_owned(),
            canon: Canon {
                url: source.url.to_owned(),
                name: source.name.to_owned(),
                commit: source.commit.to_owned(),
            },
            standard: standards
                .iter()
                .map(|standard| Pin {
                    id: standard.id.clone(),
                    version: standard.version,
                    tree: standard.tree.clone(),
                })
                .collect(),
        }
    }

    /// Parse a lock. The `format` is compared before any other field is
    /// read, so a lock of another format is refused by name, never as a
    /// lock that is merely malformed.
    ///
    /// # Errors
    ///
    /// [`Unreadable::FormatUnsupported`] when `format` is an integer other
    /// than [`FORMAT`]; otherwise [`Unreadable::Invalid`], a one-line
    /// reason, when the text is not a lock.
    pub fn parse(text: &str) -> Result<Self, Unreadable> {
        let invalid = |err: toml::de::Error| Unreadable::Invalid(one_line(&err.to_string()));
        let table: toml::Table = toml::from_str(text).map_err(invalid)?;
        if let Some(found) = table.get("format").and_then(toml::Value::as_integer)
            && found != i64::from(FORMAT)
        {
            return Err(Unreadable::FormatUnsupported(found));
        }
        toml::from_str(text).map_err(invalid)
    }

    /// The lock's text.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = format!(
            "# Written by canon sync; do not edit.\nformat = {}\ntool = {}\n\n[canon]\n\
             url = {}\nname = {}\ncommit = {}\n",
            self.format,
            quoted(&self.tool),
            quoted(&self.canon.url),
            quoted(&self.canon.name),
            quoted(&self.canon.commit),
        );
        for pin in &self.standard {
            out.push_str(&format!(
                "\n[[standard]]\nid = {}\nversion = {}\ntree = {}\n",
                quoted(&pin.id),
                pin.version,
                quoted(&pin.tree),
            ));
        }
        out
    }
}

/// Why a `canon.lock` could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// Its `format` names a version this tool does not read.
    FormatUnsupported(i64),
    /// It is not TOML, or not a lock; a one-line reason.
    Invalid(String),
}

impl Unreadable {
    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::FormatUnsupported(found) => format!(
                "canon.lock: format {found} is not supported; this tool needs format {FORMAT}"
            ),
            Self::Invalid(reason) => format!("canon.lock: {reason}"),
        }
    }
}

/// The canon a lock pins.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Canon {
    /// Its URL, as declared.
    pub url: String,
    /// Its name.
    pub name: String,
    /// The full commit id vendored.
    pub commit: String,
}

/// One standard a lock pins.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Pin {
    /// `STD-nn`.
    pub id: String,
    /// Its version.
    pub version: u32,
    /// The git tree id of its directory.
    pub tree: String,
}

/// `value` as a TOML basic string.
fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            ch if ch.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(ch))),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// A multi-line parser message as one line.
fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}
