//! Reads and writes a repository's working tree beneath a root; imports format.
//!
//! The one module of the core that names `std::fs` (STD-02 R47: a canon's
//! working tree is the core's subject, so finding and reading it live with
//! its parsing). The root is handed in by the caller from composition; this
//! module reads no environment and discovers no root (STD-02 R3).
//!
//! Containment is the boundary (STD-05): a path is root-relative, made of
//! plain components, and no component of it may be a symbolic link, on a
//! read or a write. A write goes to a temporary file in the same directory
//! and is renamed over the target, keeping the target's mode, or giving a new
//! file the mode the caller names.
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the working-tree adapter, the core's one file module (STD-02 R47)"
)]

use crate::format::{File, FileKind, Tree};
use cw_base::Kind;
#[cfg(test)]
use std::cell::Cell;
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The most bytes one file may hold when read.
pub const FILE_CAP: u64 = 4 << 20;

/// The most bytes one [`Worktree::tree`] may hold in all.
pub const TREE_CAP: u64 = 64 << 20;

/// Distinguishes the temporary files of concurrent writes in one process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Test-only predicate selecting paths whose undo removal should fail.
#[cfg(test)]
pub(crate) type UndoCleanupProbe = fn(&Path) -> bool;

// A unit test on this thread replaces the linked target after the link and
// before rollback unlinks it, or supplies the post-link failure. Production
// builds omit both. They are thread-local so another test cannot observe
// them (STD-04 R6).
#[cfg(test)]
thread_local! {
    static AFTER_LINK: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
    static POST_LINK_ERROR: Cell<Option<std::io::Error>> = const { Cell::new(None) };
    static UNDO_CLEANUP_FAILURE: Cell<Option<UndoCleanupProbe>> = const { Cell::new(None) };
    static BEFORE_COMPARE: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
    static AFTER_COMPARE: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    static SYNC_FAILS_AT: Cell<Option<u32>> = const { Cell::new(None) };
}

/// A repository's working tree, beneath an absolute root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    root: PathBuf,
}

impl Worktree {
    /// A working tree beneath `root`, which composition resolved.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Take the worktree's exclusive advisory lock without waiting.
    /// The directory inode stays the same when a file beneath it is
    /// created or replaced, and aliases of the root share the lock.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another writer holds the lock, or [`Error`]
    /// when the directory cannot be opened or locked.
    pub(crate) fn hold_root(&self) -> Result<RootLock, Error> {
        let path = self.root.display().to_string();
        // The trailing component requires a directory even when the
        // supplied root is a regular file or a special file.
        let dir =
            std::fs::File::open(self.root.join(".")).map_err(|source| classify(&path, source))?;
        match dir.try_lock() {
            Ok(()) => Ok(RootLock { _dir: dir }),
            Err(std::fs::TryLockError::WouldBlock) => Err(Error::Busy {
                path,
                holder: lock_holder(&dir),
            }),
            Err(std::fs::TryLockError::Error(source)) => Err(Error::Io { path, source }),
        }
    }

    /// The root as an absolute path with every link resolved, for a tool
    /// that needs a physical root (git's discovery ceiling).
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the root does not exist or cannot be resolved.
    pub fn resolved(&self) -> Result<PathBuf, Error> {
        std::fs::canonicalize(&self.root).map_err(|source| Error::Io {
            path: self.root.display().to_string(),
            source,
        })
    }

    /// The absolute `path` relative to the resolved root, `""` for the root
    /// itself: its deepest part that exists is resolved, links and all, and
    /// the rest kept as written. `None` when it is not beneath the root, or
    /// the part that does not exist holds a `..` or `.` segment.
    #[must_use]
    pub fn relative(&self, path: &Path) -> Option<String> {
        let root = self.resolved().ok()?;
        let mut existing = path;
        let mut rest = Vec::new();
        let base = loop {
            match std::fs::canonicalize(existing) {
                Ok(found) => break found,
                Err(_) => {
                    rest.push(existing.file_name()?);
                    existing = existing.parent()?;
                }
            }
        };
        let mut full = base;
        for part in rest.iter().rev() {
            full.push(part);
        }
        let inside = full.strip_prefix(&root).ok()?;
        inside.to_str().map(ToOwned::to_owned)
    }

    /// A stable name for the root's resolved path: 16 hex digits of its
    /// 64-bit FNV-1a hash over the path's own bytes, the same across builds
    /// and across every spelling of the root, for naming the data-directory
    /// lock of work on it. The hash reads the path's bytes as they are, so
    /// roots that differ only in bytes that are not UTF-8 are no longer folded
    /// into one name; a UTF-8 root hashes as it always has.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the root does not exist or cannot be resolved.
    pub fn lock_key(&self) -> Result<String, Error> {
        let resolved = self.resolved()?;
        let hash = resolved
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        Ok(format!("{hash:016x}"))
    }

    /// Whether the root holds a `.git` entry of its own (a directory, or a
    /// linked worktree's file), so git need not search for a repository.
    #[must_use]
    pub fn holds_git(&self) -> bool {
        std::fs::symlink_metadata(self.root.join(".git")).is_ok()
    }

