//! The canon principles (docs/format.md §9.2): `principles/` at
//! the canon root, its frontmatter, the `CP-n` ids in rank order and the
//! retired ones with the principles that took them over, and what a `CP-n`
//! or `CP-n@v` citation resolves to.

use super::{cite, frontmatter, rule};
use std::collections::{BTreeMap, BTreeSet};

/// The directory at the canon root.
pub const DIRECTORY: &str = "principles";

/// The file holding the principles, beneath [`DIRECTORY`].
pub const FILE: &str = "principles/principles.md";

/// The changelog, beneath [`DIRECTORY`].
pub const CHANGELOG: &str = "principles/CHANGELOG.md";

/// The files the directory may hold.
pub const FILES: [&str; 3] = ["principles.md", "CHANGELOG.md", "why.md"];

/// The principles as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Principles {
    /// The frontmatter `title`.
    pub title: Option<String>,
    /// The frontmatter `version`, when it is a positive integer.
    pub version: Option<u32>,
    /// The frontmatter `status`, `draft` or `active`.
    pub status: Option<String>,
    /// Each live principle, in rank order: the first decides a tie.
    pub live: Vec<Principle>,
    /// Each retired principle, in the order written.
    pub retired: Vec<Retired>,
}

impl Principles {
    /// Whether `number` names a principle, live or retired.
    #[must_use]
    pub fn defines(&self, number: u32) -> bool {
        self.is_live(number) || self.retired.iter().any(|retired| retired.number == number)
    }

    /// Whether `number` names a live principle.
    #[must_use]
    pub fn is_live(&self, number: u32) -> bool {
        self.live.iter().any(|principle| principle.number == number)
    }

    /// What `CP-<number>`, at `version` when given, names. A number the
    /// principles never defined is no citation ([`Resolved::Unknown`]); nor
    /// is a version past the principles' own.
    #[must_use]
    pub fn resolve(&self, number: &str, version: Option<&str>) -> Resolved {
        let Some(number) = frontmatter::positive(number) else {
            return Resolved::Unknown;
        };
        if let Some(version) = version {
            let at = frontmatter::positive(version);
            if at.is_none() || at > self.version {
                return Resolved::Unknown;
            }
        }
        if let Some(principle) = self
            .live
            .iter()
            .find(|principle| principle.number == number)
        {
            return Resolved::Live {
                number,
                title: principle.title.clone(),
            };
        }
        if !self.defines(number) {
            return Resolved::Unknown;
        }
        let mut into = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut queue = vec![number];
        while let Some(next) = queue.pop() {
            if !seen.insert(next) {
                continue;
            }
            if self.is_live(next) && next != number {
                into.insert(next);
            } else if let Some(retired) = self.retired.iter().find(|retired| retired.number == next)
            {
                queue.extend(retired.replaced_by.iter().copied());
            }
        }
        Resolved::Retired {
            number,
            into: into.into_iter().collect(),
        }
    }
}

/// One live principle.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Principle {
    /// `n` of `CP-n`.
    pub number: u32,
    /// Its title, without the closing full stop.
    pub title: String,
}

/// One retired principle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retired {
    /// `n` of `CP-n`.
    pub number: u32,
    /// The principles version that retired it, from `*Retired in vN.*`.
    pub retired_in: Option<u32>,
    /// Each principle that took it over, from `Replaced by CP-m.`.
    pub replaced_by: Vec<u32>,
}

/// What a `CP-n` citation names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// A live principle.
    Live {
        /// Its number.
        number: u32,
        /// Its title.
        title: String,
    },
    /// A retired principle, with the live principles it ends in; empty when
    /// none took it over.
    Retired {
        /// Its number.
        number: u32,
        /// The live principles that took it over, after every hop.
        into: Vec<u32>,
    },
    /// No principle: a number never defined (`CP-1252` names a code page) or
    /// a version the principles never had.
    Unknown,
}

/// The section of `principles.md` a line is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    /// Before the first `##` heading, or under another one.
    Other,
    /// `## Principles`.
    Live,
    /// `## Retired`.
    Retired,
}

