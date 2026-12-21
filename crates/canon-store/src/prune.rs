//! Removes a recorded file only while it holds what canon wrote; imports no sibling modules.
//!
//! `cw_fs::remove` unlinks by name, so a file edited or replaced after a
//! check of that name would go with it. Here the file is first renamed to a
//! private name beside it, checked there against its recorded SHA-256, and
//! unlinked only on a match. The checked descriptor stays open across the
//! unlink and is read once more, so a write through a descriptor opened
//! before the rename is saved too. Anything else goes back to its own name,
//! never over a file written there since (STD-03 R29).
//!
//! The private name itself is trusted: a file another program puts there
//! during a removal can be lost. That is a recorded deviation from R29
//! (`docs/design/0-canon/4_decisions.md`, "Pruning an old diagnostic trusts
//! its private name").
//!
//! The one module of the store that names `std::fs`: `cw_fs` has no rename
//! that keeps the inode and no read of a held descriptor.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a removal that preserves concurrent edits needs a rename, a no-replace link and a \
        held descriptor, which cw_fs does not offer"
)]

use sha2::{Digest as _, Sha256};
#[cfg(test)]
use std::cell::Cell;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read as _, Seek as _};
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    /// The hook a test on this thread runs at each [`Step`] (STD-04 R6).
    static PROBE: Cell<Option<Probe>> = const { Cell::new(None) };
}

/// The most bytes read back to verify a file.
pub(crate) const READ_CAP: u64 = 4 * 1024 * 1024;

/// Suffix of the private name a file holds while it is verified and removed.
/// One left behind marks an interrupted removal, which the next call for the
/// same file finishes.
pub(crate) const ASIDE_EXT: &str = ".pruning";

/// A test's hook: the step reached and the file's name at that step.
#[cfg(test)]
pub(crate) type Probe = Box<dyn FnMut(Step, &Path)>;

/// A point in a removal where another process may act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Verified under its own name and not yet renamed.
    Checked,
    /// Renamed aside and not yet verified there.
    Moved,
    /// Verified aside and not yet unlinked.
    Verified,
}

/// What became of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pruned {
    /// It held what canon wrote and is gone, or it was gone already.
    Removed,
    /// It no longer held what canon wrote; its contents are at this path.
    Changed(PathBuf),
}

/// Remove the file at `path` while its SHA-256 is `digest`. The caller holds
/// the lock that serializes canon's own removals. `Err` says what failed
/// and, unless the unlink had already happened, where the file is kept.
pub(crate) fn remove_recorded(path: &Path, digest: &str) -> Result<Pruned, String> {
    let mut aside = path.as_os_str().to_owned();
    aside.push(ASIDE_EXT);
    let aside = PathBuf::from(aside);
    if !occupied(&aside)? {
        // A file already known to be kept is never moved.
        match cw_fs::read(path, cw_fs::Cap::bytes(READ_CAP)) {
            Ok(current) if hex_digest(&current) == digest => {}
            Ok(_) => return Ok(Pruned::Changed(path.to_path_buf())),
            Err(cw_fs::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(Pruned::Removed);
            }
            Err(err) => return Err(format!("could not verify: {err}; kept")),
        }
        reached(Step::Checked, path);
        match std::fs::rename(path, &aside) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Pruned::Removed),
            Err(err) => return Err(format!("could not remove: {err}; kept")),
        }
    }
    reached(Step::Moved, &aside);
    let mut held = match open_verified(&aside, digest) {
        Ok(Some(held)) => held,
        Ok(None) => return Ok(Pruned::Changed(put_back(&aside, path))),
        Err(err) => {
            let kept = put_back(&aside, path);
            return Err(format!(
                "could not verify: {err}; kept as {}",
                kept.display()
            ));
        }
    };
    reached(Step::Verified, &aside);
    let removal = cw_fs::remove(&aside);
    if let Err(err) = &removal
        && occupied(&aside).unwrap_or(true)
    {
        let kept = put_back(&aside, path);
        return Err(format!(
            "could not remove: {err}; kept as {}",
            kept.display()
        ));
    }
    let last = read_held(&mut held).map_err(|err| format!("could not verify removal: {err}"))?;
    if hex_digest(&last) != digest {
        return save_late_edit(path, &aside, &last).map(Pruned::Changed);
    }
    removal
        .map(|()| Pruned::Removed)
        .map_err(|err| format!("could not confirm removal: {err}"))
}

/// Lowercase hexadecimal SHA-256 of `bytes`.
pub(crate) fn hex_digest(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _infallible = write!(hex, "{byte:02x}");
    }
    hex
}

/// Whether anything, a link included, has the name `path`.
fn occupied(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("could not verify: {err}; kept")),
    }
}

/// The private regular file at `aside`, open, when its SHA-256 is `digest`.
fn open_verified(aside: &Path, digest: &str) -> Result<Option<File>, String> {
    // Refuses a link, a device or an open mode before anything is opened.
    cw_fs::inspect_file(aside).map_err(|err| err.to_string())?;
    let mut file = File::open(aside).map_err(|err| err.to_string())?;
    let length = file.metadata().map_err(|err| err.to_string())?.len();
    if length > READ_CAP {
        return Ok(None);
    }
    let bytes = read_held(&mut file).map_err(|err| err.to_string())?;
    Ok((hex_digest(&bytes) == digest).then_some(file))
}

/// Everything `file` holds now, bounded by its length at the call.
fn read_held(file: &mut File) -> io::Result<Vec<u8>> {
    file.rewind()?;
    let length = file.metadata()?.len();
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Give the file at `aside` its name `path` back without replacing anything
/// there, and return where it is now: still `aside` when that fails.
fn put_back(aside: &Path, path: &Path) -> PathBuf {
    // A link fails when the name is taken, where a rename would replace.
    if std::fs::hard_link(aside, path).is_err() {
        return aside.to_path_buf();
    }
    // Both names hold the file if this fails, so nothing is lost.
    let _second_name = std::fs::remove_file(aside);
    path.to_path_buf()
}

/// Write back `bytes`, which reached the file between its verification and
/// its unlink, at `path`, or at `aside` when `path` is taken.
fn save_late_edit(path: &Path, aside: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    if cw_fs::create_new(path, bytes).is_ok() {
        return Ok(path.to_path_buf());
    }
    cw_fs::create_new(aside, bytes)
        .map(|()| aside.to_path_buf())
        .map_err(|err| format!("could not restore an edit made during removal: {err}"))
}

/// Run this thread's probe, if a test installed one. Empty in production.
fn reached(step: Step, path: &Path) {
    #[cfg(test)]
    if let Some(mut probe) = PROBE.with(Cell::take) {
        probe(step, path);
        PROBE.with(|slot| slot.set(Some(probe)));
    }
    #[cfg(not(test))]
    let _ = (step, path);
}

/// Install `probe` on this thread; `None` clears it.
#[cfg(test)]
pub(crate) fn install_probe(probe: Option<Probe>) {
    PROBE.with(|slot| slot.set(probe));
}