    /// The path `path` names once a symbolic link at its last component is
    /// followed, link after link, so a caller writes through a link and
    /// keeps it (design §5.1: a symlinked instruction file is followed and
    /// kept). The path itself when it is no link or names nothing.
    ///
    /// # Errors
    ///
    /// [`Error::OutsideRoot`] when a link's target is absolute or leaves
    /// the root; [`Error::Link`] when a directory on the way is a link or
    /// the chain is longer than 40 links; [`Error`] when a check fails.
    pub fn follow(&self, path: &str) -> Result<String, Error> {
        let mut current = path.to_owned();
        for _ in 0..40 {
            let parent = current
                .rsplit_once('/')
                .map(|(parent, _)| parent.to_owned());
            if let Some(parent) = &parent {
                self.contained(parent)?;
            }
            let full = self.root.join(&current);
            let is_link = match std::fs::symlink_metadata(&full) {
                Ok(meta) => meta.file_type().is_symlink(),
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => false,
                Err(source) => return Err(classify(&current, source)),
            };
            if !is_link {
                self.contained(&current)?;
                return Ok(current);
            }
            let target = std::fs::read_link(&full).map_err(|source| classify(&current, source))?;
            let outside = || Error::OutsideRoot {
                path: format!("{current} -> {}", target.display()),
            };
            let target = target.to_str().ok_or_else(outside)?;
            if target.starts_with('/') {
                return Err(outside());
            }
            let mut parts: Vec<&str> = parent
                .as_deref()
                .map_or_else(Vec::new, |parent| parent.split('/').collect());
            for part in target.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        parts.pop().ok_or_else(outside)?;
                    }
                    part => parts.push(part),
                }
            }
            if parts.is_empty() {
                return Err(outside());
            }
            current = parts.join("/");
        }
        Err(Error::Link {
            path: path.to_owned(),
            component: "a chain of more than 40 links".to_owned(),
        })
    }

    /// The bytes of the regular file at `path`.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, names no
    /// regular file, is too large, or cannot be read.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        let full = self.contained(path)?;
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::NotFound {
                    path: path.to_owned(),
                });
            }
            Err(source) => {
                return Err(Error::Io {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        if !meta.file_type().is_file() {
            return Err(Error::NotRegular {
                path: path.to_owned(),
            });
        }
        if meta.len() > FILE_CAP {
            return Err(Error::TooLarge {
                path: path.to_owned(),
            });
        }
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        let file = std::fs::File::open(&full).map_err(io)?;
        let mut bytes = Vec::new();
        file.take(FILE_CAP + 1)
            .read_to_end(&mut bytes)
            .map_err(io)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > FILE_CAP {
            return Err(Error::TooLarge {
                path: path.to_owned(),
            });
        }
        Ok(bytes)
    }

    /// Every file beneath the directory `path` (`""` for the root), keyed
    /// relative to it. A link is listed as [`FileKind::Other`] and never
    /// followed, and so is a name holding a backslash or a control
    /// character; `.git` and
    /// `.DS_Store` are skipped.
    ///
    /// # Errors
    ///
    /// [`Error`] when the directory leaves the root, crosses a link, is
    /// missing, or a file under it cannot be read.
    pub fn tree(&self, path: &str) -> Result<Tree, Error> {
        let base = if path.is_empty() {
            self.root.clone()
        } else {
            self.contained(path)?
        };
        let mut tree = Tree::default();
        let mut total: u64 = 0;
        let mut pending = vec![String::new()];
        while let Some(rel) = pending.pop() {
            let dir = if rel.is_empty() {
                base.clone()
            } else {
                base.join(&rel)
            };
            let shown = join(path, &rel);
            let entries = std::fs::read_dir(&dir).map_err(|source| classify(&shown, source))?;
            for entry in entries {
                let entry = entry.map_err(|source| Error::Io {
                    path: shown.clone(),
                    source,
                })?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    return Err(Error::NameInvalid {
                        path: shown.clone(),
                    });
                };
                if name.eq_ignore_ascii_case(".git") || name == ".DS_Store" {
                    continue;
                }
                let child = join(&rel, &name);
                let kind = entry.file_type().map_err(|source| Error::Io {
                    path: join(path, &child),
                    source,
                })?;
                let plain = !name.contains('\\') && !name.chars().any(char::is_control);
                if kind.is_dir() && plain {
                    pending.push(child);
                } else if kind.is_file() && plain {
                    let bytes = self.read(&join(path, &child))?;
                    total += u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                    if total > TREE_CAP {
                        let path = if path.is_empty() { "." } else { path };
                        return Err(Error::TooLarge {
                            path: path.to_owned(),
                        });
                    }
                    let executable = is_executable(&entry.path());
                    let kind = if executable {
                        FileKind::Executable
                    } else {
                        FileKind::Regular
                    };
                    tree.files.insert(child, File { kind, bytes });
                } else {
                    tree.files.insert(
                        child,
                        File {
                            kind: FileKind::Other,
                            bytes: Vec::new(),
                        },
                    );
                }
            }
        }
        Ok(tree)
    }

    /// Whether anything (a file, a directory, a link) is at `path`.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link on the way,
    /// or the check fails.
    pub fn exists(&self, path: &str) -> Result<bool, Error> {
        let full = match self.contained(path) {
            Ok(full) => full,
            Err(err @ Error::Link { .. }) => {
                // The link is the last component when its parent holds none.
                let parent = path.rsplit_once('/').map(|(parent, _)| parent);
                return match parent {
                    None => Ok(true),
                    Some(parent) if self.contained(parent).is_ok() => Ok(true),
                    Some(_) => Err(err),
                };
            }
            Err(err) => return Err(err),
        };
        self.exists_at(path, &full)
    }

    /// Whether a path exists, refusing a symbolic link at any component.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, or the check fails.
    pub(crate) fn exists_unlinked(&self, path: &str) -> Result<bool, Error> {
        let full = self.contained(path)?;
        self.exists_at(path, &full)
    }

    /// Make the root a directory: create it, with its parents, when nothing
    /// is there, and return whether it was created. A symbolic link is refused.
    ///
    /// # Errors
    ///
    /// [`Error::Link`] when the root is a link, [`Error::NotDirectory`] when
    /// it is anything but a directory; [`Error::Io`] when it cannot be created.
    pub fn make_root(&self) -> Result<bool, Error> {
        let root = self.root.display().to_string();
        let normalized: PathBuf = self.root.components().collect();
        match std::fs::symlink_metadata(&normalized) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(&self.root)
                    .map_err(|source| Error::Io { path: root, source })?;
                Ok(true)
            }
            Err(source) => Err(Error::Io { path: root, source }),
            Ok(meta) if meta.file_type().is_symlink() => Err(Error::Link {
                component: normalized
                    .file_name()
                    .map_or_else(|| root.clone(), |name| name.to_string_lossy().into_owned()),
                path: root,
            }),
            Ok(meta) if meta.is_dir() => Ok(false),
            Ok(_) => Err(Error::NotDirectory { path: root }),
        }
    }

    /// Remove the root and everything beneath it. Only for a root this run
    /// created with [`Worktree::make_root`], to undo it.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the removal fails.
    pub fn remove_root(&self) -> Result<(), Error> {
        std::fs::remove_dir_all(&self.root).map_err(|source| Error::Io {
            path: self.root.display().to_string(),
            source,
        })
    }

    /// Create the directory `path` and any missing parents beneath the root,
    /// one level at a time, so a link planted on the way is refused rather
    /// than followed. A directory already there is kept. Returns the
    /// outermost directory created, if any, so a caller can undo it.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, names a file,
    /// or the creation fails.
    pub fn create_dir(&self, path: &str) -> Result<Option<String>, Error> {
        self.contained(path)?;
        let mut created = None;
        let mut prefix = String::new();
        for part in path.split('/') {
            prefix = join(&prefix, part);
            let full = self.root.join(&prefix);
            match std::fs::create_dir(&full) {
                Ok(()) => {
                    created.get_or_insert_with(|| prefix.clone());
                    continue;
                }
                Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(source) => return Err(classify(&prefix, source)),
            }
            match std::fs::symlink_metadata(&full) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(Error::Link {
                        path: path.to_owned(),
                        component: part.to_owned(),
                    });
                }
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err(Error::NotDirectory { path: prefix }),
                Err(source) => return Err(classify(&prefix, source)),
            }
        }
        Ok(created)
    }

    /// Create the directory `path`, whose parent must already exist, and
    /// fail when anything is already at `path`. Unlike
    /// [`Worktree::create_dir`], an existing directory is never kept, so the
    /// caller owns what it created and nothing already there is touched.
    ///
    /// # Errors
    ///
    /// [`Error::Exists`] when anything is at `path`; otherwise [`Error`]
    /// when the path leaves the root, crosses a link, or the creation fails.
    pub(crate) fn create_new_dir(&self, path: &str) -> Result<(), Error> {
        let full = self.contained(path)?;
        match std::fs::create_dir(&full) {
            Ok(()) => Ok(()),
            Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(Error::Exists {
                    path: path.to_owned(),
                })
            }
            Err(source) => Err(classify(path, source)),
        }
    }

    /// Rename the directory `from` to `to`, which must not exist, and make
    /// the rename durable.
    ///
    /// # Errors
    ///
    /// [`Error`] when either path leaves the root or crosses a link, `to`
    /// is already there, or the rename fails.
    pub fn rename_dir(&self, from: &str, to: &str) -> Result<(), Error> {
        let source_dir = self.contained(from)?;
        let target = self.contained(to)?;
        if self.exists(to)? {
            return Err(Error::Exists {
                path: to.to_owned(),
            });
        }
        std::fs::rename(&source_dir, &target).map_err(|source| classify(to, source))?;
        let parent = target.parent().ok_or_else(|| Error::OutsideRoot {
            path: to.to_owned(),
        })?;
        sync_dir(parent).map_err(|source| Error::Io {
            path: to.to_owned(),
            source,
        })
    }

    /// Remove the directory `path` and everything beneath it; nothing there
    /// is not a failure.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, names
    /// something other than a directory, or the removal fails.
    pub fn remove_dir(&self, path: &str) -> Result<(), Error> {
        let full = self.contained(path)?;
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_dir() => {
                std::fs::remove_dir_all(&full).map_err(|source| classify(path, source))
            }
            Ok(_) => Err(Error::NotDirectory {
                path: path.to_owned(),
            }),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(classify(path, source)),
        }
    }

    /// Whether `path` is a directory, not following a link at its end;
    /// `false` when nothing is there or a component above it is a file.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, or the
    /// check fails.
    pub fn is_dir(&self, path: &str) -> Result<bool, Error> {
        let full = self.contained(path)?;
        match std::fs::symlink_metadata(&full) {
            Ok(meta) => Ok(meta.is_dir()),
            Err(source)
                if matches!(
                    source.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(false)
            }
            Err(source) => Err(classify(path, source)),
        }
    }

    /// Remove the directory `path` if it is empty, and return whether it
    /// was removed; a directory that holds anything, or nothing there, is
    /// left as it is.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, or the
    /// removal fails for another reason.
    pub fn prune_dir(&self, path: &str) -> Result<bool, Error> {
        let full = self.contained(path)?;
        match std::fs::remove_dir(&full) {
            Ok(()) => Ok(true),
            Err(source)
                if matches!(
                    source.kind(),
                    std::io::ErrorKind::NotFound
                        | std::io::ErrorKind::DirectoryNotEmpty
                        | std::io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(false)
            }
            Err(source) => Err(classify(path, source)),
        }
    }

    /// Remove the regular file `path`; nothing there is not a failure.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, names
    /// something other than a regular file, or the removal fails.
    pub fn remove_file(&self, path: &str) -> Result<(), Error> {
        let full = self.contained(path)?;
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_file() => {
                std::fs::remove_file(&full).map_err(|source| classify(path, source))
            }
            Ok(_) => Err(Error::NotRegular {
                path: path.to_owned(),
            }),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(classify(path, source)),
        }
    }

    /// Write `bytes` to `path`: a replaced file keeps its mode, a new one
    /// takes `mode`. The parent directory must exist.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, names
    /// something other than a regular file, or the write fails.
    pub fn write(&self, path: &str, bytes: &[u8], mode: Mode) -> Result<(), Error> {
        let full = self.contained(path)?;
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        let permissions = match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_file() => Some(kept_permissions(&meta)),
            Ok(_) => {
                return Err(Error::NotRegular {
                    path: path.to_owned(),
                });
            }
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => new_permissions(mode),
            Err(source) => return Err(classify(path, source)),
        };
        let (parent, temp, _file) = staged(&full, path, permissions, bytes)?;
        let result = std::fs::rename(&temp, &full).and_then(|()| sync_dir(parent));
        if result.is_err() {
            let _ignored = std::fs::remove_file(&temp);
        }
        result.map_err(io)
    }

    /// Replace the regular file `path` with `bytes`, keeping its mode, only
    /// while it still holds `expected`, the bytes the caller read and
    /// changed. The new file is staged first; the current bytes are read
    /// again just before the rename to detect changes since the caller's
    /// read. The compare and rename are separate calls. Cooperating
    /// callers hold their owning lock through the read and write.
    ///
    /// # Errors
    ///
    /// [`Error::Changed`] when the file no longer holds `expected`;
    /// otherwise [`Error`] as for [`Worktree::write`], or when the file is
    /// gone.
    pub fn replace_unchanged(
        &self,
        path: &str,
        expected: &[u8],
        bytes: &[u8],
    ) -> Result<(), Error> {
        let full = self.contained(path)?;
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        let meta = std::fs::symlink_metadata(&full).map_err(|source| classify(path, source))?;
        if !meta.file_type().is_file() {
            return Err(Error::NotRegular {
                path: path.to_owned(),
            });
        }
        let (parent, temp, _file) = staged(&full, path, Some(kept_permissions(&meta)), bytes)?;
        before_compare(&full);
        let current = self.read(path);
        let unchanged = matches!(&current, Ok(now) if now.as_slice() == expected);
        if !unchanged {
            let _ignored = std::fs::remove_file(&temp);
            return match current {
                Ok(_) | Err(Error::NotFound { .. }) => Err(Error::Changed {
                    path: path.to_owned(),
                }),
                Err(other) => Err(other),
            };
        }
        #[cfg(test)]
        if let Some(probe) = AFTER_COMPARE.with(Cell::take) {
            probe();
        }
        let result = std::fs::rename(&temp, &full).and_then(|()| sync_dir(parent));
        if result.is_err() {
            let _ignored = std::fs::remove_file(&temp);
        }
        result.map_err(io)
    }

    /// Write `bytes` to the new file `path`, with `mode`, never replacing
    /// anything: the file appears whole, or not at all when something is
    /// already there. The parent directory must exist.
    ///
    /// # Errors
    ///
    /// [`Error::Exists`] when anything is at `path`; otherwise [`Error`]
    /// when the path leaves the root, crosses a link, or the write fails. If
    /// a step after the link fails, that link is removed only while the path
    /// still names the file this call linked; a replacement is left in place.
    /// When that cleanup also fails, [`Error::Undo`] keeps the post-link
    /// failure, each cleanup failure, and any path that may still be present.
    pub fn create(&self, path: &str, bytes: &[u8], mode: Mode) -> Result<(), Error> {
        let full = self.contained(path)?;
        // `_open` stays open until this call returns: while it is open the
        // inode in `identity` cannot be freed and handed to a replacement,
        // so rollback never mistakes a peer's new file for the one linked here.
        let (parent, temp, _open) = staged(&full, path, new_permissions(mode), bytes)?;
        let identity = match file_identity(&temp) {
            Ok(identity) => identity,
            Err(source) => {
                let _ignored = std::fs::remove_file(&temp);
                return Err(Error::Io {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        // A hard link, unlike a rename, refuses a target that exists. The
        // link and the temp share `identity` until the name is replaced.
        let linked = std::fs::hard_link(&temp, &full);
        match linked {
            Ok(()) => {
                if let Some(source) = take_post_link_error() {
                    return Err(undo_create(path, &full, &temp, parent, identity, source));
                }
                if let Err(source) = std::fs::remove_file(&temp) {
                    return Err(undo_create(path, &full, &temp, parent, identity, source));
                }
                match sync_dir(parent) {
                    Ok(()) => Ok(()),
                    Err(source) => Err(undo_create(path, &full, &temp, parent, identity, source)),
                }
            }
            Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ignored = std::fs::remove_file(&temp);
                Err(Error::Exists {
                    path: path.to_owned(),
                })
            }
            Err(source) => {
                let _ignored = std::fs::remove_file(&temp);
                Err(classify(path, source))
            }
        }
    }

    /// Check an already contained path for an entry.
    fn exists_at(&self, path: &str, full: &Path) -> Result<bool, Error> {
        match std::fs::symlink_metadata(full) {
            Ok(_) => Ok(true),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(classify(path, source)),
        }
    }

    /// The absolute path of `path`, once it is checked to be plain
    /// components beneath the root with no link among them.
    fn contained(&self, path: &str) -> Result<PathBuf, Error> {
        let outside = || Error::OutsideRoot {
            path: path.to_owned(),
        };
        if path.is_empty() || path.contains('\\') || path.chars().any(char::is_control) {
            return Err(outside());
        }
        let mut parts = Vec::new();
        for part in path.split('/') {
            if part.is_empty() || part == "." || part == ".." || part.eq_ignore_ascii_case(".git") {
                return Err(outside());
            }
            let mut components = Path::new(part).components();
            let (Some(Component::Normal(normal)), None) = (components.next(), components.next())
            else {
                return Err(outside());
            };
            parts.push(normal);
        }
        let mut full = self.root.clone();
        let mut exists = true;
        for part in parts {
            full.push(part);
            if !exists {
                continue;
            }
            match std::fs::symlink_metadata(&full) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(Error::Link {
                        path: path.to_owned(),
                        component: part.to_string_lossy().into_owned(),
                    });
                }
                Ok(_) => {}
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => exists = false,
                Err(source) => return Err(classify(path, source)),
            }
        }
        Ok(full)
    }
}

