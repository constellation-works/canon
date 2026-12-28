//! Whether a vendored copy is intact, judged as its `check.sh` judges it,
//! from the files alone: every file matches `SHA256SUMS`, none is
//! unlisted, `check.sh` is there, `canon.lock` is the lock it was generated
//! with (when it names one), and the instruction file holds the block.
//!
//! Read from git objects, a link or a submodule has no bytes to hash, so
//! one in the copy always fails here, where `check.sh` would follow the
//! link: the judgement is stricter than the script's for such a copy,
//! which `sync` never writes.

use std::collections::BTreeSet;

use super::{CHECK, LOCK, SUMS, checksum};
use crate::format::{FileKind, Tree, standard_id};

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
    match vendored.text(SUMS).map(|text| checksum::parse(&text)) {
        None => {
            failing.insert(SUMS.to_owned());
        }
        Some(lines) => {
            let listed: BTreeSet<&str> = lines.iter().map(|line| line.path.as_str()).collect();
            for line in &lines {
                let Some(digest) = &line.digest else {
                    continue;
                };
                let matches = vendored.files.get(&line.path).is_some_and(|file| {
                    file.kind != FileKind::Other && checksum::digest(&file.bytes) == *digest
                });
                if !matches {
                    failing.insert(line.path.clone());
                }
            }
            for (name, file) in &vendored.files {
                let unlisted = name != SUMS && !listed.contains(name.as_str());
                if unlisted || file.kind == FileKind::Other {
                    failing.insert(name.clone());
                }
            }
        }
    }
    match vendored.files.get(CHECK) {
        None => {
            failing.insert(CHECK.to_owned());
        }
        Some(script) => {
            // A script that names the lock it was generated with fails a
            // different or missing one, as the script itself does.
            let bound = script
                .bytes
                .split(|byte| *byte == b'\n')
                .find_map(|line| line.strip_prefix(b"# canon-lock-sha256: "));
            if let Some(bound) = bound {
                let same = vendored
                    .files
                    .get(LOCK)
                    .is_some_and(|lock| checksum::digest(&lock.bytes).as_bytes() == bound);
                if !same {
                    failing.insert(LOCK.to_owned());
                }
            }
        }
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
