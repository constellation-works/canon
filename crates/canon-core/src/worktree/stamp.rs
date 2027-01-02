//! A stamp of paths in a working tree: each entry's kind, size and change
//! identity, read without its bytes, so two stamps differ after any write.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::PathBuf;

use super::error::classify;
use super::{Error, Worktree, is_skipped, metadata_if_present, plain_parts};

/// What every entry at and beneath some paths was when stamped: its kind,
/// its size and, on Unix, its device, inode and change time. Every write
/// through [`Worktree`] renames a new file into place, which gives the entry
/// a new inode and change time, and a removal or a creation changes the set,
/// so a stamp that compares equal to an earlier one means nothing was
/// written in between. Absent requested paths are recorded separately so
/// [`Worktree::changed_since`] detects when one appears; a link is stamped,
/// not followed; `.git` and `.DS_Store` are skipped, as [`Worktree::tree`]
/// skips them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stamp {
    entries: BTreeMap<String, Mark>,
    directories: BTreeMap<String, DirectoryMark>,
    absent: BTreeSet<String>,
}

impl Stamp {
    /// The first path, in order, whose entry differs between `self` and
    /// `earlier`, or that only one of them holds; `None` when they are equal.
    #[must_use]
    pub(crate) fn changed_since(&self, earlier: &Self) -> Option<String> {
        let mut paths: Vec<&String> = self.entries.keys().chain(earlier.entries.keys()).collect();
        paths.sort();
        paths
            .into_iter()
            .find(|path| self.entries.get(*path) != earlier.entries.get(*path))
            .cloned()
    }

    /// Whether `path` was absent when this stamp was taken.
    #[must_use]
    pub(crate) fn is_absent(&self, path: &str) -> bool {
        self.absent.contains(path)
    }
}

/// One entry's kind, size and change identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    kind: Kind,
    len: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl Mark {
    fn of(meta: &std::fs::Metadata) -> Self {
        let kind = if meta.is_dir() {
            Kind::Directory
        } else if meta.file_type().is_file() {
            Kind::File
        } else {
            Kind::Other
        };
        let directory = kind == Kind::Directory;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Self {
            kind,
            len: if directory { 0 } else { meta.len() },
            modified: if directory {
                None
            } else {
                meta.modified().ok()
            },
            #[cfg(unix)]
            device: meta.dev(),
            #[cfg(unix)]
            inode: meta.ino(),
            #[cfg(unix)]
            changed: if directory {
                (0, 0)
            } else {
                (meta.ctime(), meta.ctime_nsec())
            },
        }
    }
}