/// Holds the worktree lock until dropped, even across replacement renames.
#[derive(Debug)]
#[must_use = "the lock is released as soon as it is dropped"]
pub(crate) struct RootLock {
    _dir: std::fs::File,
}

impl Drop for RootLock {
    fn drop(&mut self) {
        // A concurrently forked child can briefly inherit this open file
        // description before exec closes it; release the lock explicitly.
        let _ = self._dir.unlock();
    }
}

/// The mode a new file takes; a replaced file keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `0644`.
    Plain,
    /// `0755`.
    Executable,
}

/// Why a working-tree access failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The path is empty, absolute, or holds `.`, `..` or a root.
    #[error("{path:?}: not a plain path beneath the root")]
    OutsideRoot {
        /// The path as given.
        path: String,
    },
    /// A component of the path is a symbolic link.
    #[error("{path}: {component} is a symbolic link, which is never followed")]
    Link {
        /// The path as given.
        path: String,
        /// The component that is a link.
        component: String,
    },
    /// The path names a directory, a device or anything but a regular file.
    #[error("{path}: not a regular file")]
    NotRegular {
        /// The path as given.
        path: String,
    },
    /// The file is larger than [`FILE_CAP`], or a tree past [`TREE_CAP`].
    #[error("{path}: larger than the read cap")]
    TooLarge {
        /// The path as given.
        path: String,
    },
    /// The path names a file, or anything but a directory, where a
    /// directory is needed.
    #[error("{path}: not a directory")]
    NotDirectory {
        /// The path as given.
        path: String,
    },
    /// Something is already at the path a rename would create.
    #[error("{path}: already exists")]
    Exists {
        /// The path as given.
        path: String,
    },
    /// Nothing is at the path.
    #[error("{path}: no such file")]
    NotFound {
        /// The path as given.
        path: String,
    },
    /// A name under the directory is not UTF-8, so it cannot be listed.
    #[error("{path}: holds a name that is not UTF-8")]
    NameInvalid {
        /// The directory as given.
        path: String,
    },
    /// The operating system refused or failed.
    #[error("{path}: {source}")]
    Io {
        /// The path as given.
        path: String,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The file changed since the caller read it, so the write was refused.
    #[error("{path}: changed since it was read; nothing was written, so run the command again")]
    Changed {
        /// The path as given.
        path: String,
    },
    /// Another writer holds the worktree lock.
    #[error("{path}: another writer holds the worktree lock; run the command again")]
    Busy {
        /// The worktree root as given.
        path: String,
        /// Process reported by the operating system, if available.
        holder: Option<u32>,
    },
    /// A new file was linked, a later step failed, and undoing that link
    /// also failed. `cause` is the later step. `cleanup` names every failed
    /// undo step by the path it touched. `remaining` lists paths that may
    /// still be present.
    #[error(
        "{cause}; cleanup failed: {cleanup_text}; may remain: {remaining_text}",
        cleanup_text = show_cleanup(cleanup),
        remaining_text = show_remaining(remaining)
    )]
    Undo {
        /// The post-link failure, named with the destination path.
        cause: Box<Error>,
        /// Each cleanup failure, in the order attempted.
        cleanup: Vec<Error>,
        /// Paths that may still be present, relative to the root.
        remaining: Vec<String>,
    },
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::OutsideRoot { .. } => "path_outside_root",
            Self::Link { .. } => "path_link",
            Self::NotRegular { .. } => "path_not_regular",
            Self::NotDirectory { .. } => "path_not_directory",
            Self::Exists { .. } => "path_exists",
            Self::TooLarge { .. } => "file_too_large",
            Self::NotFound { .. } => "file_not_found",
            Self::NameInvalid { .. } => "path_name_invalid",
            Self::Io { .. } => "io_failed",
            Self::Undo { .. } => "create_undo_failed",
            Self::Changed { .. } | Self::Busy { .. } => "concurrent_edit",
        }
    }

    /// How the failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::OutsideRoot { .. }
            | Self::Link { .. }
            | Self::NotRegular { .. }
            | Self::NotDirectory { .. }
            | Self::Exists { .. }
            | Self::TooLarge { .. }
            | Self::NameInvalid { .. } => Kind::Refused,
            Self::NotFound { .. } => Kind::NotFound,
            Self::Changed { .. } | Self::Busy { .. } => Kind::Busy,
            Self::Io { .. } | Self::Undo { .. } => Kind::Io,
        }
    }

    /// The path and operating-system error, when this is [`Error::Io`].
    #[cfg(test)]
    #[must_use]
    pub(crate) fn io(&self) -> Option<(&str, &std::io::Error)> {
        match self {
            Self::Io { path, source } => Some((path.as_str(), source)),
            Self::OutsideRoot { .. }
            | Self::Link { .. }
            | Self::NotRegular { .. }
            | Self::TooLarge { .. }
            | Self::NotDirectory { .. }
            | Self::Exists { .. }
            | Self::NotFound { .. }
            | Self::NameInvalid { .. }
            | Self::Changed { .. }
            | Self::Busy { .. }
            | Self::Undo { .. } => None,
        }
    }

    /// The post-link failure, each cleanup failure, and any path that may
    /// remain, when this is a failed create-undo. Any other error is
    /// returned unchanged, with no cleanup.
    #[must_use]
    pub(crate) fn into_create_undo(self) -> (Self, Vec<Self>, Vec<String>) {
        match self {
            Self::Undo {
                cause,
                cleanup,
                remaining,
            } => (*cause, cleanup, remaining),
            other @ (Self::OutsideRoot { .. }
            | Self::Link { .. }
            | Self::NotRegular { .. }
            | Self::TooLarge { .. }
            | Self::NotDirectory { .. }
            | Self::Exists { .. }
            | Self::NotFound { .. }
            | Self::NameInvalid { .. }
            | Self::Changed { .. }
            | Self::Busy { .. }
            | Self::Io { .. }) => (other, Vec::new(), Vec::new()),
        }
    }
}

impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        Self::new(err.kind(), err.code(), err)
    }
}

/// Device and inode of the file [`Worktree::create`] linked.
///
/// On a platform with no stable file identity the struct is empty, and
/// rollback still unlinks the target by name.
#[derive(Clone, Copy)]
struct FileIdentity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
}

/// Best-effort diagnostic only: Linux exposes flock owners by device and inode.
/// The lock may change while this is read; the kernel lock remains authoritative.
#[cfg(target_os = "linux")]
fn lock_holder(dir: &std::fs::File) -> Option<u32> {
    use std::io::BufRead as _;
    use std::os::unix::fs::MetadataExt as _;
    let metadata = dir.metadata().ok()?;
    let device = metadata.dev();
    let major = ((device >> 8) & 0xfff) | ((device >> 32) & 0xffff_f000);
    let minor = (device & 0xff) | ((device >> 12) & 0xffff_ff00);
    let entries = std::io::BufReader::new(std::fs::File::open("/proc/locks").ok()?);
    for line in entries.lines().map_while(Result::ok) {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.len() < 6 || fields[1] != "FLOCK" || fields[3] != "WRITE" {
            continue;
        }
        let mut key = fields[5].split(':');
        let parsed = key
            .next()
            .and_then(|part| u64::from_str_radix(part, 16).ok())
            .zip(
                key.next()
                    .and_then(|part| u64::from_str_radix(part, 16).ok()),
            )
            .zip(key.next().and_then(|part| part.parse::<u64>().ok()));
        if parsed == Some(((major, minor), metadata.ino())) {
            return fields[4].parse::<u32>().ok().filter(|pid| *pid != 0);
        }
    }
    None
}

