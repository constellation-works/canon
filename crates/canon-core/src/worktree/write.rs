//! Writes of a working tree: a file written whole or not at all, replaced only
//! while unchanged, or created without replacing anything, with the rollback
//! of a failed create, and the permissions a write keeps or gives.

#[cfg(test)]
use std::cell::Cell;
#[cfg(unix)]
use std::io::Seek as _;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::classify;
#[cfg(test)]
use super::probe::AFTER_COMPARE;
use super::probe::{before_compare, before_rollback, take_post_link_error, undo_cleanup_failure};
use super::{Error, Mode, Worktree, same_file};
use crate::format::vendor::digest;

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
        self.remove_matching(path, expected, None)
    }

    /// Remove a file created by this invocation while both its identity and
    /// its contents still match. A peer's replacement with identical contents
    /// is kept too.
    pub(crate) fn remove_created(
        &self,
        path: &str,
        created: &CreatedFile<'_>,
    ) -> Result<(), Error> {
        self.remove_matching(path, created.expected, Some(created))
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
                    cause: source,
                });
            }
        };
        if !meta.file_type().is_file() {
            return Err(Error::NotRegular {
                path: aside.to_owned(),
            });
        }
        let aside_bytes = std::fs::read(&aside_full).map_err(|cause| Error::Io {
            path: aside.to_owned(),
            cause,
        })?;
        let actual_digest = digest(&aside_bytes);
        if actual_digest == expected_digest {
            std::fs::remove_file(&aside_full).map_err(|cause| Error::Io {
                path: aside.to_owned(),
                cause,
            })?;
            return sync_dir(parent).map_err(|cause| Error::Io {
                path: aside.to_owned(),
                cause,
            });
        }

        match std::fs::symlink_metadata(&full) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                std::fs::hard_link(&aside_full, &full).map_err(|cause| Error::Io {
                    path: path.to_owned(),
                    cause,
                })?;
                std::fs::remove_file(&aside_full).map_err(|cause| Error::Io {
                    path: aside.to_owned(),
                    cause,
                })?;
                sync_dir(parent).map_err(|cause| Error::Io {
                    path: path.to_owned(),
                    cause,
                })
            }
            Ok(current) if same_file(&meta, &current) => {
                std::fs::remove_file(&aside_full).map_err(|cause| Error::Io {
                    path: aside.to_owned(),
                    cause,
                })?;
                sync_dir(parent).map_err(|cause| Error::Io {
                    path: aside.to_owned(),
                    cause,
                })
            }
            Ok(_) => Err(Error::Exists {
                path: aside.to_owned(),
            }),
            Err(source) => Err(Error::Io {
                path: path.to_owned(),
                cause: source,
            }),
        }
    }

    /// Remove `path` only while it holds `expected`, using `aside` as the
    /// same-directory temporary name. A caller with a durable decision
    /// supplies a stable `aside` so an interrupted removal can finish
    /// after restart.
    pub(crate) fn remove_unchanged_aside(
        &self,
        path: &str,
        expected: &[u8],
        aside: &str,
    ) -> Result<(), Error> {
        self.remove_matching_aside(path, expected, aside, None)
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
        let io = |cause| Error::Io {
            path: path.to_owned(),
            cause,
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
        let io = |cause| Error::Io {
            path: path.to_owned(),
            cause,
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
        self.create_recording(path, bytes, mode).map(drop)
    }

    /// Create a file and retain proof of its identity for a later rollback.
    pub(crate) fn create_recording<'bytes>(
        &self,
        path: &str,
        bytes: &'bytes [u8],
        mode: Mode,
    ) -> Result<CreatedFile<'bytes>, Error> {
        let full = self.contained(path)?;
        let (parent, temp, file) = staged(&full, path, new_permissions(mode), bytes)?;
        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(source) => {
                let _ignored = std::fs::remove_file(&temp);
                return Err(Error::Io {
                    path: path.to_owned(),
                    cause: source,
                });
            }
        };
        let created = CreatedFile {
            #[cfg(unix)]
            file,
            metadata,
            expected: bytes,
        };
        #[cfg(not(unix))]
        drop(file);
        // A hard link, unlike a rename, refuses a target that exists. The
        // link and the temp share the held inode until a name is replaced.
        let linked = std::fs::hard_link(&temp, &full);
        match linked {
            Ok(()) => {
                if let Some(source) = take_post_link_error() {
                    return Err(undo_create(path, &full, &temp, parent, &created, source));
                }
                if let Err(source) = std::fs::remove_file(&temp) {
                    return Err(undo_create(path, &full, &temp, parent, &created, source));
                }
                match sync_dir(parent) {
                    Ok(()) => Ok(created),
                    Err(source) => Err(undo_create(path, &full, &temp, parent, &created, source)),
                }
            }
            Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ignored = remove_if_owned(&temp, &created);
                Err(Error::Exists {
                    path: path.to_owned(),
                })
            }
            Err(source) => {
                let _ignored = remove_if_owned(&temp, &created);
                Err(classify(path, source))
            }
        }
    }

    fn remove_matching(
        &self,
        path: &str,
        expected: &[u8],
        created: Option<&CreatedFile<'_>>,
    ) -> Result<(), Error> {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!(".canon-{}-{counter}.del", std::process::id());
        let aside = path
            .rsplit_once('/')
            .map_or(name.clone(), |(parent, _)| format!("{parent}/{name}"));
        self.remove_matching_aside(path, expected, &aside, created)
    }

    fn remove_matching_aside(
        &self,
        path: &str,
        expected: &[u8],
        aside: &str,
        created: Option<&CreatedFile<'_>>,
    ) -> Result<(), Error> {
        let full = self.contained(path)?;
        let aside_full = self.contained(aside)?;
        let changed = || Error::Changed {
            path: path.to_owned(),
        };
        let io = |cause| Error::Io {
            path: path.to_owned(),
            cause,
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
        if let Some(created) = created
            && !created.still_matches(&full).map_err(io)?
        {
            return Err(changed());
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
        let matches = if let Some(created) = created {
            created.still_matches(&aside_full).unwrap_or(false)
        } else {
            let regular =
                std::fs::symlink_metadata(&aside_full).is_ok_and(|now| now.file_type().is_file());
            regular && std::fs::read(&aside_full).is_ok_and(|now| now == expected)
        };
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
                cause: source,
            }),
        }
    }
}

