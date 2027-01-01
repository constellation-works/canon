//! Directory operations of a working tree: making and removing the root, and
//! creating, renaming, removing and pruning a directory beneath it.

use std::path::{Path, PathBuf};

use super::error::classify;
use super::probe::dir_removal_failure;
#[cfg(unix)]
use super::same_file;
use super::write::sync_dir;
use super::{Error, Worktree, join, metadata_if_present};

/// A link's owner, its holder's owner and mode, and its target's directories.
#[cfg(unix)]
pub(crate) type LinkChain = (u32, (u32, u32), Vec<(u32, u32)>);

/// A created directory's name and, on Unix, an open handle that prevents inode reuse.
pub(crate) struct CreatedDir {
    /// The root-relative name, empty for the root itself.
    pub(crate) path: String,
    #[cfg(unix)]
    handle: std::fs::File,
}

impl CreatedDir {
    #[cfg(unix)]
    fn open(path: String, full: &Path) -> Result<Self, Error> {
        use std::os::unix::fs::OpenOptionsExt as _;
        let handle = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(full)
            .map_err(|source| classify(&path, source))?;
        Ok(Self { path, handle })
    }

    #[cfg(not(unix))]
    fn open(path: String, full: &Path) -> Result<Self, Error> {
        if std::fs::symlink_metadata(full)
            .map_err(|source| classify(&path, source))?
            .is_dir()
        {
            Ok(Self { path })
        } else {
            Err(Error::Changed { path })
        }
    }
}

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

    /// Create the root if missing and retain its identity for rollback.
    pub(crate) fn make_root_recording(&self) -> Result<Option<CreatedDir>, Error> {
        if self.make_root()? {
            return CreatedDir::open(String::new(), &self.normalized_root()).map(Some);
        }
        Ok(None)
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
        Ok(self.root_metadata()?.map(|meta| !open_to_others(&meta)))
    }

    /// Whether the root is a symbolic link only the superuser can replace or
    /// redirect, such as `/var` on macOS: the superuser owns the link, the
    /// directory holding it and every directory its literal target names,
    /// from `/` down; none of those is open to group or other writes unless
    /// it is sticky; and neither the path to the link nor its target passes
    /// through another link or a `..`. A check of the directories above a
    /// guarded one may follow such a link. Always `false` off Unix.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the root, its target or a directory on the way to
    /// either cannot be read; a missing root or a dangling link is `false`.
    pub fn root_is_protected_link(&self) -> Result<bool, Error> {
        #[cfg(unix)]
        {
            Ok(link_chain(&self.root)?
                .is_some_and(|(link, holder, chain)| protected_link(link, holder, &chain)))
        }
        #[cfg(not(unix))]
        Ok(false)
    }

    /// Bind a pending operation to the directory it inspected.
    pub(crate) fn root_identity(&self) -> Result<Option<(u64, u64)>, Error> {
        Ok(self.root_metadata()?.map(|meta| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt as _;
                (meta.dev(), meta.ino())
            }
            #[cfg(not(unix))]
            {
                let _ = meta;
                (0, 0)
            }
        }))
    }

    /// Remove the root and everything beneath it. The caller must own the
    /// root and its entire contents.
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

    /// Remove the root only while it is empty, and return whether it was
    /// removed; a root that holds anything, or nothing there, is left as it
    /// is, so undoing a run never deletes a file a peer placed in a root
    /// this run created.
    ///
    /// # Errors
    ///
    /// [`Error`] when the removal fails for another reason.
    pub fn remove_empty_root(&self) -> Result<bool, Error> {
        prune_empty(&self.root).map_err(|source| Error::Io {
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
        self.create_dir_as(path, Access::Default, None)
    }

    /// Create directories while recording each one even if a later step fails.
    pub(crate) fn create_dir_recording(
        &self,
        path: &str,
        created: &mut Vec<CreatedDir>,
    ) -> Result<(), Error> {
        self.create_dir_as(path, Access::Default, Some(created))
            .map(|_| ())
    }

    /// [`Worktree::create_dir`], with every directory it creates closed to
    /// group and other writes whatever the umask.
    ///
    /// # Errors
    ///
    /// As [`Worktree::create_dir`].
    pub fn create_closed_dir(&self, path: &str) -> Result<Option<String>, Error> {
        self.create_dir_as(path, Access::Closed, None)
    }

    /// Create the directory `path`, whose parent must already exist, and
    /// fail when anything is already at `path`. Unlike
    /// [`Worktree::create_dir`], an existing directory is never kept, so the
    /// caller owns what it created and nothing already there is touched.
    ///
    /// # Errors
    ///
    /// [`Error::Exists`] when a file or directory that is not a link is at
    /// `path`; otherwise [`Error`] when the path leaves the root, crosses a
    /// link or is one itself (a dangling link included), or the creation
    /// fails.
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

    /// Create a staging directory exclusively and retain its identity.
    pub(crate) fn create_new_dir_recording(&self, path: String) -> Result<CreatedDir, Error> {
        self.create_new_dir(&path)?;
        let full = self.contained(&path)?;
        CreatedDir::open(path, &full)
    }

    /// Rename the directory `from` to `to`, which must not exist, and make
    /// the rename durable. The check and the rename are separate, so on Unix
    /// an empty directory another writer creates between them is replaced.
    ///
    /// # Errors
    ///
    /// [`Error`] when either path leaves the root or crosses a link, `to`
    /// is already there, or the rename fails.
    pub fn rename_dir(&self, from: &str, to: &str) -> Result<(), Error> {
        let source_dir = self.contained(from)?;
        let target = self.contained(to)?;
        self.rename_vacant(&source_dir, &target, to)?;
        sync_renamed(&source_dir, &target, to)
    }

    /// Rename a created directory to `to`, keeping anything another writer
    /// has there, and make the rename durable. `dir` takes its new name even
    /// if that sync fails.
    ///
    /// On Unix `to` is first claimed by creating it exclusively, and the
    /// rename then replaces that empty claim. Two limits follow:
    ///
    /// - A writer that removes the claim and creates its own empty directory
    ///   in its place before the rename can still lose that directory. The
    ///   claim's identity is checked just before the rename, which narrows
    ///   the gap but does not close it.
    /// - The empty claim is visible until the rename, and a crash between the
    ///   two leaves it behind.
    ///
    /// Off Unix `to` is only checked before the rename, as in
    /// [`Worktree::rename_dir`]; no test covers that there.
    ///
    /// # Errors
    ///
    /// [`Error::Changed`] when `dir` is no longer at its name, or the claim
    /// is gone; [`Error::Exists`] when something else is at `to`;
    /// [`Error::Undo`] when the claim may remain after another failure;
    /// otherwise [`Error`] when either path leaves the root or crosses a
    /// link, or the rename fails.
    pub(crate) fn rename_created_dir(&self, dir: &mut CreatedDir, to: &str) -> Result<(), Error> {
        if !self.owns_dir(dir)? {
            return Err(Error::Changed {
                path: dir.path.clone(),
            });
        }
        let source_dir = self.contained(&dir.path)?;
        let target = self.contained(to)?;
        #[cfg(unix)]
        self.rename_over_claim(&source_dir, &target, to)?;
        #[cfg(not(unix))]
        self.rename_vacant(&source_dir, &target, to)?;
        to.clone_into(&mut dir.path);
        sync_renamed(&source_dir, &target, to)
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
        prune_empty(&full).map_err(|source| classify(path, source))
    }

    /// Whether the original directory still occupies its recorded name.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the name or the directory cannot be looked at.
    pub(crate) fn owns_dir(&self, dir: &CreatedDir) -> Result<bool, Error> {
        Ok(self.created_dir_path(dir)?.is_some())
    }

    /// Prune a created directory only if its name still identifies it and
    /// the filesystem confirms it is empty at removal. A directory that is
    /// replaced, gone or not empty is left as it is.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the directory cannot be looked at or removed.
    pub(crate) fn prune_created_dir(&self, dir: &CreatedDir) -> Result<(), Error> {
        if let Some(full) = self.created_dir_path(dir)? {
            prune_empty(&full).map_err(|source| self.dir_failure(dir, source))?;
        }
        Ok(())
    }

    /// A trailing separator or dot would make a metadata lookup follow a
    /// link in the last named component. Keep parent components intact.
    fn normalized_root(&self) -> PathBuf {
        self.root.components().collect()
    }

    fn root_metadata(&self) -> Result<Option<std::fs::Metadata>, Error> {
        let root = self.root.display().to_string();
        match std::fs::symlink_metadata(self.normalized_root()) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(Error::Io { path: root, source }),
            Ok(meta) if meta.file_type().is_symlink() => Err(Error::Link {
                component: root.clone(),
                path: root,
            }),
            Ok(meta) if meta.is_dir() => Ok(Some(meta)),
            Ok(_) => Err(Error::NotDirectory { path: root }),
        }
    }

    /// The path of `dir` while its name still identifies it; `None` when it
    /// is gone or replaced, or its name now crosses a link or a file.
    fn created_dir_path(&self, dir: &CreatedDir) -> Result<Option<PathBuf>, Error> {
        let full = if dir.path.is_empty() {
            self.normalized_root()
        } else {
            match self.contained(&dir.path) {
                Ok(full) => full,
                Err(Error::Link { .. } | Error::NotRegular { .. }) => return Ok(None),
                Err(err) => return Err(err),
            }
        };
        let Some(named) = metadata_if_present(&dir.path, &full)? else {
            return Ok(None);
        };
        if !named.is_dir() {
            return Ok(None);
        }
        #[cfg(unix)]
        {
            let held = dir
                .handle
                .metadata()
                .map_err(|source| self.dir_failure(dir, source))?;
            if !same_file(&named, &held) {
                return Ok(None);
            }
        }
        Ok(Some(full))
    }

    /// The operating system's failure on `dir`, named by the root itself
    /// when `dir` is the root.
    fn dir_failure(&self, dir: &CreatedDir, source: std::io::Error) -> Error {
        let path = if dir.path.is_empty() {
            self.root.display().to_string()
        } else {
            dir.path.clone()
        };
        Error::Io { path, source }
    }

    /// Rename `source_dir` to `target`, named `to`, after checking that
    /// nothing is there.
    fn rename_vacant(&self, source_dir: &Path, target: &Path, to: &str) -> Result<(), Error> {
        if self.exists(to)? {
            return Err(Error::Exists {
                path: to.to_owned(),
            });
        }
        std::fs::rename(source_dir, target).map_err(|source| classify(to, source))
    }

    /// Create `target`, named `to`, exclusively, then rename `source_dir`
    /// over it. A failure removes the claim while it is unchanged and empty.
    #[cfg(unix)]
    fn rename_over_claim(&self, source_dir: &Path, target: &Path, to: &str) -> Result<(), Error> {
        self.create_new_dir(to)?;
        // Without a handle the claim cannot be proved ours, so it is kept.
        let claim = CreatedDir::open(to.to_owned(), target).map_err(|cause| Error::Undo {
            cause: Box::new(cause),
            cleanup: Vec::new(),
            remaining: vec![to.to_owned()],
        })?;
        let renamed = match self.owns_dir(&claim) {
            Ok(true) => std::fs::rename(source_dir, target).map_err(|source| {
                // The claim now holds an entry, or a file took its place.
                if matches!(
                    source.kind(),
                    std::io::ErrorKind::DirectoryNotEmpty
                        | std::io::ErrorKind::AlreadyExists
                        | std::io::ErrorKind::NotADirectory
                ) {
                    Error::Exists {
                        path: to.to_owned(),
                    }
                } else {
                    classify(to, source)
                }
            }),
            Ok(false) => match self.exists(to) {
                Ok(true) => Err(Error::Exists {
                    path: to.to_owned(),
                }),
                Ok(false) => Err(Error::Changed {
                    path: to.to_owned(),
                }),
                Err(err) => Err(err),
            },
            Err(err) => Err(err),
        };
        renamed.map_err(|cause| self.release_claim(&claim, cause))
    }

    /// Remove `claim` after `cause` stopped the rename over it, and return
    /// the error to report: `cause`, or [`Error::Undo`] when the removal
    /// failed or something `cause` does not name is still there.
    #[cfg(unix)]
    fn release_claim(&self, claim: &CreatedDir, cause: Error) -> Error {
        let cleanup: Vec<Error> = self.prune_created_dir(claim).err().into_iter().collect();
        let unnamed =
            !matches!(cause, Error::Exists { .. }) && self.exists(&claim.path).unwrap_or(true);
        if cleanup.is_empty() && !unnamed {
            return cause;
        }
        Error::Undo {
            cause: Box::new(cause),
            cleanup,
            remaining: vec![claim.path.clone()],
        }
    }

    /// [`Worktree::make_root`] creating with `access`.
    fn make_root_as(&self, access: Access) -> Result<bool, Error> {
        let root = self.root.display().to_string();
        let normalized = self.normalized_root();
        let metadata = match std::fs::symlink_metadata(&normalized) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                if let Some(parent) = normalized
                    .parent()
                    .filter(|path| !path.as_os_str().is_empty())
                {
                    builder(access, true)
                        .create(parent)
                        .map_err(|source| Error::Io {
                            path: root.clone(),
                            source,
                        })?;
                }
                match builder(access, false).create(&normalized) {
                    Ok(()) => return Ok(true),
                    Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
                        std::fs::symlink_metadata(&normalized)
                    }
                    Err(source) => return Err(Error::Io { path: root, source }),
                }
            }
            metadata => metadata,
        };
        match metadata {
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
    fn create_dir_as(
        &self,
        path: &str,
        access: Access,
        mut recorded: Option<&mut Vec<CreatedDir>>,
    ) -> Result<Option<String>, Error> {
        self.contained(path)?;
        let mut created = None;
        let mut prefix = String::new();
        for part in path.split('/') {
            prefix = join(&prefix, part);
            let full = self.root.join(&prefix);
            match builder(access, false).create(&full) {
                Ok(()) => {
                    created.get_or_insert_with(|| prefix.clone());
                    if let Some(recorded) = recorded.as_deref_mut() {
                        recorded.push(CreatedDir::open(prefix.clone(), &full)?);
                    }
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

/// Make the rename of `source_dir` to `target`, named `to`, durable.
fn sync_renamed(source_dir: &Path, target: &Path, to: &str) -> Result<(), Error> {
    super::probe::after_dir_rename(source_dir, target);
    let parent = target.parent().ok_or_else(|| Error::OutsideRoot {
        path: to.to_owned(),
    })?;
    sync_dir(parent).map_err(|source| Error::Io {
        path: to.to_owned(),
        source,
    })
}

/// Let the filesystem check emptiness as part of the removal.
fn prune_empty(full: &Path) -> std::io::Result<bool> {
    match std::fs::remove_dir(full) {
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
        Err(source) => Err(source),
    }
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

/// The owner of the link at `root`, the owner and mode of the directory
/// holding it, and those of every directory its literal target names from
/// `/` down; `None` unless `root` is an absolute path to a direct link to a
/// directory, with no other link or `..` on the way to the link or in its
/// target. The target is read, never resolved, so a second link cannot hide
/// an intervening directory.
#[cfg(unix)]
pub(crate) fn link_chain(root: &Path) -> Result<Option<LinkChain>, Error> {
    use std::os::unix::fs::MetadataExt as _;
    use std::path::Component;
    let io = |path: &Path, source: std::io::Error| Error::Io {
        path: path.display().to_string(),
        source,
    };
    let missing = |source: &std::io::Error| source.kind() == std::io::ErrorKind::NotFound;
    if !root.is_absolute() || root.components().any(|part| part == Component::ParentDir) {
        return Ok(None);
    }
    let link = match std::fs::symlink_metadata(root) {
        Err(source) if missing(&source) => return Ok(None),
        Err(source) => return Err(io(root, source)),
        Ok(meta) => meta,
    };
    let Some(parent) = root.parent() else {
        return Ok(None);
    };
    if !link.file_type().is_symlink() {
        return Ok(None);
    }
    let target = std::fs::read_link(root).map_err(|source| io(root, source))?;
    if target.components().any(|part| part == Component::ParentDir) {
        return Ok(None);
    }
    // Each prefix is read without following it, so a link anywhere on the
    // way to the link or in its target ends the walk.
    let directories = |path: &Path| -> Result<Option<Vec<(u32, u32)>>, Error> {
        let mut chain = Vec::new();
        let mut prefix = PathBuf::new();
        for part in path.components() {
            prefix.push(part);
            let meta = match std::fs::symlink_metadata(&prefix) {
                Err(source) if missing(&source) => return Ok(None),
                Err(source) => return Err(io(&prefix, source)),
                Ok(meta) => meta,
            };
            if !meta.is_dir() {
                return Ok(None);
            }
            chain.push((meta.uid(), meta.mode()));
        }
        Ok(Some(chain))
    };
    let Some(holder) = directories(parent)?.and_then(|chain| chain.last().copied()) else {
        return Ok(None);
    };
    let Some(chain) = directories(&parent.join(target))? else {
        return Ok(None);
    };
    Ok(Some((link.uid(), holder, chain)))
}

/// Whether a link owned by `link_uid`, in a directory with owner and mode
/// `holder`, naming the directories `chain` (from `/` down to its target),
/// can be replaced or redirected only by the superuser: root owns all of
/// them, and each directory is closed to group and other writes or
/// sticky (so others cannot rename a root-owned entry in it).
#[cfg(unix)]
pub(crate) fn protected_link(link_uid: u32, holder: (u32, u32), chain: &[(u32, u32)]) -> bool {
    let protected =
        |&(uid, mode): &(u32, u32)| uid == 0 && (mode & 0o022 == 0 || mode & 0o1000 != 0);
    link_uid == 0 && protected(&holder) && !chain.is_empty() && chain.iter().all(protected)
}

/// No group or other bits to read off Unix.
#[cfg(not(unix))]
fn open_to_others(_meta: &std::fs::Metadata) -> bool {
    false
}
