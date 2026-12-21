//! Writes of a working tree: a file written whole or not at all, replaced only
//! while unchanged, or created without replacing anything, with the rollback
//! of a failed create, and the permissions a write keeps or gives.

use sha2::{Digest as _, Sha256};
#[cfg(test)]
use std::cell::Cell;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::classify;
#[cfg(test)]
use super::probe::AFTER_COMPARE;
use super::probe::{
    before_compare, before_rollback, injected_sync_failure, take_post_link_error,
    undo_cleanup_failure,
};
use super::{Error, Mode, Worktree};

/// Distinguishes the temporary files of concurrent writes in one process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

impl Worktree {
    /// Remove the regular file `path` and sync its parent; nothing there is
    /// not a failure. A sync failure can follow a successful removal.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root, crosses a link, names
    /// something other than a regular file, or the removal or its directory
    /// sync fails.
    pub fn remove_file(&self, path: &str) -> Result<(), Error> {
        let full = self.contained(path)?;
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_file() => {
                let parent = full.parent().ok_or_else(|| Error::OutsideRoot {
                    path: path.to_owned(),
                })?;
                std::fs::remove_file(&full).map_err(|source| classify(path, source))?;
                sync_dir(parent).map_err(|source| classify(path, source))
            }
            Ok(_) => Err(Error::NotRegular {
                path: path.to_owned(),
            }),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(classify(path, source)),
        }
    }

    /// Remove the regular file `path` only while it holds `expected`: it is
    /// first renamed to a name of its own, so no write can reach it under
    /// `path`, then read again, and unlinked when it still matches. A file
    /// that no longer matches goes back to `path`, unless something new is
    /// there, which is kept.
    ///
    /// # Errors
    ///
    /// [`Error::Changed`] when the file no longer holds `expected` or is
    /// gone; otherwise [`Error`] when the path leaves the root, crosses a
    /// link, names something other than a regular file, or the removal or
    /// the restore fails.
    pub fn remove_unchanged(&self, path: &str, expected: &[u8]) -> Result<(), Error> {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!(".canon-{}-{counter}.del", std::process::id());
        let aside = path
            .rsplit_once('/')
            .map_or(name.clone(), |(parent, _)| format!("{parent}/{name}"));
        self.remove_unchanged_aside(path, expected, &aside)
    }

    /// Recover a file moved aside by [`Worktree::remove_unchanged_aside`].
    /// The caller's durable decision supplies `aside`, so an interruption
    /// between rename and unlink can finish the same removal after restart.
    ///
    /// # Errors
    ///
    /// [`Error`] when the aside is unsafe, cannot be restored, or conflicts
    /// with a different file at `path`.
    pub(crate) fn recover_remove_aside(
        &self,
        path: &str,
        expected_digest: &str,
        aside: &str,
    ) -> Result<(), Error> {
        let full = self.plain_path(path)?;
        let aside_plain = self.plain_path(aside)?;
        let parent = full.parent().ok_or_else(|| Error::OutsideRoot {
            path: path.to_owned(),
        })?;
        if aside_plain.parent() != Some(parent) {
            return Err(Error::OutsideRoot {
                path: aside.to_owned(),
            });
        }
        if let Some(parent_rel) = path.rsplit_once('/').map(|(dir, _)| dir) {
            match self.contained(parent_rel) {
                Ok(_) => {}
                Err(Error::Link { .. }) => return Ok(()),
                Err(err) => return Err(err),
            }
        }
        let aside_full = self.contained(aside)?;
        let meta = match std::fs::symlink_metadata(&aside_full) {
            Ok(meta) => meta,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(source) => {
                return Err(Error::Io {
                    path: aside.to_owned(),
                    source,
                });
            }
        };
        if !meta.file_type().is_file() {
            return Err(Error::NotRegular {
                path: aside.to_owned(),
            });
        }
        let aside_bytes = std::fs::read(&aside_full).map_err(|source| Error::Io {
            path: aside.to_owned(),
            source,
        })?;
        let actual_digest = Sha256::digest(&aside_bytes).iter().fold(
            String::with_capacity(64),
            |mut text, byte| {
                let _infallible = write!(text, "{byte:02x}");
                text
            },
        );
        if actual_digest == expected_digest {
            std::fs::remove_file(&aside_full).map_err(|source| Error::Io {
                path: aside.to_owned(),
                source,
            })?;
            return sync_dir(parent).map_err(|source| Error::Io {
                path: aside.to_owned(),
                source,
            });
        }

        match std::fs::symlink_metadata(&full) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                std::fs::hard_link(&aside_full, &full).map_err(|source| Error::Io {
                    path: path.to_owned(),
                    source,
                })?;
                std::fs::remove_file(&aside_full).map_err(|source| Error::Io {
                    path: aside.to_owned(),
                    source,
                })?;
                sync_dir(parent).map_err(|source| Error::Io {
                    path: path.to_owned(),
                    source,
                })
            }
            Ok(current) if same_file(&meta, &current) => {
                std::fs::remove_file(&aside_full).map_err(|source| Error::Io {
                    path: aside.to_owned(),
                    source,
                })?;
                sync_dir(parent).map_err(|source| Error::Io {
                    path: aside.to_owned(),
                    source,
                })
            }
            Ok(_) => Err(Error::Exists {
                path: aside.to_owned(),
            }),
            Err(source) => Err(Error::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// [`Worktree::remove_unchanged`] with a stable aside path supplied by
    /// the durable setup decision.
    pub(crate) fn remove_unchanged_recoverable(
        &self,
        path: &str,
        expected: &[u8],
        aside: &str,
    ) -> Result<(), Error> {
        self.remove_unchanged_aside(path, expected, aside)
    }

    /// Remove `path` only while it holds `expected`, using `aside` as the
    /// same-directory temporary name.
    pub(crate) fn remove_unchanged_aside(
        &self,
        path: &str,
        expected: &[u8],
        aside: &str,
    ) -> Result<(), Error> {
        let full = self.contained(path)?;
        let aside_full = self.contained(aside)?;
        let changed = || Error::Changed {
            path: path.to_owned(),
        };
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                return Err(changed());
            }
            Err(source) => return Err(classify(path, source)),
        };
        if !meta.file_type().is_file() {
            return Err(Error::NotRegular {
                path: path.to_owned(),
            });
        }
        let parent = full.parent().ok_or_else(|| Error::OutsideRoot {
            path: path.to_owned(),
        })?;
        if aside_full.parent() != Some(parent) {
            return Err(Error::OutsideRoot {
                path: aside.to_owned(),
            });
        }
        match std::fs::symlink_metadata(&aside_full) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => {
                return Err(Error::Exists {
                    path: aside.to_owned(),
                });
            }
            Err(source) => return Err(classify(aside, source)),
        }
        match std::fs::rename(&full, &aside_full) {
            Ok(()) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                return Err(changed());
            }
            Err(source) => return Err(classify(path, source)),
        }
        before_compare(&aside_full);
        let regular =
            std::fs::symlink_metadata(&aside_full).is_ok_and(|now| now.file_type().is_file());
        let matches = regular && std::fs::read(&aside_full).is_ok_and(|now| now == expected);
        if matches {
            std::fs::remove_file(&aside_full).map_err(io)?;
            return sync_dir(parent).map_err(io);
        }
        // Put it back without replacing anything written at `path` since.
        let restored =
            std::fs::hard_link(&aside_full, &full).and_then(|()| std::fs::remove_file(&aside_full));
        match restored {
            Ok(()) => Err(changed()),
            Err(source) => Err(Error::Io {
                path: format!("{path} (kept as {})", aside_full.display()),
                source,
            }),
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

/// Whether two names still refer to the same file after a recovery link.
fn same_file(left: &std::fs::Metadata, right: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        left.dev() == right.dev() && left.ino() == right.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (left, right);
        false
    }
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

/// Make a rename in `dir` durable (STD-03 R5).
#[cfg(unix)]
pub(super) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    if let Some(injected) = injected_sync_failure() {
        return Err(injected);
    }
    std::fs::File::open(dir)?.sync_all()
}

/// Directory sync is not available on this platform.
#[cfg(not(unix))]
pub(super) fn sync_dir(_dir: &Path) -> std::io::Result<()> {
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

/// The permissions a new file takes.
#[cfg(unix)]
fn new_permissions(mode: Mode) -> Option<std::fs::Permissions> {
    use std::os::unix::fs::PermissionsExt as _;
    Some(std::fs::Permissions::from_mode(match mode {
        Mode::Private => 0o600,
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
