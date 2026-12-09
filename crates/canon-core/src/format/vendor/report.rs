//! What a sync changed, for the reader of its PR (design §5.2 and §6.2):
//! the pins it had before, the changelog entries between the old pin and
//! the new one, the check scripts added or changed, and the deviations
//! whose rule changed since the version they were decided against.

use super::lock::{Lock, Unreadable};
use super::{LOCK, Standard};
use crate::format::adopt::parse_citation;
use crate::format::config::Deviation;
use crate::format::index::{self, Stamp};
use crate::format::{Tree, frontmatter, rule, standard_id};
use std::collections::BTreeMap;

/// One changelog entry between the pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// `STD-nn`.
    pub id: String,
    /// The version it is for.
    pub version: u32,
    /// Its text.
    pub text: String,
}

/// A check script a sync adds or changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// Its path under the vendored directory.
    pub path: String,
    /// Whether it is new; otherwise its bytes changed.
    pub added: bool,
}

/// A deviation whose rule changed since it was decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    /// The rule as the deviation cites it.
    pub rule: String,
    /// Where the decision is.
    pub decision: String,
    /// The version the rule last changed in.
    pub version: u32,
}

/// The pins `old`, the vendored directory before a sync, holds: from its
/// `canon.lock`, or, without one (or with one that is not a lock), from
/// each standard's rules file in either layout.
///
/// # Errors
///
/// The format found when the lock is of one this tool does not read: the
/// pins are never taken from other data then.
pub fn pins(old: &Tree) -> Result<BTreeMap<String, u32>, i64> {
    match old.text(LOCK).map(|text| Lock::parse(&text)) {
        Some(Ok(lock)) => Ok(lock
            .standard
            .into_iter()
            .map(|pin| (pin.id, pin.version))
            .collect()),
        Some(Err(Unreadable::FormatUnsupported(found))) => Err(found),
        Some(Err(Unreadable::Invalid(_))) | None => Ok(versions(old)),
    }
}

/// The version each standard in `tree` declares in its rules file, in
/// either layout; a `canon.lock` is not consulted.
#[must_use]
pub fn versions(tree: &Tree) -> BTreeMap<String, u32> {
    let mut found = BTreeMap::new();
    for path in tree.files.keys() {
        let (id, file) = match path.split_once('/') {
            Some((directory, rest)) => match standard_id(directory) {
                Some(id) if rest == format!("{id}.md") => (id, path),
                Some(_) | None => continue,
            },
            None => match path.strip_suffix(".md").and_then(standard_id) {
                Some(id) => (id, path),
                None => continue,
            },
        };
        let version = tree
            .text(file)
            .and_then(|text| frontmatter::fields(&text).get("version").cloned())
            .and_then(|raw| frontmatter::positive(&raw));
        if let Some(version) = version {
            found.insert(id, version);
        }
    }
    found
}

/// The changelog entries of `standards` (vendored in `new`) above their
/// pin in `before` and up to their new version, in id then version order.
#[must_use]
pub fn changelog(before: &BTreeMap<String, u32>, standards: &[Standard], new: &Tree) -> Vec<Entry> {
    let mut entries = Vec::new();
    for standard in standards {
        let Some(old) = before.get(&standard.id).copied() else {
            continue;
        };
        if standard.version <= old {
            continue;
        }
        let Some(text) = new.text(&format!("{}/CHANGELOG.md", standard.directory)) else {
            continue;
        };
        let mut releases: Vec<_> = rule::releases(&text)
            .into_iter()
            .filter(|release| old < release.version && release.version <= standard.version)
            .collect();
        releases.sort_by_key(|release| release.version);
        entries.extend(releases.into_iter().map(|release| Entry {
            id: standard.id.clone(),
            version: release.version,
            text: release.text,
        }));
    }
    entries
}

/// The check scripts in `new` that `old` lacks or holds other bytes for.
#[must_use]
pub fn scripts(old: &Tree, new: &Tree) -> Vec<Script> {
    new.files
        .iter()
        .filter(|(path, _)| is_script(path))
        .filter_map(|(path, file)| match old.files.get(path) {
            None => Some(Script {
                path: path.clone(),
                added: true,
            }),
            Some(before) if before.bytes != file.bytes => Some(Script {
                path: path.clone(),
                added: false,
            }),
            Some(_) => None,
        })
        .collect()
}

/// Each deviation in `deviations` whose rule, in the standards vendored in
/// `new`, changed or was retired in a version after the one it cites.
#[must_use]
pub fn deviations(deviations: &[Deviation], standards: &[Standard], new: &Tree) -> Vec<Changed> {
    let mut changed = Vec::new();
    for deviation in deviations {
        let Some(citation) = parse_citation(&deviation.rule) else {
            continue;
        };
        let Some(decided) = citation.version else {
            continue;
        };
        let Some(standard) = standards.iter().find(|known| known.id == citation.id) else {
            continue;
        };
        let Some(entry) = new
            .text(&format!("{}/rules.toml", standard.directory))
            .and_then(|text| index::parse_facts(&text).ok().map(|facts| facts.rules))
            .and_then(|parsed| parsed.get(&citation.rule).cloned())
        else {
            continue;
        };
        let added = match entry.added {
            Stamp::Known(dated) => Some(dated.version),
            Stamp::Unknown(_) => None,
        };
        let last = [
            added,
            entry.changed.map(|dated| dated.version),
            entry.retired.map(|dated| dated.version),
        ]
        .into_iter()
        .flatten()
        .max();
        if let Some(version) = last.filter(|version| *version > decided) {
            changed.push(Changed {
                rule: deviation.rule.clone(),
                decision: deviation.decision.clone(),
                version,
            });
        }
    }
    changed
}

/// Whether `path` is a standard's check script, `STD-nn-<slug>/checks/*.sh` or `*.py`.
fn is_script(path: &str) -> bool {
    let mut parts = path.split('/');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(directory), Some("checks"), Some(name), None)
            if standard_id(directory).is_some() && index::is_script_name(name)
    )
}
