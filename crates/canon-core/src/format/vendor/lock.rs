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

    /// Parse a lock.
    ///
    /// # Errors
    ///
    /// A one-line reason when the text is not a lock.
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|err| {
            err.to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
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