/// Platforms without a directory-lock owner query leave the holder unknown.
#[cfg(not(target_os = "linux"))]
fn lock_holder(_dir: &std::fs::File) -> Option<u32> {
    None
}

/// A synced temporary file beside `full` holding `bytes`, with
/// `permissions` when given, its parent directory, and the open file. A
/// failure removes the temporary file.
///
/// Holding the open file keeps its inode allocated after every name for it
/// is gone, so an identity taken from it cannot be reused by a later file.
fn staged<'full>(
    full: &'full Path,
    path: &str,
    permissions: Option<std::fs::Permissions>,
    bytes: &[u8],
) -> Result<(&'full Path, PathBuf, std::fs::File), Error> {
    let parent = full.parent().ok_or_else(|| Error::OutsideRoot {
        path: path.to_owned(),
    })?;
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(".canon-{}-{counter}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|source| classify(path, source))?;
    let result = (|| {
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(bytes)?;
        file.sync_all()
    })();
    match result {
        Ok(()) => Ok((parent, temp, file)),
        Err(source) => {
            let _ignored = std::fs::remove_file(&temp);
            Err(Error::Io {
                path: path.to_owned(),
                source,
            })
        }
    }
}

/// An OS error on `path`, named by what it means for the caller.
fn classify(path: &str, source: std::io::Error) -> Error {
    let kind = source.kind();
    let path = path.to_owned();
    if kind == std::io::ErrorKind::NotFound {
        Error::NotFound { path }
    } else if kind == std::io::ErrorKind::NotADirectory || kind == std::io::ErrorKind::IsADirectory
    {
        Error::NotRegular { path }
    } else {
        Error::Io { path, source }
    }
}

/// Make a rename in `dir` durable (STD-03 R5).
#[cfg(unix)]
fn sync_dir(dir: &Path) -> std::io::Result<()> {
    if let Some(injected) = injected_sync_failure() {
        return Err(injected);
    }
    std::fs::File::open(dir)?.sync_all()
}

/// The failure a test injected for this directory sync, if this is the one
/// it counted down to. Always `None` in production.
fn injected_sync_failure() -> Option<std::io::Error> {
    #[cfg(test)]
    {
        let fails = SYNC_FAILS_AT.with(|slot| match slot.get() {
            Some(1) => {
                slot.set(None);
                true
            }
            Some(left) => {
                slot.set(Some(left - 1));
                false
            }
            None => false,
        });
        if fails {
            return Some(std::io::Error::other("injected directory sync failure"));
        }
    }
    None
}

/// Directory sync is not available on this platform.
#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Remove a newly linked target and its staged name after a post-link
/// failure, syncing the directory again so the undo is durable when possible.
///
/// The target is removed only while it is still `identity`. A missing,
/// replaced or unreadable name is kept (STD-03 R29). The staged name is
/// always removed; it is a unique name this call created. The returned
/// error keeps `cause`. When cleanup fails, it also names each cleanup
/// failure and every path that may still be present.
fn undo_create(
    path: &str,
    full: &Path,
    temp: &Path,
    parent: &Path,
    identity: FileIdentity,
    cause: std::io::Error,
) -> Error {
    before_rollback(full);
    let mut cleanup = Vec::new();
    let mut remaining = Vec::new();
    let target_cleanup = match undo_cleanup_failure(full) {
        Some(source) => Err(source),
        None => remove_if_owned(full, identity),
    };
    if let Err(source) = target_cleanup {
        cleanup.push(Error::Io {
            path: path.to_owned(),
            source,
        });
        remaining.push(path.to_owned());
    }
    let temp_cleanup = match undo_cleanup_failure(temp) {
        Some(source) => Err(source),
        None => remove_ignoring_missing(temp),
    };
    if let Err(source) = temp_cleanup {
        let staged = staged_label(path, temp);
        cleanup.push(Error::Io {
            path: staged.clone(),
            source,
        });
        remaining.push(staged);
    }
    if let Err(source) = sync_dir(parent) {
        cleanup.push(Error::Io {
            path: parent_label(path),
            source,
        });
    }
    let cause = Error::Io {
        path: path.to_owned(),
        source: cause,
    };
    if cleanup.is_empty() {
        return cause;
    }
    Error::Undo {
        cause: Box::new(cause),
        cleanup,
        remaining,
    }
}

/// The directory of `path`, or `.` when the file sits at the root.
fn parent_label(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => dir.to_owned(),
        _ => ".".to_owned(),
    }
}

