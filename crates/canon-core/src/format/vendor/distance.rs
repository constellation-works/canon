//! How far a pin is from the canon: the one measure `status` and `check`
//! report, from the pinned version, the canon's version and whether the
//! standard's git trees match.

use crate::format::config::Adopt;
use crate::format::frontmatter::Binds;
use crate::format::index::State;

/// How far a pin is from the canon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distance {
    /// The canon has the pinned version, byte for byte.
    Current,
    /// The canon has a later version.
    Behind,
    /// A later version changes only parts that do not bind this repository.
    Inapplicable,
    /// The canon has the pinned version with other bytes: an editorial
    /// change, which carries no version.
    Editorial,
    /// The canon has an earlier version.
    Ahead,
    /// The canon has no such standard.
    Missing,
    /// The canon has the standard, but its version cannot be read.
    Unreadable,
}

impl Distance {
    /// Its stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Inapplicable => "inapplicable",
            Self::Behind => "behind",
            Self::Editorial => "editorial",
            Self::Ahead => "ahead",
            Self::Missing => "missing",
            Self::Unreadable => "unreadable",
        }
    }
}

/// What the canon holds for a pinned standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// No such standard.
    Missing,
    /// The standard, with a version that cannot be read.
    Unreadable,
    /// The standard at this version.
    Version(u32),
}

impl Found {
    /// The version, when there is one.
    #[must_use]
    pub fn version(self) -> Option<u32> {
        match self {
            Self::Version(version) => Some(version),
            Self::Missing | Self::Unreadable => None,
        }
    }
}

/// A part's binding metadata and the normative facts of the rules and
/// principles that this repository sees at one version.
#[derive(PartialEq, Eq)]
struct Projection {
    parts: std::collections::BTreeMap<String, PartBinding>,
    entries: std::collections::BTreeMap<String, EntryBinding>,
}

#[derive(PartialEq, Eq)]
struct PartBinding {
    binds: Binds,
    applies: Option<Vec<String>>,
    status: String,
}

#[derive(PartialEq, Eq)]
struct EntryBinding {
    part: String,
    changed: Option<u32>,
    state: State,
}

/// The distance of a pin at `pinned` from what the canon holds, `found`.
/// `same_tree` says whether the pinned tree id equals the canon's; it
/// matters only when the versions are equal, and `None` (no tree was
/// pinned, or it was not compared) reads as current.
#[must_use]
pub fn measure(pinned: u32, found: Found, same_tree: Option<bool>) -> Distance {
    match found {
        Found::Missing => Distance::Missing,
        Found::Unreadable => Distance::Unreadable,
        Found::Version(version) if version > pinned => Distance::Behind,
        Found::Version(version) if version < pinned => Distance::Ahead,
        Found::Version(_) => match same_tree {
            Some(false) => Distance::Editorial,
            Some(true) | None => Distance::Current,
        },
    }
}

/// Whether both readable format 2 trees impose the same obligations.
pub(crate) fn unchanged(
    old: &crate::format::Tree,
    new: &crate::format::Tree,
    id: &str,
    adopt: &Adopt,
    names: &[String],
) -> bool {
    project(old, id, adopt, names)
        .zip(project(new, id, adopt, names))
        .is_some_and(|(old, new)| old == new)
}

fn project(
    tree: &crate::format::Tree,
    id: &str,
    adopt: &Adopt,
    names: &[String],
) -> Option<Projection> {
    use crate::format::lint::adopter;
    use crate::format::{frontmatter, index, part, vocabulary};
    use std::collections::BTreeMap;
    let (vocabulary, problems) = vocabulary::parse(&tree.text(vocabulary::FILE)?);
    if !problems.is_empty() {
        return None;
    }
    let adopt = &adopt.canonical_parts(&vocabulary);
    let keys = adopter::profile_in_effect(adopt, &vocabulary, names);
    let directory = super::select(tree, &[id.to_owned()]).ok()?.pop()?.directory;
    let facts = index::parse_facts(&tree.text(&format!("{directory}/rules.toml"))?).ok()?;
    let parts = part::parts(tree, &directory, &format!("{id}.md"));
    let common = parts.first()?;
    common.status.as_ref()?;
    let common_binds = part::applies(common, id, adopt, &keys);
    let mut snapshot = Projection {
        parts: BTreeMap::new(),
        entries: BTreeMap::new(),
    };
    for part in &parts {
        let status = part.status.clone()?;
        if !common_binds || !part::applies(part, id, adopt, &keys) {
            continue;
        }
        let name = part.name();
        snapshot.parts.insert(
            name.to_owned(),
            PartBinding {
                binds: frontmatter::binds(&part.text).ok()?,
                applies: frontmatter::items(&part.text, "applies"),
                status,
            },
        );
        for bullet in &part.rules {
            let entry = facts.rules.get(&bullet.number)?;
            if facts.reach.get(&bullet.number)?.subgroup != part.key {
                return None;
            }
            snapshot.entries.insert(
                format!("R{}", bullet.number),
                EntryBinding {
                    part: name.to_owned(),
                    changed: entry.changed.as_ref().map(|stamp| stamp.version),
                    state: entry.state,
                },
            );
        }
        for bullet in &part.principles {
            let entry = facts.principles.get(&bullet.number)?;
            if entry.subgroup != part.key {
                return None;
            }
            snapshot.entries.insert(
                format!("P{}", bullet.number),
                EntryBinding {
                    part: name.to_owned(),
                    changed: entry.changed.as_ref().map(|stamp| stamp.version),
                    state: entry.state,
                },
            );
        }
    }
    Some(snapshot)
}
