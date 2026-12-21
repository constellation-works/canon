//! Removes a recorded file only while it holds what canon wrote; imports no sibling modules.
//!
//! `cw_fs::remove` unlinks by name, so a file edited or replaced after a
//! check of that name would go with it. Here the file is first moved into a
//! private directory created for this removal alone, so the move finds no
//! other file at its destination. It is checked there against its recorded
//! SHA-256, and unlinked only on a match and while its name still leads to
//! the descriptor that was checked. That descriptor stays open across the
//! unlink and is read once more, so a write through a descriptor opened
//! before the move is saved too. Anything else goes back to its own name,
//! never over a file written there since (STD-03 R29).
//!
//! No system call unlinks by descriptor, so one gap remains: a file put
//! inside the private directory between the last look at a name and the call
//! that follows it.
//!
//! The one module of the store that names `std::fs`: `cw_fs` has no rename
//! that keeps the inode and no read of a held descriptor.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a removal that preserves concurrent edits needs a rename, an exclusive directory, a \
        no-replace link and a held descriptor, which cw_fs does not offer"
)]

use sha2::{Digest as _, Sha256};
#[cfg(test)]
use std::cell::Cell;
use std::fmt::Write as _;
use std::fs::{File, Metadata};
use std::io::{self, Read as _, Seek as _};
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    /// The hook a test on this thread runs at each [`Step`] (STD-04 R6).
    static PROBE: Cell<Option<Probe>> = const { Cell::new(None) };
}

/// The most bytes read back to verify a file.
pub(crate) const READ_CAP: u64 = 4 * 1024 * 1024;

/// Suffix of the name a changed file is kept under when its own is taken.
/// Earlier versions also verified a file under this name, so one found while
/// the file's own name is free is an interrupted removal, which the next call
/// for the same file finishes.
pub(crate) const ASIDE_EXT: &str = ".pruning";

/// Suffix of the private directory a file is moved into while it is verified
/// and removed. One left behind marks an interrupted removal, which the next
/// call for the same file finishes.
pub(crate) const CLAIM_EXT: &str = ".pruning.d";

/// A test's hook: the step reached and the name the next call acts on.
#[cfg(test)]
pub(crate) type Probe = Box<dyn FnMut(Step, &Path)>;

/// A point in a removal where another process may act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Verified under its own name, with no private directory yet.
    Checked,
    /// The private directory exists and the file is not yet moved into it.
    Claimed,
    /// Moved into the private directory and not yet verified there.
    Moved,
    /// Verified in the private directory and not yet unlinked.
    Verified,
    /// Linked back under a public name, with its private name still there.
    PutBack,
}

/// The names one file may have during its removal.
struct Names {
    /// Its own name.
    path: PathBuf,
    /// Where it is kept when `path` is taken.
    aside: PathBuf,
    /// The private directory of this removal.
    claim: PathBuf,
    /// The file inside `claim`.
    held: PathBuf,
}

impl Names {
    fn of(path: &Path) -> Self {
        let beside = |suffix: &str| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        };
        let claim = beside(CLAIM_EXT);
        let held = claim.join(path.file_name().unwrap_or_default());
        Self {
            path: path.to_path_buf(),
            aside: beside(ASIDE_EXT),
            claim,
            held,
        }
    }

    /// Give the file at `held` a public name without replacing anything, and
    /// return where it is now: still `held` when both names are taken.
    fn put_back(&self) -> PathBuf {
        for name in [&self.path, &self.aside] {
            // A link fails when the name is taken, where a rename would replace.
            if std::fs::hard_link(&self.held, name).is_err() {
                continue;
            }
            reached(Step::PutBack, &self.held);
            // Both names hold the file if this fails, so nothing is lost.
            if same_entry(&self.held, name) {
                let _second_name = std::fs::remove_file(&self.held);
            }
            self.drop_claim();
            return name.clone();
        }
        self.held.clone()
    }

    /// Remove the private directory. One that still holds anything stays.
    fn drop_claim(&self) {
        let _not_empty = std::fs::remove_dir(&self.claim);
    }

    /// Write back `bytes`, which reached the file between its verification
    /// and its unlink, at `path`, or at `aside` when `path` is taken.
    fn save_late_edit(&self, bytes: &[u8]) -> Result<PathBuf, String> {
        if cw_fs::create_new(&self.path, bytes).is_ok() {
            return Ok(self.path.clone());
        }
        cw_fs::create_new(&self.aside, bytes)
            .map(|()| self.aside.clone())
            .map_err(|err| format!("could not restore an edit made during removal: {err}"))
    }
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
    let names = Names::of(path);
    // A private directory that holds the file is an interrupted removal.
    let resumed = cw_fs::inspect_dir(&names.claim)
        .map_err(|err| format!("could not verify: {err}; kept"))?
        && occupied(&names.held)?;
    if !resumed && let Some(done) = move_into_claim(&names, digest)? {
        return Ok(done);
    }
    reached(Step::Moved, &names.held);
    let mut held = match open_verified(&names.held, digest) {
        Ok(Some(held)) => held,
        Ok(None) => return Ok(Pruned::Changed(names.put_back())),
        Err(err) => {
            return Err(format!(
                "could not verify: {err}; kept as {}",
                names.put_back().display()
            ));
        }
    };
    reached(Step::Verified, &names.held);
    // The name must still lead to the descriptor that was verified: another
    // file there is not canon's to delete.
    let replaced = match is_open_as(&held, &names.held) {
        Ok(true) => match std::fs::remove_file(&names.held) {
            Ok(()) => None,
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(not_removed(&names, &err)),
        },
        Ok(false) => Some(names.put_back()),
        // Someone else removed the name.
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(not_removed(&names, &err)),
    };
    names.drop_claim();
    let last = read_held(&mut held).map_err(|err| format!("could not verify removal: {err}"))?;
    let late_edit = if hex_digest(&last) == digest {
        None
    } else {
        Some(names.save_late_edit(&last)?)
    };
    if let Some(kept) = replaced.or(late_edit) {
        return Ok(Pruned::Changed(kept));
    }
    sync_parent(path).map_err(|err| format!("could not confirm removal: {err}"))?;
    Ok(Pruned::Removed)
}