/// The number written `CP-<digits>` in full, when it is one.
#[must_use]
pub fn parse_id(text: &str) -> Option<u32> {
    frontmatter::positive(text.strip_prefix("CP-")?)
}

/// Parse `principles.md`: the principles, and every problem as one line
/// (`principles_invalid`).
#[must_use]
pub fn parse(text: &str) -> (Principles, Vec<String>) {
    let mut problems = Vec::new();
    if frontmatter::is_unterminated(text) {
        problems.push(format!("{FILE}: frontmatter has no closing --- line"));
    }
    let fields = frontmatter::fields(text);
    let field = |key: &str| fields.get(key).filter(|value| !value.is_empty()).cloned();
    let title = field("title");
    if title.is_none() {
        problems.push(format!("{FILE}: frontmatter has no title"));
    }
    let version = field("version").and_then(|raw| frontmatter::positive(&raw));
    if version.is_none() {
        problems.push(format!(
            "{FILE}: frontmatter version is not a positive integer"
        ));
    }
    let status = field("status");
    if !matches!(status.as_deref(), Some("draft" | "active")) {
        problems.push(format!(
            "{FILE}: frontmatter status {:?} is not draft or active",
            status.as_deref().unwrap_or("")
        ));
    }
    let mut principles = Principles {
        title,
        version,
        status,
        ..Principles::default()
    };
    let mut section = Section::Other;
    let mut has_live_section = false;
    let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            section = match heading.trim() {
                "Principles" => {
                    has_live_section = true;
                    Section::Live
                }
                "Retired" => Section::Retired,
                _ => Section::Other,
            };
            continue;
        }
        if section == Section::Other || !line.starts_with("- **CP") {
            continue;
        }
        let Some((number, title, rest)) = bullet(line) else {
            problems.push(format!("{FILE}: {line:?} is not - **CP-n. <title>.**"));
            continue;
        };
        *seen.entry(number).or_default() += 1;
        if section == Section::Live {
            principles.live.push(Principle { number, title });
            continue;
        }
        let retired_in = rest
            .trim_start()
            .strip_prefix("*Retired in v")
            .and_then(|after| after.split_once(".*"))
            .and_then(|(digits, _)| frontmatter::positive(digits));
        if retired_in.is_none() {
            problems.push(format!(
                "CP-{number}: its retired bullet has no *Retired in vN.*"
            ));
        }
        let replaced_by = rest
            .split_once("Replaced by")
            .map(|(_, after)| {
                cite::read(after)
                    .principles
                    .iter()
                    .filter_map(|cited| frontmatter::positive(&cited.number))
                    .collect()
            })
            .unwrap_or_default();
        principles.retired.push(Retired {
            number,
            retired_in,
            replaced_by,
        });
    }
    if !has_live_section {
        problems.push(format!("{FILE}: has no ## Principles section"));
    }
    for (number, count) in seen.iter().filter(|(_, count)| **count > 1) {
        problems.push(format!(
            "CP-{number}: is defined {count} times; an id is never reused"
        ));
    }
    for retired in &principles.retired {
        for successor in retired
            .replaced_by
            .iter()
            .filter(|successor| !principles.defines(**successor))
        {
            problems.push(format!(
                "CP-{}: is replaced by CP-{successor}, which the principles do not define",
                retired.number
            ));
        }
    }
    (principles, problems)
}

/// Whether the changelog has an entry for the principles' version, given
/// its text.
#[must_use]
pub fn changelog_has(version: u32, changelog: &str) -> bool {
    rule::changelog_versions(changelog).contains(&version)
}

/// `(n, title, rest)` of a bullet `- **CP-n. <title>.**<rest>`.
fn bullet(line: &str) -> Option<(u32, String, &str)> {
    let rest = line.strip_prefix("- **CP-")?;
    let digits_end = rest.find(|character: char| !character.is_ascii_digit())?;
    let number = frontmatter::positive(&rest[..digits_end])?;
    let after = rest[digits_end..].strip_prefix('.')?;
    let (title, rest) = after.split_once("**")?;
    let title = title.trim().trim_end_matches('.').trim();
    (!title.is_empty()).then(|| (number, title.to_owned(), rest))
}
