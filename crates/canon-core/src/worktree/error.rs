//! Why a working-tree access failed: the typed `Error`, its stable codes and
//! kinds, and the translation of an operating-system error.

#[cfg(doc)]
use super::{FILE_CAP, TREE_CAP};
use cw_base::Kind;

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
    /// Another operation holds the worktree lock.
    #[error("{path}: another operation holds the worktree lock; run the command again")]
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

/// An OS error on `path`, named by what it means for the caller.
pub(super) fn classify(path: &str, source: std::io::Error) -> Error {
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
