//! The worktree's advisory lock: taking it, naming it, and reporting its holder.

use super::error::classify;
use super::{Error, Worktree};

impl Worktree {
    /// Take the worktree's exclusive advisory lock without waiting.
    /// The directory inode stays the same when a file beneath it is
    /// created or replaced, and aliases of the root share the lock.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when a writer or a reader holds the lock, or
    /// [`Error`] when the directory cannot be opened or locked.
    pub(crate) fn hold_root(&self) -> Result<RootLock, Error> {
        self.lock_root(false)
    }

    /// Take the worktree's shared advisory lock without waiting: any
    /// number of readers hold it together, and a writer's exclusive lock
    /// is refused while one does.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when a writer holds the lock, or [`Error`] when
    /// the directory cannot be opened or locked.
    pub(crate) fn hold_root_shared(&self) -> Result<RootLock, Error> {
        self.lock_root(true)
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

    fn lock_root(&self, shared: bool) -> Result<RootLock, Error> {
        let path = self.root.display().to_string();
        // The trailing component requires a directory even when the
        // supplied root is a regular file or a special file.
        let dir =
            std::fs::File::open(self.root.join(".")).map_err(|source| classify(&path, source))?;
        let locked = if shared {
            dir.try_lock_shared()
        } else {
            dir.try_lock()
        };
        match locked {
            Ok(()) => Ok(RootLock { _dir: dir }),
            Err(std::fs::TryLockError::WouldBlock) => Err(Error::Busy {
                path,
                holder: lock_holder(&dir),
            }),
            Err(std::fs::TryLockError::Error(source)) => Err(Error::Io {
                path,
                cause: source,
            }),
        }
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
        if fields.len() < 6 || fields[1] != "FLOCK" || !matches!(fields[3], "READ" | "WRITE") {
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
        if parsed == Some(((major, minor), metadata.ino()))
            && let Some(pid) = fields[4].parse::<u32>().ok().filter(|pid| *pid != 0)
        {
            return Some(pid);
        }
    }
    None
}

/// Platforms without a directory-lock owner query leave the holder unknown.
#[cfg(not(target_os = "linux"))]
fn lock_holder(_dir: &std::fs::File) -> Option<u32> {
    None
}