/// The staged file's name in the same directory as `path`.
fn staged_label(path: &str, temp: &Path) -> String {
    let name = temp
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => format!("{dir}/{name}"),
        _ => name,
    }
}

/// Each cleanup failure, separated for the error text.
fn show_cleanup(cleanup: &[Error]) -> String {
    let mut text = String::new();
    for (index, error) in cleanup.iter().enumerate() {
        if index > 0 {
            text.push_str("; ");
        }
        text.push_str(&error.to_string());
    }
    text
}

/// Paths that may remain, or `none` when cleanup left nothing uncertain.
fn show_remaining(remaining: &[String]) -> String {
    if remaining.is_empty() {
        "none".to_owned()
    } else {
        remaining.join(", ")
    }
}

/// Run this thread's test probe, if one was installed. Empty in production.
#[cfg(test)]
fn before_rollback(full: &Path) {
    AFTER_LINK.with(|slot| {
        if let Some(probe) = slot.get() {
            probe(full);
        }
    });
}

#[cfg(not(test))]
fn before_rollback(_full: &Path) {}

/// Run this thread's compare probe, if one was installed: a test edits the
/// file here, after the replacement is staged and before it is compared.
/// Empty in production.
#[cfg(test)]
fn before_compare(full: &Path) {
    BEFORE_COMPARE.with(|slot| {
        if let Some(probe) = slot.get() {
            probe(full);
        }
    });
}

