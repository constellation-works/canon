//! Whether a vendored copy is intact, judged as its `check.sh` judges it,
//! from the files alone: every file matches `SHA256SUMS`, none is
//! unlisted, `check.sh` is there, and the instruction file holds the block.

use super::{CHECK, SUMS, checksum};
use crate::format::{Tree, standard_id};
use std::collections::BTreeSet;

/// What the check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Every file matches, and the block is there.
    Ok,
    /// A file differs, is missing or is unlisted, or the block is not there.
    Tampered,
    /// Neither `SHA256SUMS` nor `check.sh` is there: nothing to check against.
    NotChecked,
    /// Intact, in the layout vendored before format 1 (one file per standard).
    LegacyLayout,
}

/// The result: the state and every path that fails it, sorted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Integrity {
    /// What the check found.
    pub state: State,
    /// Each failing path, relative to the repository root.
    pub paths: Vec<String>,
}

/// Check `vendored`, the files under the adopter's `path`, against its own
/// `SHA256SUMS`; `block` says whether `instruction_file` holds the managed
/// block. Paths are reported beneath the repository root.
#[must_use]
pub fn check(vendored: &Tree, path: &str, instruction_file: &str, block: bool) -> Integrity {
    let has_sums = vendored.files.contains_key(SUMS);
    if !has_sums && !vendored.files.contains_key(CHECK) {
        return Integrity {
            state: State::NotChecked,
            paths: Vec::new(),
        };
    }
    let mut failing: BTreeSet<String> = BTreeSet::new();
    let listed = vendored.text(SUMS).map(|text| checksum::parse(&text));
    match &listed {
        None => {
            failing.insert(SUMS.to_owned());
        }
        Some(listed) => {
            for (name, digest) in listed {
                let matches = vendored
                    .files
                    .get(name)
                    .is_some_and(|file| checksum::digest(&file.bytes) == *digest);
                if !matches {
                    failing.insert(name.clone());
                }
            }
            for name in vendored.files.keys() {
                if name != SUMS && !listed.contains_key(name) {
                    failing.insert(name.clone());
                }
            }
        }
    }
    if !vendored.files.contains_key(CHECK) {
        failing.insert(CHECK.to_owned());
    }
    let mut paths: Vec<String> = failing
        .into_iter()
        .map(|name| format!("{path}/{name}"))
        .collect();
    if !block {
        paths.push(instruction_file.to_owned());
        paths.sort();
    }
    let state = if !paths.is_empty() {
        State::Tampered
    } else if legacy(vendored) {
        State::LegacyLayout
    } else {
        State::Ok
    };
    Integrity { state, paths }
}

/// Whether the copy holds standards only in the layout before format 1: a
/// `STD-nn-<slug>.md` file at its top, and no `STD-nn-<slug>/` directory.
fn legacy(vendored: &Tree) -> bool {
    let mut file = false;
    let mut directory = false;
    for name in vendored.files.keys() {
        match name.split_once('/') {
            Some((top, _)) => directory |= standard_id(top).is_some(),
            None => file |= name.strip_suffix(".md").and_then(standard_id).is_some(),
        }
    }
    file && !directory
}
