//! Reads a repository's files at a commit from git objects; imports format and worktree.
//!
//! A vendored copy must correspond to a commit, so a canon is read from git
//! objects, never from a working tree (design §5.2). `git` runs as a child
//! under the kit's supervisor (`cw_supervise`): its own process group, a
//! deadline and capped output. The child gets a cleared environment, with
//! no system or global git config and no replace objects, so what it reads is
//! the repository's objects alone. The repository root and the search path
//! are handed in by composition; this module reads no environment and
//! discovers no root (STD-02 R3).

use crate::format::{File, FileKind, Tree};
use crate::worktree::{FILE_CAP, TREE_CAP};
use cw_base::Kind;
use cw_supervise::env::Allow;
use cw_supervise::{Cap, End, Run};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// How long one `git` call may run.
const DEADLINE: Duration = Duration::from_secs(60);

/// The most bytes one `git` call may print: the tree cap, with room for the
/// listing and the object headers.
const OUTPUT_CAP: usize = 80 << 20;

/// The most bytes of `git`'s stderr kept, for the first line of a failure.
const ERROR_CAP: usize = 64 << 10;

/// The variables a `git` child gets, besides the search path.
const CHILD_VARS: [(&str, &str); 7] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_LITERAL_PATHSPECS", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("LC_ALL", "C"),
];

/// A git repository, beneath an absolute root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    root: PathBuf,
    search_path: Option<OsString>,
}

impl Repository {
    /// A repository whose working tree is `root`, which composition resolved,
    /// with `git` found on `search_path` (the captured `PATH`).
    #[must_use]
    pub fn new(root: PathBuf, search_path: Option<OsString>) -> Self {
        Self { root, search_path }
    }

    /// The full commit id `rev` names.
    ///
    /// # Errors
    ///
    /// [`Error`] when `rev` could be read as an option, names no commit, or
    /// `git` fails.
    pub fn commit(&self, rev: &str) -> Result<String, Error> {
        if rev.is_empty() || rev.starts_with('-') || rev.contains(['\n', '\0']) {
            return Err(Error::RevInvalid {
                rev: rev.to_owned(),
            });
        }
        let spec = format!("{rev}^{{commit}}");
        let args = ["rev-parse", "--verify", "--quiet", spec.as_str()];
        let bytes = match self.git("rev-parse", &args, None) {
            Ok(bytes) => bytes,
            Err(Error::Failed {
                status: Some(1), ..
            }) => {
                return Err(Error::RevUnknown {
                    rev: rev.to_owned(),
                });
            }
            Err(other) => return Err(other),
        };
        let unreadable = || Error::Unreadable { call: "rev-parse" };
        let id = String::from_utf8(bytes).map_err(|_| unreadable())?;
        let id = id.trim();
        let hex = id.bytes().all(|byte| byte.is_ascii_hexdigit());
        if matches!(id.len(), 40 | 64) && hex {
            Ok(id.to_owned())
        } else {
            Err(unreadable())
        }
    }