/// Proof of a file created by this invocation. On Unix, holding the open file
/// keeps its inode allocated even if a peer unlinks its name.
pub(crate) struct CreatedFile<'bytes> {
    #[cfg(unix)]
    file: std::fs::File,
    metadata: std::fs::Metadata,
    expected: &'bytes [u8],
}

impl CreatedFile<'_> {
    /// Check the name without following a replacement link, then read up to
    /// one byte more than the bytes originally written.
    fn still_matches(&self, path: &Path) -> std::io::Result<bool> {
        let named = match std::fs::symlink_metadata(path) {
            Ok(named) => named,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(source) => return Err(source),
        };
        if !named.is_file()
            || named.permissions() != self.metadata.permissions()
            || named.len() != self.metadata.len()
        {
            return Ok(false);
        }
        #[cfg(unix)]
        let bytes = {
            if !same_file(&named, &self.metadata) {
                return Ok(false);
            }
            let mut held = &self.file;
            held.rewind()?;
            let mut bytes = Vec::new();
            held.take(self.metadata.len().saturating_add(1))
                .read_to_end(&mut bytes)?;
            bytes
        };
        #[cfg(not(unix))]
        let bytes = {
            let file = match std::fs::File::open(path) {
                Ok(file) => file,
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(source) => return Err(source),
            };
            let mut bytes = Vec::new();
            file.take(self.metadata.len().saturating_add(1))
                .read_to_end(&mut bytes)?;
            bytes
        };
        Ok(bytes == self.expected)
    }
}

/// A synced temporary file beside `full` holding `bytes`, with
/// `permissions` when given, its parent directory, and the open file. A
/// failure removes the temporary file.
///
/// A name already taken is passed over, never removed or reused: an earlier
/// process with this process id may have stopped before its rename. Each
/// name is tried once, so the files in the directory bound the tries.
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
    let (temp, mut file) = loop {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(".canon-{}-{counter}.tmp", std::process::id()));
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&temp);
        match opened {
            Ok(file) => break (temp, file),
            Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(source) => return Err(classify(path, source)),
        }
    };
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
                cause: source,
            })
        }
    }
}

/// Make a rename in `dir` durable (STD-03 R5).
#[cfg(unix)]
pub(super) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    if let Some(injected) = super::probe::injected_sync_failure() {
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
/// Preserve edits and replacements of the published file (STD-03 R29).
/// A temporary link to an edit can go while the published link retains it.
/// The returned error keeps `cause`. When
/// cleanup fails, it also names each failure and every path that may remain.
fn undo_create(
    path: &str,
    full: &Path,
    temp: &Path,
    parent: &Path,
    created: &CreatedFile<'_>,
    cause: std::io::Error,
) -> Error {
    before_rollback(full);
    let mut cleanup = Vec::new();
    let mut remaining = Vec::new();
    let target_cleanup = match undo_cleanup_failure(full) {
        Some(source) => Err(source),
        None => remove_if_owned(full, created),
    };
    if let Err(source) = target_cleanup {
        cleanup.push(Error::Io {
            path: path.to_owned(),
            cause: source,
        });
        remaining.push(path.to_owned());
    }
    let temp_cleanup = match undo_cleanup_failure(temp) {
        Some(source) => Err(source),
        None => remove_temp_link(full, temp, created),
    };
    if let Err(source) = temp_cleanup {
        let staged = staged_label(path, temp);
        cleanup.push(Error::Io {
            path: staged.clone(),
            cause: source,
        });
        remaining.push(staged);
    }
    if let Err(source) = sync_dir(parent) {
        cleanup.push(Error::Io {
            path: parent_label(path),
            cause: source,
        });
    }
    let cause = Error::Io {
        path: path.to_owned(),
        cause,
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

/// A peer may have edited the published file in place. On Unix, drop our extra
/// staging link only while the public name still holds the same inode.
fn remove_temp_link(full: &Path, temp: &Path, created: &CreatedFile<'_>) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let named = match std::fs::symlink_metadata(temp) {
            Ok(named) => named,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(source) => return Err(source),
        };
        if named.is_file()
            && same_file(&named, &created.metadata)
            && let Ok(target) = std::fs::symlink_metadata(full)
            && target.is_file()
            && same_file(&target, &created.metadata)
        {
            return std::fs::remove_file(temp);
        }
    }
    #[cfg(not(unix))]
    let _ = full;
    remove_if_owned(temp, created)
}

/// Unlink `path` only when it still names the unchanged created file.
///
/// The comparison and the unlink are two calls. A replacement that arrives
/// between them can still be removed: this platform has no unlink-if-inode.
/// A name that cannot be identified is kept and the error is returned.
fn remove_if_owned(path: &Path, created: &CreatedFile<'_>) -> std::io::Result<()> {
    if !created.still_matches(path)? {
        return Ok(());
    }
    match std::fs::remove_file(path) {
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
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
