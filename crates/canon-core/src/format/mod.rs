//! Defines the canon format, versions 1 and 2, and its lint; imports no sibling modules.
//!
//! The canon format, versions 1 and 2 (docs/format.md), as pure functions over
//! bytes: `canon.toml` ([`config`]) and an adopter's `[adopt]` in it
//! ([`adopt`]), an adopter's recorded debt ([`baseline`]), a standard's
//! frontmatter ([`frontmatter`]), its rule bullets and the numbers its prose
//! names ([`rule`]), its facts index ([`index`]), the lint that holds them
//! together ([`lint`]) and what a sync vendors into an adopter ([`vendor`]).
//! Format 2 adds a standard's parts ([`part`]), its generated `INDEX.md`
//! ([`listing`]), the vocabulary ([`vocabulary`]) and the canon principles
//! ([`principle`]).
//!
//! Date validation, path glob matching, and `canon.toml` retirement and
//! renumbering edits are crate-private helpers. The one-line-per-block check
//! lives in a private module within `format` and is used by [`lint`]. Nothing
//! here reads a file. A caller hands in a [`Tree`], so a working tree and a git
//! commit are linted the same way.

pub mod adopt;
pub mod baseline;
pub mod cite;
pub mod config;
pub(crate) mod date;
pub mod frontmatter;
pub(crate) mod glob;
pub mod index;
pub mod lint;
pub mod listing;
pub mod part;
pub mod principle;
pub(crate) mod retire;
pub mod rule;
pub mod vendor;
pub mod vocabulary;
mod wrap;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;

/// The value of a key Canon no longer uses, whatever it holds. A removed key
/// stays accepted for one release (STD-01 R35): `lint::retired_keys` names
/// each, and nothing reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unused;

impl<'de> Deserialize<'de> for Unused {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        IgnoredAny::deserialize(deserializer).map(|_| Self)
    }
}

/// The files of a canon's root directory (the `path` of `[canon]`), by
/// their path relative to it with `/` separators.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    /// Every file under the root, directories implied by the paths.
    pub files: BTreeMap<String, File>,
}

impl Tree {
    /// The text of a regular file, lossily decoded (the lint reports invalid
    /// UTF-8 as `utf8_invalid`), or `None` when absent or not regular.
    #[must_use]
    pub fn text(&self, path: &str) -> Option<String> {
        self.files
            .get(path)
            .filter(|file| file.kind != FileKind::Other)
            .map(|file| String::from_utf8_lossy(&file.bytes).into_owned())
    }

    /// Add a regular file; a builder for callers and tests.
    #[must_use]
    pub fn with(mut self, path: &str, bytes: &[u8]) -> Self {
        self.files.insert(
            path.to_owned(),
            File {
                kind: FileKind::Regular,
                bytes: bytes.to_vec(),
            },
        );
        self
    }
}

/// One file of a [`Tree`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// What kind of entry it is.
    pub kind: FileKind,
    /// Its bytes; empty for an entry that is not a regular file.
    pub bytes: Vec<u8>,
}

/// The kind of a [`Tree`] entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A regular file.
    Regular,
    /// A regular file with the executable bit.
    Executable,
    /// A symbolic link, a submodule or anything else.
    Other,
}

/// Whether `segment` is a plain path segment: not empty, `.`, `..` or `.git`
/// in any case.
pub(crate) fn is_plain_segment(segment: &str) -> bool {
    !segment.is_empty() && !matches!(segment, "." | "..") && !segment.eq_ignore_ascii_case(".git")
}

/// The id `STD-nn` of a standard directory named `STD-nn-<slug>` (docs/format.md §3).
pub(crate) fn standard_id(directory: &str) -> Option<String> {
    let rest = directory.strip_prefix("STD-")?;
    let (digits, slug) = rest.split_once('-')?;
    let valid = digits.len() >= 2
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && !slug.is_empty()
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    valid.then(|| format!("STD-{digits}"))
}

/// `text` as a TOML basic string: quoted, with each quote and backslash
/// escaped, each control character as `\uXXXX` in uppercase hex, and every
/// other character unchanged.
pub(crate) fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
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

/// Why the TOML document `text` does not parse, as one line: where, and the
/// parser's reason. Never the line itself or a string value the reason names,
/// since either may hold a credential (STD-05 R14).
pub(crate) fn toml_error(text: &str, err: toml::de::Error) -> String {
    let at = err.span().map(|span| {
        let before = text.get(..span.start).unwrap_or(text);
        let line = before.matches('\n').count() + 1;
        let start = before.rfind('\n').map_or(0, |newline| newline + 1);
        let column = before[start..].chars().count() + 1;
        format!("TOML parse error at line {line}, column {column}: ")
    });
    at.unwrap_or_default() + &toml_value_error(err)
}

/// Why a TOML value already parsed does not fit its type, as [`toml_error`]
/// says it, without a place.
pub(crate) fn toml_value_error(mut err: toml::de::Error) -> String {
    // Without its input, the error does not quote the line it is on.
    err.set_input(None);
    let message = err.to_string();
    let line = message.split_whitespace().collect::<Vec<_>>().join(" ");
    unquoted(&line)
}

/// `message` with the text of each `string "<text>"` left out: how serde
/// names a string value of the wrong type, its quotes and backslashes escaped.
fn unquoted(message: &str) -> String {
    const NAMED: &str = "string \"";
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(at) = rest.find(NAMED) {
        out.push_str(&rest[..at]);
        out.push_str("a string");
        let mut escaped = false;
        let end = rest[at + NAMED.len()..].find(|ch| {
            let closes = ch == '"' && !escaped;
            escaped = ch == '\\' && !escaped;
            closes
        });
        rest = end.map_or("", |end| &rest[at + NAMED.len() + end + 1..]);
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests;
