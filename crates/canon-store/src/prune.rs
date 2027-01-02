//! Removes a recorded file only while it holds what canon wrote; imports no sibling modules.
//!
//! `cw_fs::remove` unlinks by name, so a file edited or replaced after a
//! check of that name would go with it. Here the file is first renamed to a
//! private name beside it, checked there against its recorded SHA-256, and
//! unlinked only on a match of a second read, so an edit or a failed read
//! before the unlink keeps the file itself. The checked descriptor stays open
//! across the unlink and is read a last time, so a write through a descriptor
//! opened before the rename is copied back. Anything else goes back to its own
//! name, never over a file written there since (STD-03 R29). Every read and
//! copy holds a bounded amount in memory, however large the file has grown.
//!
//! The private name itself is trusted: a file another program puts there
//! during a removal can be lost. That is a recorded deviation from R29
//! (`docs/design/0-canon/4_decisions.md`, "Pruning an old diagnostic trusts
//! its private name").
//!
//! The one module of the store that names `std::fs`: it uses a plain
//! cross-platform `rename` to move the diagnostic to its private name, as
//! recorded by the STD-03 R29 deviation. `cw_fs::rename_new` is not a
//! substitute: it refuses a taken name and is available only on Linux/macOS
//! filesystems that support it. `symlink_metadata` checks name occupancy;
//! `hard_link` and `remove_file` restore the file without replacing a
//! concurrent file at its original name; and a held `std::fs::File` detects
//! late edits. Its initial reads, file creation and appends, and final removal
//! go through `cw_fs`.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "pruning needs a plain cross-platform rename, occupancy metadata, restoration links \
        and unlink, plus held reads; cw_fs does not offer all those semantics"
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
    /// Whether the next read of a held file on this thread fails.
    static FAIL_READ: Cell<bool> = const { Cell::new(false) };
}

/// The most bytes read back to verify a file.
pub(crate) const READ_CAP: u64 = 4 * 1024 * 1024;

/// The most bytes of a late edit held in memory while it is copied back.
const COPY_CHUNK: u64 = 64 * 1024;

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
    /// Verified aside and not yet read again.
    Verified,
    /// Read again aside and not yet unlinked.
    Rechecked,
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
            // Past the cap it cannot hold what canon wrote, as `still_holds` judges it.
            Ok(_) | Err(cw_fs::Error::TooLarge { .. }) => {
                return Ok(Pruned::Changed(path.to_path_buf()));
            }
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
    // Read again while the file still has a name: from here a failed read
    // or an edit, however large, keeps the file itself.
    match still_holds(&mut held, digest) {
        Ok(true) => {}
        Ok(false) => return Ok(Pruned::Changed(put_back(&aside, path))),
        Err(err) => {
            let kept = put_back(&aside, path);
            return Err(format!(
                "could not verify: {err}; kept as {}",
                kept.display()
            ));
        }
    }
    reached(Step::Rechecked, &aside);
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
    let unchanged =
        still_holds(&mut held, digest).map_err(|err| format!("could not verify removal: {err}"))?;
    if !unchanged {
        return save_late_edit(path, &aside, &mut held).map(Pruned::Changed);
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
    let unchanged = still_holds(&mut file, digest).map_err(|err| err.to_string())?;
    Ok(unchanged.then_some(file))
}

/// Whether `file` now holds at most [`READ_CAP`] bytes whose SHA-256 is
/// `digest`. It reads no more than one byte past the cap, however fast the
/// file grows.
fn still_holds(file: &mut File, digest: &str) -> io::Result<bool> {
    #[cfg(test)]
    if FAIL_READ.with(Cell::take) {
        return Err(io::Error::other("injected read failure"));
    }
    file.rewind()?;
    let mut bytes = Vec::new();
    file.take(READ_CAP + 1).read_to_end(&mut bytes)?;
    let within = u64::try_from(bytes.len()).is_ok_and(|length| length <= READ_CAP);
    Ok(within && hex_digest(&bytes) == digest)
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

/// Copy back what `held` holds, edited between its last read and its unlink:
/// to `path`, or to `aside` when `path` is taken.
fn save_late_edit(path: &Path, aside: &Path, held: &mut File) -> Result<PathBuf, String> {
    copy_held(held, aside)
        .map_err(|err| format!("could not restore an edit made during removal: {err}"))?;
    Ok(put_back(aside, path))
}

/// Create `to` holding what `held` holds, up to its length at the call so
/// that a file still growing ends the copy, one [`COPY_CHUNK`] at a time. A
/// failure after the first chunk leaves the part copied at `to`.
fn copy_held(held: &mut File, to: &Path) -> Result<(), String> {
    held.rewind().map_err(|err| err.to_string())?;
    let length = held.metadata().map_err(|err| err.to_string())?.len();
    let mut rest = held.take(length);
    let mut chunk = Vec::new();
    let mut next = |chunk: &mut Vec<u8>| {
        chunk.clear();
        (&mut rest)
            .take(COPY_CHUNK)
            .read_to_end(chunk)
            .map_err(|err| err.to_string())
    };
    next(&mut chunk)?;
    cw_fs::create_new(to, &chunk).map_err(|err| err.to_string())?;
    let partial = |err: String| format!("{err}; part of it is at {}", to.display());
    while next(&mut chunk).map_err(partial)? > 0 {
        cw_fs::append(to, &chunk).map_err(|err| partial(err.to_string()))?;
    }
    Ok(())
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

/// Make the next read of a held file on this thread fail.
#[cfg(test)]
pub(crate) fn fail_next_read() {
    FAIL_READ.with(|slot| slot.set(true));
}

/// Install `probe` on this thread; `None` clears it.
#[cfg(test)]
pub(crate) fn install_probe(probe: Option<Probe>) {
    PROBE.with(|slot| slot.set(probe));
}