/// Move the file into a private directory created here, or say what became
/// of it when there is nothing to move.
fn move_into_claim(names: &Names, digest: &str) -> Result<Option<Pruned>, String> {
    // An empty directory left by an interrupted removal goes first, so the
    // one used below is always new.
    names.drop_claim();
    let source = if !occupied(&names.path)? && is_regular(&names.aside) {
        &names.aside
    } else {
        // A file already known to be kept is never moved.
        match cw_fs::read(&names.path, cw_fs::Cap::bytes(READ_CAP)) {
            Ok(current) if hex_digest(&current) == digest => {}
            Ok(_) => return Ok(Some(Pruned::Changed(names.path.clone()))),
            Err(cw_fs::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(Some(Pruned::Removed));
            }
            Err(err) => return Err(format!("could not verify: {err}; kept")),
        }
        &names.path
    };
    reached(Step::Checked, &names.path);
    create_private_dir(&names.claim)
        .map_err(|err| format!("could not create {}: {err}; kept", names.claim.display()))?;
    reached(Step::Claimed, &names.held);
    if occupied(&names.held)? {
        return Err(format!(
            "could not remove: another file is at {}; both kept",
            names.held.display()
        ));
    }
    match std::fs::rename(source, &names.held) {
        Ok(()) => Ok(None),
        Err(err) => {
            names.drop_claim();
            if err.kind() == io::ErrorKind::NotFound {
                return Ok(Some(Pruned::Removed));
            }
            Err(format!("could not remove: {err}; kept"))
        }
    }
}

/// Put the file back after a failed unlink and say where it is.
fn not_removed(names: &Names, err: &io::Error) -> String {
    format!(
        "could not remove: {err}; kept as {}",
        names.put_back().display()
    )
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

/// Whether `path` names a regular file, not a link to one.
fn is_regular(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

/// Create the owner-only directory `path`; fails when the name is taken.
fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Whether the entry `path`, not followed when it is a link, is `file`.
fn is_open_as(file: &File, path: &Path) -> io::Result<bool> {
    Ok(same_file(
        &file.metadata()?,
        &std::fs::symlink_metadata(path)?,
    ))
}

/// Whether both names are the same entry. A name that cannot be read is not.
fn same_entry(left: &Path, right: &Path) -> bool {
    match (
        std::fs::symlink_metadata(left),
        std::fs::symlink_metadata(right),
    ) {
        (Ok(left), Ok(right)) => same_file(&left, &right),
        (Err(_), _) | (_, Err(_)) => false,
    }
}

/// Whether both describe one file: the same inode on the same device.
#[cfg(unix)]
fn same_file(left: &Metadata, right: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    (left.dev(), left.ino()) == (right.dev(), right.ino())
}

/// Identity cannot be proven here, so every file is kept.
#[cfg(not(unix))]
fn same_file(_left: &Metadata, _right: &Metadata) -> bool {
    false
}

/// Flush the directory that holds `path`, so a removal survives a crash. A
/// filesystem that cannot flush a directory is tolerated, as `cw_fs` does.
fn sync_parent(path: &Path) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    match File::open(parent)?.sync_all() {
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        flushed => flushed,
    }
}

/// The private regular file at `held`, open, when its SHA-256 is `digest`.
fn open_verified(held: &Path, digest: &str) -> Result<Option<File>, String> {
    // Refuses a link, a device or an open mode before anything is opened.
    cw_fs::inspect_file(held).map_err(|err| err.to_string())?;
    let mut file = File::open(held).map_err(|err| err.to_string())?;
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
