//! What a sync changed, for the reader of its PR (design §5.2 and §6.2):
//! the pins it had before, the changelog entries between the old pin and
//! the new one, the check scripts added, changed or removed, and the
//! deviations whose rule changed since the version they were decided
//! against. The same comparison tells `status` where an adopter's scripts
//! differ from the canon's.

use std::collections::{BTreeMap, BTreeSet};

use super::lock::{Lock, Unreadable};
use super::{LOCK, Standard};
use crate::format::adopt::parse_citation;
use crate::format::config::Deviation;
use crate::format::index;
use crate::format::{Tree, frontmatter, rule, standard_id};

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

/// How a check script differs between two trees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The new tree holds it and the old one does not.
    Added,
    /// Both hold it, with other bytes.
    Changed,
    /// The old tree holds it and the new one does not.
    Removed,
}

impl Change {
    /// Its stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Changed => "changed",
            Self::Removed => "removed",
        }
    }
}

/// A check script that differs between two trees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// Its path under the vendored directory.
    pub path: String,
    /// How it differs.
    pub change: Change,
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
            .and_then(|text| frontmatter::version(&frontmatter::fields(&text)));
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

/// The check scripts that differ between `old` and `new`: those `new` adds,
/// those whose bytes changed and those it no longer holds, by path.
#[must_use]
pub fn scripts(old: &Tree, new: &Tree) -> Vec<Script> {
    differ(old, new, |_| true)
}

/// The check scripts of the standards in `ids` that differ between an
/// adopter's vendored copy `adopter` and the canon's tree `canon`, by path:
/// a standard the adopter does not pin is not compared.
#[must_use]
pub fn drift(adopter: &Tree, canon: &Tree, ids: &BTreeSet<String>) -> Vec<Script> {
    differ(adopter, canon, |path| {
        path.split('/')
            .next()
            .and_then(standard_id)
            .is_some_and(|id| ids.contains(&id))
    })
}

/// The scripts at the paths `keep` accepts that differ between `old` and
/// `new`, in path order.
fn differ(old: &Tree, new: &Tree, keep: impl Fn(&str) -> bool) -> Vec<Script> {
    let paths: BTreeSet<&String> = old.files.keys().chain(new.files.keys()).collect();
    paths
        .into_iter()
        .filter(|path| is_script(path) && keep(path))
        .filter_map(|path| {
            let change = match (old.files.get(path), new.files.get(path)) {
                (None, Some(_)) => Change::Added,
                (Some(_), None) => Change::Removed,
                (Some(before), Some(after)) if before.bytes != after.bytes => Change::Changed,
                (Some(_) | None, Some(_) | None) => return None,
            };
            Some(Script {
                path: path.clone(),
                change,
            })
        })
        .collect()
}

/// Each deviation in `deviations` whose rule, in the standards vendored in
/// `new`, changed or was retired in a version after the one it cites.
#[must_use]
pub fn deviations(deviations: &[Deviation], standards: &[Standard], new: &Tree) -> Vec<Changed> {
    let until = new
        .text(LOCK)
        .and_then(|text| Lock::parse(&text).ok())
        .filter(|lock| lock.format == 2)
        .and_then(|lock| lock.renumbering)
        .map(|renumbering| renumbering.until)
        .unwrap_or_default();
    let mut changed = Vec::new();
    for deviation in deviations {
        let Some(citation) = parse_citation(&deviation.rule) else {
            continue;
        };
        let Some(decided) = citation.version else {
            continue;
        };
        if until
            .get(&citation.id)
            .is_some_and(|limit| decided <= *limit)
        {
            continue;
        }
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
        let last = [
            entry.added.version(),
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