    /// Every file beneath the directory `path` (`""` for the root) at
    /// `commit`, keyed relative to it, with its kind from the tree's mode: a
    /// link or a submodule is [`FileKind::Other`] and has no bytes.
    ///
    /// # Errors
    ///
    /// A name in the tree that the working tree would refuse (`..`, `.git`, a
    /// backslash) fails the read; `.DS_Store` is skipped, as there.
    ///
    /// [`Error`] when `path` or a name in the tree is not plain segments, names no directory at
    /// the commit, a file passes [`FILE_CAP`] or all of them [`TREE_CAP`],
    /// the commit is unknown, or `git` fails.
    pub fn tree(&self, commit: &str, path: &str) -> Result<Tree, Error> {
        let commit = self.commit(commit)?;
        let prefix = plain(path)?;
        let mut args = vec![
            "ls-tree",
            "-r",
            "-z",
            "--long",
            "--full-tree",
            commit.as_str(),
        ];
        if !prefix.is_empty() {
            args.extend(["--", prefix.as_str()]);
        }
        let listing = self.git("ls-tree", &args, None)?;
        let entries = listing_entries(&listing, &prefix)?;
        if entries.is_empty() && !prefix.is_empty() {
            return Err(Error::NotFound {
                path: path.to_owned(),
            });
        }
        let mut total: u64 = 0;
        for entry in &entries {
            if entry.size > FILE_CAP {
                return Err(Error::TooLarge {
                    path: join(&prefix, &entry.name),
                });
            }
            total = total.saturating_add(entry.size);
        }
        if total > TREE_CAP {
            let shown = if prefix.is_empty() {
                "."
            } else {
                prefix.as_str()
            };
            return Err(Error::TooLarge {
                path: shown.to_owned(),
            });
        }
        let objects: Vec<&str> = entries
            .iter()
            .filter(|entry| entry.kind != FileKind::Other)
            .map(|entry| entry.object.as_str())
            .collect();
        let mut contents = self.blobs(&objects)?.into_iter();
        let mut tree = Tree::default();
        for entry in entries {
            let bytes = if entry.kind == FileKind::Other {
                Vec::new()
            } else {
                contents
                    .next()
                    .ok_or(Error::Unreadable { call: "cat-file" })?
            };
            let file = File {
                kind: entry.kind,
                bytes,
            };
            tree.files.insert(entry.name, file);
        }
        Ok(tree)
    }

    /// The bytes of the file `path` at `commit`.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` is not plain segments, names nothing or no
    /// regular file at the commit, passes [`FILE_CAP`], the commit is
    /// unknown, or `git` fails.
    pub fn read(&self, commit: &str, path: &str) -> Result<Vec<u8>, Error> {
        let commit = self.commit(commit)?;
        let path = plain(path)?;
        if path.is_empty() {
            return Err(Error::NotRegular { path });
        }
        let args = [
            "ls-tree",
            "-z",
            "--long",
            "--full-tree",
            commit.as_str(),
            "--",
            path.as_str(),
        ];
        let listing = self.git("ls-tree", &args, None)?;
        let mut entries = listing_entries(&listing, "")?.into_iter();
        let Some(entry) = entries.next() else {
            return Err(Error::NotFound { path });
        };
        if entry.name != path || entry.kind == FileKind::Other || entries.next().is_some() {
            return Err(Error::NotRegular { path });
        }
        if entry.size > FILE_CAP {
            return Err(Error::TooLarge { path });
        }
        let mut blobs = self.blobs(&[entry.object.as_str()])?.into_iter();
        blobs.next().ok_or(Error::Unreadable { call: "cat-file" })
    }

    /// The bytes of each blob, in order, from one `git cat-file --batch`.
    fn blobs(&self, objects: &[&str]) -> Result<Vec<Vec<u8>>, Error> {
        if objects.is_empty() {
            return Ok(Vec::new());
        }
        let input: String = objects.iter().map(|object| format!("{object}\n")).collect();
        let args = ["cat-file", "--batch"];
        let output = self.git("cat-file", &args, Some(input.into_bytes()))?;
        let unreadable = || Error::Unreadable { call: "cat-file" };
        let mut found = Vec::with_capacity(objects.len());
        let mut rest = output.as_slice();
        for object in objects {
            let newline = rest
                .iter()
                .position(|byte| *byte == b'\n')
                .ok_or_else(unreadable)?;
            let header = std::str::from_utf8(rest.get(..newline).ok_or_else(unreadable)?)
                .map_err(|_| unreadable())?;
            if header == format!("{object} missing") {
                return Err(Error::ObjectMissing {
                    object: (*object).to_owned(),
                });
            }
            let mut fields = header.split(' ');
            let (Some(id), Some("blob"), Some(size), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(unreadable());
            };
            if id != *object {
                return Err(unreadable());
            }
            let size: usize = size.parse().map_err(|_| unreadable())?;
            let start = newline + 1;
            let end = start.checked_add(size).ok_or_else(unreadable)?;
            let bytes = rest.get(start..end).ok_or_else(unreadable)?;
            if rest.get(end) != Some(&b'\n') {
                return Err(unreadable());
            }
            found.push(bytes.to_vec());
            rest = rest.get(end + 1..).ok_or_else(unreadable)?;
        }
        Ok(found)
    }

