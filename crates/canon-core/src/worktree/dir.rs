//! Directory operations of a working tree: making and removing the root, and
//! creating, renaming, removing and pruning a directory beneath it.

use super::error::classify;
use super::probe::dir_removal_failure;
use super::write::sync_dir;
use super::{Error, Worktree, join};
use std::path::PathBuf;

impl Worktree {
    /// Make the root a directory: create it, with its parents, when nothing
    /// is there, and return whether it was created. A symbolic link is refused.
    ///
    /// # Errors
    ///
    /// [`Error::Link`] when the root is a link, [`Error::NotDirectory`] when
    /// it is anything but a directory; [`Error::Io`] when it cannot be created.
    pub fn make_root(&self) -> Result<bool, Error> {
        self.make_root_as(Access::Default)
    }

    /// [`Worktree::make_root`], with every directory it creates closed to
    /// group and other writes whatever the umask, so a later
    /// [`Worktree::root_private`] accepts it.
    ///
    /// # Errors
    ///
    /// As [`Worktree::make_root`].
    pub fn make_closed_root(&self) -> Result<bool, Error> {
        self.make_root_as(Access::Closed)
    }

    /// Whether the root is a directory nobody else may write to: `None`
    /// when nothing is there, `Some(false)` when a group or other write
    /// bit is set on it. A symbolic link at the root is refused.
    ///
    /// # Errors
    ///
    /// [`Error::Link`] when the root is a link, [`Error::NotDirectory`] when
    /// it is anything but a directory; [`Error::Io`] when it cannot be read.
    pub fn root_private(&self) -> Result<Option<bool>, Error> {
        let root = self.root.display().to_string();
        match std::fs::symlink_metadata(&self.root) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(Error::Io { path: root, source }),
            Ok(meta) if meta.file_type().is_symlink() => Err(Error::Link {
                component: root.clone(),
                path: root,
            }),
            Ok(meta) if meta.is_dir() => Ok(Some(!open_to_others(&meta))),
            Ok(_) => Err(Error::NotDirectory { path: root }),
        }
    }

    /// Whether the root is a symbolic link only the superuser can replace or
    /// redirect, such as `/var` on macOS or `/home` on a system that keeps it
    /// under `/var`: the superuser owns the link, the directory holding it and
    /// the directory it names, and neither directory is open to group or
    /// other writes unless it is sticky. A check of the directories above a
    /// guarded one may follow such a link. Always `false` off Unix.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the root, its parent or its target cannot be read;
    /// a missing root or a dangling link is `false`.
    pub fn root_is_protected_link(&self) -> Result<bool, Error> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let read = |path: &std::path::Path, follow: bool| {
                let meta = if follow {
                    std::fs::metadata(path)
                } else {
                    std::fs::symlink_metadata(path)
                };
                match meta {
                    Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(source) => Err(Error::Io {
                        path: path.display().to_string(),
                        source,
                    }),
                    Ok(meta) => Ok(Some(meta)),
                }
            };
            let Some(link) = read(&self.root, false)? else {
                return Ok(false);
            };
            if !link.file_type().is_symlink() {
                return Ok(false);
            }
            let Some(parent) = self.root.parent() else {
                return Ok(false);
            };
            let (Some(holder), Some(target)) = (read(parent, true)?, read(&self.root, true)?)
            else {
                return Ok(false);
            };
            Ok(target.is_dir()
                && protected_link(
                    link.uid(),
                    (holder.uid(), holder.mode()),
                    (target.uid(), target.mode()),
                ))
        }
        #[cfg(not(unix))]
        Ok(false)
    }

    /// Bind a pending operation to the directory it inspected.
    pub(crate) fn root_identity(&self) -> Result<Option<(u64, u64)>, Error> {
        if self.root_private()?.is_none() {
            return Ok(None);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let meta = std::fs::symlink_metadata(&self.root).map_err(|source| Error::Io {
                path: self.root.display().to_string(),
                source,
            })?;
            Ok(Some((meta.dev(), meta.ino())))
        }
        #[cfg(not(unix))]
        Ok(Some((0, 0)))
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
        self.create_dir_as(path, Access::Default)
    }

    /// [`Worktree::create_dir`], with every directory it creates closed to
    /// group and other writes whatever the umask.
    ///
    /// # Errors
    ///
    /// As [`Worktree::create_dir`].
    pub fn create_closed_dir(&self, path: &str) -> Result<Option<String>, Error> {
        self.create_dir_as(path, Access::Closed)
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
        super::probe::after_dir_rename(&source_dir, &target);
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
        if let Some(source) = dir_removal_failure(&full) {
            return Err(classify(path, source));
        }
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

    /// [`Worktree::make_root`] creating with `access`.
    fn make_root_as(&self, access: Access) -> Result<bool, Error> {
        let root = self.root.display().to_string();
        let normalized: PathBuf = self.root.components().collect();
        match std::fs::symlink_metadata(&normalized) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                builder(access, true)
                    .create(&self.root)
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

    /// [`Worktree::create_dir`] creating with `access`.
    fn create_dir_as(&self, path: &str, access: Access) -> Result<Option<String>, Error> {
        self.contained(path)?;
        let mut created = None;
        let mut prefix = String::new();
        for part in path.split('/') {
            prefix = join(&prefix, part);
            let full = self.root.join(&prefix);
            match builder(access, false).create(&full) {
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
}

/// The mode a created directory gets.
#[derive(Clone, Copy)]
enum Access {
    /// What the umask leaves of `0777`.
    Default,
    /// At most `0755`: never writable by group or other users.
    Closed,
}

/// A directory builder for `access`, creating parents when `recursive`.
fn builder(access: Access, recursive: bool) -> std::fs::DirBuilder {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        match access {
            Access::Default => {}
            Access::Closed => {
                builder.mode(0o755);
            }
        }
    }
    #[cfg(not(unix))]
    let _ = access;
    builder
}

/// Whether a group or other write bit is set.
#[cfg(unix)]
fn open_to_others(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o022 != 0
}

/// Whether a link owned by `link_uid`, in a directory and naming a directory
/// with these `(owner, mode)`, can be replaced or redirected only by the
/// superuser: all three belong to root, and each directory is closed to group
/// and other writes or sticky (so others cannot rename the root-owned entry).
#[cfg(unix)]
pub(crate) fn protected_link(link_uid: u32, holder: (u32, u32), target: (u32, u32)) -> bool {
    let protected = |(uid, mode): (u32, u32)| uid == 0 && (mode & 0o022 == 0 || mode & 0o1000 != 0);
    link_uid == 0 && protected(holder) && protected(target)
}

/// No group or other bits to read off Unix.
#[cfg(not(unix))]
fn open_to_others(_meta: &std::fs::Metadata) -> bool {
    false
}
