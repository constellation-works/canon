//! Defines the canon format, versions 1 and 2, and its lint; imports no sibling modules.
//!
//! The canon format, versions 1 and 2 (docs/format.md), as pure functions over
//! bytes: `canon.toml` ([`config`]) and an adopter's `[adopt]` in it
//! ([`adopt`]), an adopter's recorded debt ([`baseline`]), its certification
//! ledger ([`ledger`]), the `YYYY-MM-DD`
//! form ([`date`]), the owner's answers to
//! the foresight questions ([`foresight`]), a
//! standard's frontmatter ([`frontmatter`]), its rule bullets and the
//! numbers its prose names ([`rule`]), its facts index ([`index`]), the
//! one-line-per-block rule ([`wrap`]), the lint that holds them together
//! ([`lint`]) and what a sync vendors into an adopter ([`vendor`]). Format 2
//! adds a standard's parts ([`part`]), its generated `INDEX.md` ([`listing`]),
//! the vocabulary ([`vocabulary`]), the canon principles ([`principle`]) and
//! the retirements and the renumbering `amend` writes into `canon.toml`
//! ([`retire`]);
//! path globs ([`glob`]) serve both formats. Nothing here
//! reads a file: a caller hands in a [`Tree`], so a working tree and a git
//! commit are linted the same way.

pub mod adopt;
pub mod baseline;
pub mod cite;
pub mod config;
pub mod date;
pub mod foresight;
pub mod frontmatter;
pub mod glob;
pub mod index;
pub mod ledger;
pub mod lint;
pub mod listing;
pub mod part;
pub mod principle;
pub mod retire;
pub mod rule;
pub mod vendor;
pub mod vocabulary;
pub mod wrap;

use std::collections::BTreeMap;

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

/// A TOML parser message as one line: each run of whitespace, line breaks
/// included, becomes one space. Callers pass the message (`err.to_string()`,
/// with any prefix already added) and wrap the result in their own error.
pub(crate) fn toml_error_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests;
