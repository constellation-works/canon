//! A stamp of paths in a working tree: each entry's kind, size and change
//! identity, read without its bytes, so two stamps differ after any write.

use super::error::classify;
use super::{Error, Worktree};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What every entry at and beneath some paths was when stamped: its kind,
/// its size and, on Unix, its device, inode and change time. Every write
/// through [`Worktree`] renames a new file into place, which gives the entry
/// a new inode and change time, and a removal or a creation changes the set,
/// so a stamp that compares equal to an earlier one means nothing was
/// written in between. An absent path has no entry; a link is stamped, not
/// followed; `.git` and `.DS_Store` are skipped, as [`Worktree::tree`] skips them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stamp(BTreeMap<String, Mark>);

impl Stamp {
    /// The first path, in order, whose entry differs between `self` and
    /// `earlier`, or that only one of them holds; `None` when they are equal.
    #[must_use]
    pub(crate) fn changed_since(&self, earlier: &Self) -> Option<String> {
        let mut paths: Vec<&String> = self.0.keys().chain(earlier.0.keys()).collect();
        paths.sort();
        paths
            .into_iter()
            .find(|path| self.0.get(*path) != earlier.0.get(*path))
            .cloned()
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

/// An entry's kind; a directory's size and times are left out, so a file
/// created and removed inside it again leaves its stamp as it was.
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
            let full = self.located(path)?;
            let meta = match std::fs::symlink_metadata(&full) {
                Ok(meta) => meta,
                Err(source)
                    if matches!(
                        source.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) =>
                {
                    continue;
                }
                Err(source) => return Err(classify(path, source)),
            };
            let directory = meta.is_dir();
            stamp.0.insert((*path).to_owned(), Mark::of(&meta));
            if directory {
                beneath(path, full, &mut stamp)?;
            }
        }
        Ok(stamp)
    }

    /// The absolute path of `path`, its last component allowed to be a link.
    pub(super) fn located(&self, path: &str) -> Result<PathBuf, Error> {
        match self.contained(path) {
            Ok(full) => Ok(full),
            Err(err @ Error::Link { .. }) => {
                let Some((parent, name)) = path.rsplit_once('/') else {
                    return Ok(self.root.join(path));
                };
                match self.contained(parent) {
                    Ok(full) => Ok(full.join(name)),
                    Err(_) => Err(err),
                }
            }
            Err(err) => Err(err),
        }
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
            let entry = entry.map_err(|source| Error::Io {
                path: shown.clone(),
                source,
            })?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.eq_ignore_ascii_case(".git") || name == ".DS_Store" {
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
            }
            stamp.0.insert(child, Mark::of(&meta));
        }
    }
    Ok(())
}