    /// Run `git -C <root> <args>` and return its stdout.
    fn git(
        &self,
        call: &'static str,
        args: &[&str],
        stdin: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, Error> {
        let mut command = Command::new("git");
        // `--git-dir` names the root's own `.git` (a directory, or a linked
        // worktree's file), so git never searches for a repository: a root
        // that is a plain directory inside another one fails, even when the
        // root is relative and a ceiling could not name its parent.
        command
            .arg("-C")
            .arg(&self.root)
            .arg("--git-dir=.git")
            .args(args);
        let path = self
            .search_path
            .iter()
            .map(|value| (OsString::from("PATH"), value.clone()));
        Allow::names(["PATH"]).apply_from(&mut command, path);
        command.envs(CHILD_VARS);
        let mut run = Run::new(command, DEADLINE)
            .stdout(Cap::kill(OUTPUT_CAP))
            .stderr(Cap::truncate(ERROR_CAP));
        if let Some(bytes) = stdin {
            run = run.stdin(bytes);
        }
        let outcome = run.run().map_err(Error::Unavailable)?;
        let (status, detail) = match outcome.end {
            End::Exited(status) if status.success() => return Ok(outcome.stdout.bytes),
            End::Exited(status) => {
                let stderr = String::from_utf8_lossy(&outcome.stderr.bytes);
                let first = stderr.lines().next().unwrap_or("exited with an error");
                (status.code(), first.to_owned())
            }
            End::TimedOut => (
                None,
                format!("ran past its {}s deadline", DEADLINE.as_secs()),
            ),
            End::OutputLimit => (None, "printed past its output cap".to_owned()),
        };
        Err(Error::Failed {
            call,
            status,
            detail,
        })
    }
}

/// One entry of a `git ls-tree --long` listing.
struct Entry {
    name: String,
    kind: FileKind,
    object: String,
    size: u64,
}

/// Why reading git objects failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The revision is empty or starts with `-`, so it could be read as an
    /// option.
    #[error("{rev:?} is not a revision")]
    RevInvalid {
        /// The revision as given.
        rev: String,
    },
    /// The revision names no commit.
    #[error("{rev}: no such commit")]
    RevUnknown {
        /// The revision as given.
        rev: String,
    },
    /// The directory is not plain segments beneath the root.
    #[error("{path}: not a plain path beneath the root")]
    OutsideRoot {
        /// The path as given.
        path: String,
    },
    /// The file or directory does not exist at the commit.
    #[error("{path}: not in the commit")]
    NotFound {
        /// The path as given.
        path: String,
    },
    /// The path names a file, not a directory, at the commit.
    #[error("{path}: not a directory at the commit")]
    NotDirectory {
        /// The path as given.
        path: String,
    },
    /// The path names a directory, a link or a submodule, not a regular file,
    /// at the commit.
    #[error("{path}: not a regular file at the commit")]
    NotRegular {
        /// The path as given.
        path: String,
    },
    /// A file is larger than [`FILE_CAP`], or the tree past [`TREE_CAP`].
    #[error("{path}: larger than the read cap")]
    TooLarge {
        /// The file or directory.
        path: String,
    },
    /// A name in the commit's tree is not UTF-8.
    #[error("{name}: a name in the tree that is not UTF-8")]
    NameInvalid {
        /// The name, with invalid bytes replaced.
        name: String,
    },
    /// An object the commit's tree names is not in the repository (a shallow
    /// or partial clone, or a pruned object).
    #[error("{object}: not in the repository")]
    ObjectMissing {
        /// The object id.
        object: String,
    },
    /// `git` could not be started.
    #[error("git could not be started: {0}")]
    Unavailable(#[source] cw_supervise::Error),
    /// `git` failed, ran past its deadline or printed past its cap.
    #[error("git {call} failed: {detail}")]
    Failed {
        /// The subcommand.
        call: &'static str,
        /// Its exit code, when it exited on its own.
        status: Option<i32>,
        /// The first line of its stderr, or why it stopped.
        detail: String,
    },
    /// `git` printed something this module cannot read.
    #[error("git {call} printed output that could not be read")]
    Unreadable {
        /// The subcommand.
        call: &'static str,
    },
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::RevInvalid { .. } => "rev_invalid",
            Self::RevUnknown { .. } => "rev_unknown",
            Self::OutsideRoot { .. } => "path_outside_root",
            Self::NotFound { .. } => "file_not_found",
            Self::NotDirectory { .. } => "path_not_directory",
            Self::NotRegular { .. } => "path_not_regular",
            Self::TooLarge { .. } => "file_too_large",
            Self::NameInvalid { .. } => "path_name_invalid",
            Self::ObjectMissing { .. } => "object_missing",
            Self::Unavailable(_) => "git_unavailable",
            Self::Failed { .. } => "git_failed",
            Self::Unreadable { .. } => "git_output_unreadable",
        }
    }

    /// How the failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::RevInvalid { .. }
            | Self::OutsideRoot { .. }
            | Self::NotDirectory { .. }
            | Self::NotRegular { .. }
            | Self::TooLarge { .. }
            | Self::NameInvalid { .. } => Kind::Refused,
            Self::RevUnknown { .. } | Self::NotFound { .. } | Self::ObjectMissing { .. } => {
                Kind::NotFound
            }
            Self::Unavailable(_) => Kind::Config,
            Self::Failed { .. } => Kind::Io,
            Self::Unreadable { .. } => Kind::Internal,
        }
    }
}

impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        Self::new(err.kind(), err.code(), err)
    }
}

/// The entries of a `-z --long` listing under `prefix`, keyed relative to it.
fn listing_entries(listing: &[u8], prefix: &str) -> Result<Vec<Entry>, Error> {
    let unreadable = || Error::Unreadable { call: "ls-tree" };
    let mut entries = Vec::new();
    for record in listing
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(unreadable)?;
        let (meta, name) = (record.get(..tab), record.get(tab + 1..));
        let meta = std::str::from_utf8(meta.ok_or_else(unreadable)?).map_err(|_| unreadable())?;
        let name = name.ok_or_else(unreadable)?;
        let name = std::str::from_utf8(name).map_err(|_| Error::NameInvalid {
            name: String::from_utf8_lossy(name).into_owned(),
        })?;
        let mut fields = meta.split_whitespace();
        let (Some(mode), Some(_type), Some(object), Some(size), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(unreadable());
        };
        let name = if prefix.is_empty() {
            name
        } else if name == prefix {
            return Err(Error::NotDirectory {
                path: prefix.to_owned(),
            });
        } else {
            name.strip_prefix(prefix)
                .and_then(|rest| rest.strip_prefix('/'))
                .ok_or_else(unreadable)?
        };
        if plain(name).is_err() || name.is_empty() {
            return Err(Error::OutsideRoot {
                path: name.to_owned(),
            });
        }
        if name.rsplit('/').next() == Some(".DS_Store") {
            continue;
        }
        let kind = match mode {
            "100644" | "100664" => FileKind::Regular,
            "100755" => FileKind::Executable,
            _ => FileKind::Other,
        };
        let size = if kind == FileKind::Other {
            0
        } else if size == "BAD" {
            return Err(Error::ObjectMissing {
                object: object.to_owned(),
            });
        } else {
            size.parse().map_err(|_| unreadable())?
        };
        entries.push(Entry {
            name: name.to_owned(),
            kind,
            object: object.to_owned(),
            size,
        });
    }
    Ok(entries)
}

/// `path` as plain `/`-joined segments, or `""` for the root: the same
/// segments the working tree accepts.
fn plain(path: &str) -> Result<String, Error> {
    if path.is_empty() {
        return Ok(String::new());
    }
    let outside = || Error::OutsideRoot {
        path: path.to_owned(),
    };
    if path.contains(['\\', '\0']) {
        return Err(outside());
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.eq_ignore_ascii_case(".git") {
            return Err(outside());
        }
    }
    Ok(path.to_owned())
}

/// `base/name`, or `name` when `base` is empty.
fn join(base: &str, name: &str) -> String {
    if base.is_empty() {
        name.to_owned()
    } else {
        format!("{base}/{name}")
    }
}
