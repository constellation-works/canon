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

mod dir;
mod error;
mod lock;
mod probe;
mod read;
mod stamp;
mod write;

use std::path::{Component, Path, PathBuf};

use crate::format::is_plain_segment;
use error::classify;

pub(crate) use dir::CreatedDir;
pub use error::Error;
#[cfg(test)]
pub(crate) use probe::{
    clear_after_stamp, fail_dir_removal_when, fail_next_create_after_link, fail_sync_at,
    fail_undo_cleanup_when, install_after_compare, install_after_dir_rename, install_after_link,
    install_after_stamp, install_before_compare,
};
pub(crate) use stamp::Stamp;
pub(crate) use write::CreatedFile;

/// The most bytes one file may hold when read.
pub const FILE_CAP: u64 = 4 << 20;

/// The most bytes one [`Worktree::tree`] may hold in all.
pub const TREE_CAP: u64 = 64 << 20;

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
        self.follow_noting(path, None)
    }

    /// [`Self::follow`], also giving every path the walk looked at, as far as
    /// it got, to stamp: each link on the chain, its target even where
    /// nothing is there yet, and each component above one that is absent or
    /// not a directory. A path that is absent now has no stamp entry, so a
    /// link that appears at one of these between two stamps changes the
    /// stamp, whether or not the walk can follow it any longer.
    pub(crate) fn follow_trail(&self, path: &str) -> (Result<String, Error>, Vec<String>) {
        let mut trail = Vec::new();
        let followed = self.follow_noting(path, Some(&mut trail));
        (followed, trail)
    }

    /// Validate that `path` holds only plain components beneath the root and
    /// return the joined path without checking the filesystem for links.
    pub(super) fn plain_path(&self, path: &str) -> Result<PathBuf, Error> {
        let mut full = self.root.clone();
        for part in plain_parts(path)? {
            full.push(part);
        }
        Ok(full)
    }

    fn follow_noting(
        &self,
        path: &str,
        mut trail: Option<&mut Vec<String>>,
    ) -> Result<String, Error> {
        let mut current = path.to_owned();
        for _ in 0..40 {
            if let Some(trail) = trail.as_deref_mut() {
                self.note(&current, trail);
            }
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

    /// Add to `trail` what a stamp of `path` needs, the walk stopping at the
    /// first component it cannot go below: `path` itself, and each component
    /// above it that is absent or not a directory. A directory above it is
    /// left out, as stamping it would take in everything beneath.
    fn note(&self, path: &str, trail: &mut Vec<String>) {
        let mut above = String::new();
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            if !above.is_empty() {
                above.push('/');
            }
            above.push_str(part);
            let named = match std::fs::symlink_metadata(self.root.join(&above)) {
                Ok(meta) if meta.is_dir() && parts.peek().is_some() => continue,
                Ok(_) => above.as_str(),
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => path,
                Err(_) => return,
            };
            if self.located(named).is_ok() && !trail.iter().any(|seen| seen == named) {
                trail.push(named.to_owned());
            }
            return;
        }
    }

    /// The absolute path of `path`, once it is checked to be plain
    /// components beneath the root with no link among them.
    fn contained(&self, path: &str) -> Result<PathBuf, Error> {
        let mut full = self.root.clone();
        let mut exists = true;
        for part in plain_parts(path)? {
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

/// The mode a new file takes; a replaced file keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `0600`.
    Private,
    /// `0644`.
    Plain,
    /// `0755`.
    Executable,
}

/// Open files and directories for identity checks without following a reparse point.
#[cfg(windows)]
fn open_entry(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    std::fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Compare the named entry with a handle kept open since creation.
fn matches_handle(
    path: &Path,
    named: &std::fs::Metadata,
    held: &std::fs::File,
) -> std::io::Result<bool> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if named.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(false);
        }
        let entry = open_entry(path)?;
        let current = winapi_util::file::information(&entry)?;
        let original = winapi_util::file::information(held)?;
        Ok(
            current.volume_serial_number() == original.volume_serial_number()
                && current.file_index() == original.file_index(),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(same_file(named, &held.metadata()?))
    }
}

/// Whether two metadata records identify the same filesystem entry.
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

/// Metadata at `full` without following a link at its last component;
/// `None` when nothing is there or a component above it is a file
/// (`NotFound` and `NotADirectory` both mean absent).
pub(super) fn metadata_if_present(
    path: &str,
    full: &Path,
) -> Result<Option<std::fs::Metadata>, Error> {
    match std::fs::symlink_metadata(full) {
        Ok(meta) => Ok(Some(meta)),
        Err(source)
            if matches!(
                source.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(source) => Err(classify(path, source)),
    }
}

/// Whether a walk or a stamp skips the entry named `name`: `.git` in any
/// case and `.DS_Store`, so a stamp covers what a walk reads.
pub(super) fn is_skipped(name: &str) -> bool {
    name.eq_ignore_ascii_case(".git") || name == ".DS_Store"
}

/// `base/name`, or `name` when `base` is empty.
fn join(base: &str, name: &str) -> String {
    match (base.is_empty(), name.is_empty()) {
        (true, _) => name.to_owned(),
        (false, true) => base.to_owned(),
        (false, false) => format!("{base}/{name}"),
    }
}

/// Split `path` into plain single-segment components beneath a root.
fn plain_parts(path: &str) -> Result<Vec<&std::ffi::OsStr>, Error> {
    let outside = || Error::OutsideRoot {
        path: path.to_owned(),
    };
    if path.is_empty() || path.contains('\\') || path.chars().any(char::is_control) {
        return Err(outside());
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        if !is_plain_segment(part) {
            return Err(outside());
        }
        let mut components = Path::new(part).components();
        let (Some(Component::Normal(normal)), None) = (components.next(), components.next()) else {
            return Err(outside());
        };
        parts.push(normal);
    }
    Ok(parts)
}

#[cfg(test)]
mod tests;