#[cfg(not(test))]
fn before_compare(_full: &Path) {}

/// Install `probe` to run before [`Worktree::replace_unchanged`] compares
/// on this thread. `None` clears it. Only a test calls this.
#[cfg(test)]
pub(crate) fn install_before_compare(probe: Option<fn(&Path)>) {
    BEFORE_COMPARE.with(|slot| slot.set(probe));
}

/// Run `probe` once after this thread's next successful replacement
/// comparison and before its rename.
#[cfg(test)]
pub(crate) fn install_after_compare(probe: impl FnOnce() + 'static) {
    AFTER_COMPARE.with(|slot| slot.set(Some(Box::new(probe))));
}

/// The post-link failure a test injected for the next link, if any.
fn take_post_link_error() -> Option<std::io::Error> {
    #[cfg(test)]
    {
        POST_LINK_ERROR.with(Cell::take)
    }
    #[cfg(not(test))]
    {
        None
    }
}

/// A test's synthetic refusal, if one was installed for this undo path.
fn undo_cleanup_failure(path: &Path) -> Option<std::io::Error> {
    #[cfg(test)]
    {
        if UNDO_CLEANUP_FAILURE.with(|slot| slot.get().is_some_and(|fails| fails(path))) {
            return Some(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected undo cleanup failure",
            ));
        }
    }
    #[cfg(not(test))]
    let _ = path;
    None
}

