//! What `status` decides from what it read: each pin's distance from the
//! canon, and the normative changes since the last upkeep pass.

use std::collections::BTreeMap;

use super::{Pin, Standard};
use crate::format::vendor::distance::{self, Found};

/// One pin as the adopter's copy records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Recorded {
    /// `STD-nn`.
    pub(super) id: String,
    /// The version pinned.
    pub(super) version: u32,
    /// The tree id pinned; `None` without a lock, or an empty one.
    pub(super) tree: Option<String>,
}

/// Each recorded pin against the canon's `standards`.
pub(super) fn pins(recorded: Vec<Recorded>, standards: &[Standard]) -> Vec<Pin> {
    recorded
        .into_iter()
        .map(|pin| {
            let found = standards.iter().find(|standard| standard.id == pin.id);
            let held = found.map_or(Found::Missing, |standard| {
                standard.version.map_or(Found::Unreadable, Found::Version)
            });
            let canon = held.version();
            let same_tree = pin
                .tree
                .as_deref()
                .zip(found)
                .map(|(tree, standard)| tree == standard.tree);
            let distance = distance::measure(pin.version, held, same_tree);
            Pin {
                id: pin.id,
                pinned: pin.version,
                canon,
                distance,
            }
        })
        .collect()
}

/// The normative changes between `then`, the versions at the last pass,
/// and `now`: each standard's version bumps since, a standard added since
/// counting its whole version and one removed or lowered counting none.
pub(crate) fn changes(now: &BTreeMap<String, u32>, then: &BTreeMap<String, u32>) -> u32 {
    now.iter()
        .map(|(id, version)| version.saturating_sub(then.get(id).copied().unwrap_or(0)))
        .fold(0, u32::saturating_add)
}