/// A directory's change identity, used when comparing a captured stamp
/// without walking its children again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirectoryMark {
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl DirectoryMark {
    fn of(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Self {
            modified: meta.modified().ok(),
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

/// An entry's kind; ordinary directory marks omit size and times, so a child
/// made and removed again leaves the tree's entry marks as they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Other,
}

impl Worktree {
    /// A stamp of each of `paths` and, for a directory, of everything
    /// beneath it. A path whose last component is a link is stamped as the
    /// link; a link above it is refused, as everywhere in the worktree.
    ///
    /// # Errors
    ///
    /// [`Error`] when a path leaves the root, crosses a link on the way, or
    /// an entry cannot be read.
    pub(crate) fn stamp(&self, paths: &[&str]) -> Result<Stamp, Error> {
        let mut stamp = Stamp::default();
        for path in paths {
            self.mark(path, &mut stamp, true)?;
        }
        super::probe::after_stamp(&self.root, paths);
        Ok(stamp)
    }

    /// A stamp of the entry at `path` alone: a directory there is marked but
    /// not read, so one whose contents cannot be listed stamps without error.
    /// Its own kind and change identity compare as in [`Self::stamp`], but a
    /// change beneath it is not seen, so a caller uses this only for an entry
    /// it refuses to read as a directory.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` leaves the root, crosses a link on the way, or
    /// its own entry cannot be read.
    pub(crate) fn stamp_entry(&self, path: &str) -> Result<Stamp, Error> {
        let mut stamp = Stamp::default();
        self.mark(path, &mut stamp, false)?;
        super::probe::after_stamp(&self.root, &[path]);
        Ok(stamp)
    }

    /// Compare a captured stamp with current entry metadata without
    /// traversing any directory. Directory change markers detect additions
    /// and removals; captured entries detect replacement or content writes;
    /// absent paths detect entries or linked parents that appear.
    pub(crate) fn changed_since(&self, earlier: &Stamp) -> Result<Option<String>, Error> {
        for (path, mark) in &earlier.entries {
            let EntryState::Present(current) = entry_state(self, path)? else {
                return Ok(Some(path.clone()));
            };
            if Mark::of(&current) != *mark {
                return Ok(Some(path.clone()));
            }
        }
        for (path, mark) in &earlier.directories {
            let EntryState::Present(current) = entry_state(self, path)? else {
                return Ok(Some(path.clone()));
            };
            if !current.is_dir() || DirectoryMark::of(&current) != *mark {
                return Ok(Some(path.clone()));
            }
        }
        for path in &earlier.absent {
            if !matches!(entry_state(self, path)?, EntryState::Absent) {
                return Ok(Some(path.clone()));
            }
        }
        Ok(None)
    }

    /// The absolute path of `path`, its last component allowed to be a link.
    pub(super) fn located(&self, path: &str) -> Result<PathBuf, Error> {
        self.reached(path, &plain_parts(path)?)
    }

    /// [`Self::located`] for a path a stamp recorded. A directory listing gave
    /// each name beneath the path that was asked for, so one holding a
    /// backslash or a control character, which [`Self::located`] refuses, is
    /// looked up again like any other.
    fn recorded(&self, path: &str) -> Result<PathBuf, Error> {
        let parts: Vec<&OsStr> = path.split('/').map(OsStr::new).collect();
        self.reached(path, &parts)
    }

    /// The absolute path of `path`, split into `parts`, with no link among
    /// them but perhaps the last.
    fn reached(&self, path: &str, parts: &[&OsStr]) -> Result<PathBuf, Error> {
        match self.unlinked(path, parts) {
            Ok(full) => Ok(full),
            Err(err @ Error::Link { .. }) => {
                let Some((name, above)) = parts.split_last() else {
                    return Err(err);
                };
                match self.unlinked(path, above) {
                    Ok(full) => Ok(full.join(name)),
                    Err(_) => Err(err),
                }
            }
            Err(err) => Err(err),
        }
    }

    /// Record the entry at `path` in `stamp`, and with `descend` every entry
    /// beneath it when it is a directory.
    fn mark(&self, path: &str, stamp: &mut Stamp, descend: bool) -> Result<(), Error> {
        let full = self.located(path)?;
        let Some(meta) = metadata_if_present(path, &full)? else {
            stamp.absent.insert(path.to_owned());
            return Ok(());
        };
        let directory = meta.is_dir();
        stamp.entries.insert(path.to_owned(), Mark::of(&meta));
        if directory {
            stamp
                .directories
                .insert(path.to_owned(), DirectoryMark::of(&meta));
            if descend {
                beneath(path, full, stamp)?;
            }
        }
        Ok(())
    }
}

/// Current state of a stamped path in the worktree.
enum EntryState {
    Absent,
    Changed,
    Present(std::fs::Metadata),
}

/// Metadata of a path a stamp recorded, without following a link at its
/// last component. A newly linked or non-directory parent compares as a change.
fn entry_state(worktree: &Worktree, path: &str) -> Result<EntryState, Error> {
    let full = match worktree.recorded(path) {
        Ok(full) => full,
        Err(Error::Link { .. } | Error::NotDirectory { .. }) => return Ok(EntryState::Changed),
        Err(err) => return Err(err),
    };
    match metadata_if_present(path, &full)? {
        Some(meta) => Ok(EntryState::Present(meta)),
        None => Ok(EntryState::Absent),
    }
}

/// Stamp every entry beneath the directory `full`, shown as `path`, without
/// following a link.
fn beneath(path: &str, full: PathBuf, stamp: &mut Stamp) -> Result<(), Error> {
    let mut pending = vec![(path.to_owned(), full)];
    while let Some((shown, dir)) = pending.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            // Gone since it was listed: the set is what it is when read.
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => return Err(classify(&shown, source)),
        };
        for entry in entries {
            let entry = entry.map_err(|cause| Error::Io {
                path: shown.clone(),
                cause,
            })?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if is_skipped(&name) {
                continue;
            }
            let child = format!("{shown}/{name}");
            let meta = match std::fs::symlink_metadata(entry.path()) {
                Ok(meta) => meta,
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => continue,
                Err(source) => return Err(classify(&child, source)),
            };
            if meta.is_dir() {
                pending.push((child.clone(), entry.path()));
                stamp
                    .directories
                    .insert(child.clone(), DirectoryMark::of(&meta));
            }
            stamp.entries.insert(child, Mark::of(&meta));
        }
    }
    Ok(())
}