/// Install `probe` for the next failed-create rollback on this thread.
/// `None` clears it. Only a test calls this.
#[cfg(test)]
pub(crate) fn install_after_link(probe: Option<fn(&Path)>) {
    AFTER_LINK.with(|slot| slot.set(probe));
}

/// Make the next successful link fail with `source` before its staged name
/// is removed, so rollback runs. `None` clears it. Only a test calls this.
#[cfg(test)]
pub(crate) fn fail_next_create_after_link(source: Option<std::io::Error>) {
    POST_LINK_ERROR.with(|slot| slot.set(source));
}

/// Fail the `nth` directory sync from now on this thread (1 is the next),
/// once: the rename before it has happened. `None` clears it. Only a test
/// calls this.
#[cfg(test)]
pub(crate) fn fail_sync_at(nth: Option<u32>) {
    SYNC_FAILS_AT.with(|slot| slot.set(nth));
}

/// Refuse undo removals selected by `fails`. `None` clears the test hook.
#[cfg(test)]
pub(crate) fn fail_undo_cleanup_when(fails: Option<UndoCleanupProbe>) {
    UNDO_CLEANUP_FAILURE.with(|slot| slot.set(fails));
}

/// Unlink `path` only when it still names `identity`.
///
/// The comparison and the unlink are two calls. A replacement that arrives
/// between them can still be removed: this platform has no unlink-if-inode.
/// A name that cannot be identified is kept and the error is returned.
fn remove_if_owned(path: &Path, identity: FileIdentity) -> std::io::Result<()> {
    if !still_owned(path, identity)? {
        return Ok(());
    }
    remove_ignoring_missing(path)
}

fn remove_ignoring_missing(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(unix)]
fn still_owned(path: &Path, identity: FileIdentity) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    match std::fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.dev() == identity.device && meta.ino() == identity.inode),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(source),
    }
}

#[cfg(not(unix))]
fn still_owned(_path: &Path, _identity: FileIdentity) -> std::io::Result<bool> {
    Ok(true)
}

#[cfg(unix)]
fn file_identity(path: &Path) -> std::io::Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(path)?;
    Ok(FileIdentity {
        device: meta.dev(),
        inode: meta.ino(),
    })
}

#[cfg(not(unix))]
fn file_identity(_path: &Path) -> std::io::Result<FileIdentity> {
    Ok(FileIdentity {})
}

/// `base/name`, or `name` when `base` is empty.
fn join(base: &str, name: &str) -> String {
    match (base.is_empty(), name.is_empty()) {
        (true, _) => name.to_owned(),
        (false, true) => base.to_owned(),
        (false, false) => format!("{base}/{name}"),
    }
}

/// The permissions a new file takes.
#[cfg(unix)]
fn new_permissions(mode: Mode) -> Option<std::fs::Permissions> {
    use std::os::unix::fs::PermissionsExt as _;
    Some(std::fs::Permissions::from_mode(match mode {
        Mode::Plain => 0o644,
        Mode::Executable => 0o755,
    }))
}

/// A replaced file's permissions, without its setuid, setgid or sticky bit.
#[cfg(unix)]
fn kept_permissions(meta: &std::fs::Metadata) -> std::fs::Permissions {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::Permissions::from_mode(meta.permissions().mode() & 0o777)
}

/// A replaced file's permissions.
#[cfg(not(unix))]
fn kept_permissions(meta: &std::fs::Metadata) -> std::fs::Permissions {
    meta.permissions()
}

/// The permissions a new file takes: the platform's default, since only
/// Unix has an executable bit.
#[cfg(not(unix))]
fn new_permissions(_mode: Mode) -> Option<std::fs::Permissions> {
    None
}

/// Whether a regular file has an executable bit.
#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
}

/// Whether a regular file has an executable bit; never on Windows.
#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests;
