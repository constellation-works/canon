//! Reads of a working tree: a file's bytes, a directory's files, and whether
//! a path exists or is a directory.

use std::io::Read as _;
use std::path::Path;

use super::error::classify;
use super::{Error, FILE_CAP, TREE_CAP, Worktree, join};
use crate::format::{File, FileKind, Tree};

impl Worktree {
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
        let file = std::fs::File::open(&full).map_err(|source| classify(path, source))?;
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

    /// The names immediately under a contained directory, without following its children.
    pub(crate) fn names(&self, path: &str) -> Result<Vec<String>, Error> {
        let full = self.contained(path)?;
        std::fs::read_dir(&full)
            .map_err(|source| classify(path, source))?
            .map(|entry| {
                entry
                    .map_err(|source| classify(path, source))?
                    .file_name()
                    .into_string()
                    .map_err(|_| Error::NameInvalid {
                        path: path.to_owned(),
                    })
            })
            .collect()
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
        let mut tree = Tree::default();
        let mut total = 0u64;
        self.walk(path, |child, kind| {
            let bytes = if kind == FileKind::Other {
                Vec::new()
            } else {
                self.read(&join(path, &child))?
            };
            total = total.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
            if total > TREE_CAP {
                return Err(Error::TooLarge {
                    path: if path.is_empty() { "." } else { path }.to_owned(),
                });
            }
            tree.files.insert(child, File { kind, bytes });
            Ok(())
        })?;
        Ok(tree)
    }

    /// Inventory repository files for profile detection without reading their contents.
    pub(crate) fn file_names(&self) -> Result<Vec<String>, Error> {
        let mut names = Vec::new();
        self.walk("", |name, kind| {
            if kind != FileKind::Other {
                names.push(name);
            }
            Ok(())
        })?;
        Ok(names)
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

    /// Whether `path` is a regular file, not following a link at its end;
    /// `false` when nothing is there, a link is on the way or at its end, or
    /// a component above it is a file.
    ///
    /// # Errors
    ///
    /// [`Error`] when the path leaves the root or the check fails.
    pub(crate) fn is_file(&self, path: &str) -> Result<bool, Error> {
        let full = match self.contained(path) {
            Ok(full) => full,
            Err(Error::Link { .. } | Error::NotFound { .. } | Error::NotDirectory { .. }) => {
                return Ok(false);
            }
            Err(err) => return Err(err),
        };
        match std::fs::symlink_metadata(&full) {
            Ok(meta) => Ok(meta.is_file()),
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

    fn walk(
        &self,
        path: &str,
        mut visit: impl FnMut(String, FileKind) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let base = if path.is_empty() {
            self.root.clone()
        } else {
            self.contained(path)?
        };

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
                    let executable = is_executable(&entry.path());
                    let kind = if executable {
                        FileKind::Executable
                    } else {
                        FileKind::Regular
                    };
                    visit(child, kind)?;
                } else {
                    visit(child, FileKind::Other)?;
                }
            }
        }
        Ok(())
    }

    /// Check an already contained path for an entry.
    fn exists_at(&self, path: &str, full: &Path) -> Result<bool, Error> {
        match std::fs::symlink_metadata(full) {
            Ok(_) => Ok(true),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(classify(path, source)),
        }
    }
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
