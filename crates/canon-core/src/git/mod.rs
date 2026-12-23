//! Reads a repository's files at a commit from git objects; imports format and worktree.
//!
//! A vendored copy must correspond to a commit, so a canon is read from git
//! objects, never from a working tree (design §5.2). Running `git` is the
//! kit's: [`cw_git::Git::sealed`] gives the child a cleared environment with
//! no system or global config, no replace objects and no hooks, a deadline,
//! capped output and discovery confined to the root. This module is canon's
//! adapter over it and keeps canon's rules: the names a tree may hold (the
//! working tree's), `.DS_Store` skipped, [`FILE_CAP`] and [`TREE_CAP`]
//! checked from the listing before any blob is read, the mapping to
//! [`Tree`], and canon's stable error codes. The repository root and the
//! search path are handed in by composition; this module reads no
//! environment and discovers no root (STD-02 R3).

mod history;
pub(crate) mod mirror;

use cw_base::Kind;
use cw_git::{Call, Entry, EntryKind, Git, ObjectId, Rev};
use std::ffi::OsString;
use std::path::PathBuf;

use crate::format::{File, FileKind, Tree, is_plain_segment};
use crate::worktree::{FILE_CAP, TREE_CAP, Worktree};

/// The most bytes of `git ls-tree` output one listing may hold: the tree
/// cap, with room for each record's mode, id and size.
const LISTING_CAP: u64 = 80 << 20;

/// A git repository, beneath a root.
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

    /// The repository's `remote.origin.url`, when it has one.
    ///
    /// # Errors
    ///
    /// [`Error`] when `git` fails.
    pub(crate) fn origin(&self) -> Result<Option<String>, Error> {
        origin(&self.git("config")?)
    }

    /// Whether git itself accepts the root as a checkout's root: it holds a
    /// `.git` entry and `git rev-parse --show-toplevel` names the root
    /// itself. An empty or invalid `.git` entry, a `core.worktree` that
    /// redirects the working tree elsewhere, a missing `git` and any other
    /// failure are `false`.
    #[must_use]
    pub(crate) fn is_checkout(&self) -> bool {
        const CALL: &str = "rev-parse";
        let Ok(git) = self.git(CALL) else {
            return false;
        };
        let Ok(reply) = git.run(&Call::new(CALL).flag("--show-toplevel")) else {
            return false;
        };
        let Some(top) = toplevel(&reply.stdout) else {
            return false;
        };
        match (
            Worktree::new(top).resolved(),
            Worktree::new(self.root.clone()).resolved(),
        ) {
            (Ok(top), Ok(root)) => top == root,
            _ => false,
        }
    }

    /// The full commit id `rev` names.
    ///
    /// # Errors
    ///
    /// [`Error`] when `rev` could be read as an option, names no commit, or
    /// `git` fails.
    pub fn commit(&self, rev: &str) -> Result<String, Error> {
        Ok(self.object(rev)?.as_str().to_owned())
    }

    /// The immediate directories beneath `path` (`""` for the root) at
    /// `commit`, without traversing or reading their contents. Directories
    /// whose names are not UTF-8 plain path segments are omitted so callers
    /// can select a relevant directory without validating unrelated siblings.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` is not plain segments, the commit is unknown,
    /// `git` fails, or its listing cannot be read.
    pub(crate) fn paths(&self, commit: &str, path: &str) -> Result<Vec<String>, Error> {
        const CALL: &str = "ls-tree";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let prefix = plain(path)?;
        let tree = if prefix.is_empty() {
            commit.as_str().to_owned()
        } else {
            self.tree_id(commit.as_str(), &prefix)?
        };
        let rev = Rev::new(&tree).map_err(|err| translate(err, path))?;
        let reply = git
            .run(
                &Call::new(CALL)
                    .flag("-z")
                    .rev(&rev)
                    .stdout_cap(usize::try_from(LISTING_CAP).unwrap_or(usize::MAX)),
            )
            .map_err(|err| listing(err, path))?;
        let mut paths = Vec::new();
        for record in reply
            .stdout
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
        {
            let tab = record
                .iter()
                .position(|byte| *byte == b'\t')
                .ok_or(Error::Unreadable { call: CALL })?;
            let (meta, rest) = record.split_at(tab);
            let name = &rest[1..];
            if !meta.starts_with(b"040000 tree ") {
                continue;
            }
            let Ok(name) = std::str::from_utf8(name) else {
                continue;
            };
            if let Ok(name) = plain(name) {
                paths.push(name);
            }
        }
        Ok(paths)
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
        let git = self.git("rev-parse")?;
        let commit = object(&git, commit)?;
        let prefix = plain(path)?;
        let listed = git
            .entries_limited(&commit, &prefix, LISTING_CAP)
            .map_err(|err| listing(err, path))?;
        if listed.is_empty() && !prefix.is_empty() {
            return Err(Error::NotFound {
                path: path.to_owned(),
            });
        }
        let mut entries = Vec::with_capacity(listed.len());
        let mut total: u64 = 0;
        for entry in listed {
            let Some(entry) = named(entry)? else {
                continue;
            };
            if entry.size > FILE_CAP {
                return Err(Error::TooLarge {
                    path: join(&prefix, &entry.name),
                });
            }
            total = total.saturating_add(entry.size);
            entries.push(entry);
        }
        if total > TREE_CAP {
            let shown = if prefix.is_empty() { "." } else { &prefix };
            return Err(Error::TooLarge {
                path: shown.to_owned(),
            });
        }
        let objects: Vec<ObjectId> = entries
            .iter()
            .filter(|entry| entry.kind != FileKind::Other)
            .map(|entry| entry.object.clone())
            .collect();
        let mut contents = git
            .blobs(&objects, TREE_CAP)
            .map_err(|err| translate(err, path))?
            .into_iter();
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

    /// [`Repository::tree`], or an empty [`Tree`] when `path` is absent at
    /// `commit`: [`Error::NotFound`] and [`Error::NotDirectory`] both mean
    /// the commit holds no directory there.
    ///
    /// # Errors
    ///
    /// [`Error`] as [`Repository::tree`], except that absence is not one.
    pub(crate) fn tree_or_empty(&self, commit: &str, path: &str) -> Result<Tree, Error> {
        match self.tree(commit, path) {
            Err(Error::NotFound { .. } | Error::NotDirectory { .. }) => Ok(Tree::default()),
            other => other,
        }
    }

    /// The bytes of the file `path` at `commit`.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` is not plain segments, names nothing or no
    /// regular file at the commit, passes [`FILE_CAP`], the commit is
    /// unknown, or `git` fails.
    pub(crate) fn read(&self, commit: &str, path: &str) -> Result<Vec<u8>, Error> {
        let git = self.git("rev-parse")?;
        let commit = object(&git, commit)?;
        let path = plain(path)?;
        if path.is_empty() {
            return Err(Error::NotRegular { path });
        }
        let entry = match git.entry(&commit, &path) {
            Ok(Some(entry)) => entry,
            Ok(None) => return Err(Error::NotFound { path }),
            Err(cw_git::Error::NotFile { .. }) => return Err(Error::NotRegular { path }),
            Err(err) => return Err(translate(err, &path)),
        };
        if !matches!(entry.kind, EntryKind::File | EntryKind::Executable) {
            return Err(Error::NotRegular { path });
        }
        if entry.size.unwrap_or(0) > FILE_CAP {
            return Err(Error::TooLarge { path });
        }
        let mut blobs = git
            .blobs(&[entry.object], FILE_CAP)
            .map_err(|err| translate(err, &path))?
            .into_iter();
        blobs.next().ok_or(Error::Unreadable { call: "cat-file" })
    }

    /// The bytes of the file `path` at `commit`, a link followed to the file
    /// it names while that stays inside the repository, as git checks it out.
    ///
    /// # Errors
    ///
    /// As [`Repository::read`]; a link that leaves the repository, or a chain
    /// of more than eight, is [`Error::NotFound`].
    pub(crate) fn read_followed(&self, commit: &str, path: &str) -> Result<Vec<u8>, Error> {
        let git = self.git("rev-parse")?;
        let object_id = object(&git, commit)?;
        let mut path = plain(path)?;
        for _ in 0..8 {
            let entry = match git.entry(&object_id, &path) {
                Ok(Some(entry)) => entry,
                Ok(None) => return Err(Error::NotFound { path }),
                Err(cw_git::Error::NotFile { .. }) => return Err(Error::NotRegular { path }),
                Err(err) => return Err(translate(err, &path)),
            };
            if !matches!(entry.kind, EntryKind::Link) {
                return self.read(commit, &path);
            }
            let target = git
                .blobs(&[entry.object], FILE_CAP)
                .map_err(|err| translate(err, &path))?
                .into_iter()
                .next()
                .ok_or(Error::Unreadable { call: "cat-file" })?;
            let target = String::from_utf8_lossy(&target).into_owned();
            let base = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            path = beside(base, &target).ok_or(Error::NotFound { path: path.clone() })?;
        }
        Err(Error::NotFound { path })
    }

    /// The last commit at or before `commit` that changed `path`, `None`
    /// when none did.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` is not plain segments, the commit is unknown,
    /// or `git` fails.
    pub(crate) fn last_change(&self, commit: &str, path: &str) -> Result<Option<String>, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let path = plain(path)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, &path))?;
        let reply = git
            .run(
                &log_options(Call::new(CALL))
                    .flag("-1")
                    .flag("--format=%H")
                    .rev(&rev)
                    .path(path.as_str()),
            )
            .map_err(|err| translate(err, &path))?;
        if reply.stdout.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        hex_id(&reply.stdout)
            .map(Some)
            .ok_or(Error::Unreadable { call: CALL })
    }

    /// Whether the repository is a shallow clone, whose history stops at
    /// a graft, so a walk back may miss older commits.
    ///
    /// # Errors
    ///
    /// [`Error`] when `git` fails or prints neither `true` nor `false`.
    pub(crate) fn is_shallow(&self) -> Result<bool, Error> {
        shallow(&self.git("rev-parse")?)
    }

    /// A standard's git tree id, omitting the generated INDEX.md in format 2.
    pub(crate) fn standard_tree_id(
        &self,
        commit: &str,
        path: &str,
        format: u32,
    ) -> Result<String, Error> {
        let tree = self.tree_id(commit, path)?;
        if format == 1 {
            return Ok(tree);
        }
        let git = self.git("cat-file")?;
        let rev = Rev::new(&tree).map_err(|err| translate(err, path))?;
        let reply = git
            .run(
                &Call::new("cat-file")
                    .flag("tree")
                    .rev(&rev)
                    .stdout_cap(usize::try_from(LISTING_CAP).unwrap_or(usize::MAX)),
            )
            .map_err(|err| listing(err, path))?;
        let mut rest = reply.stdout.as_slice();
        let mut retained = Vec::new();
        while !rest.is_empty() {
            let invalid = || Error::Unreadable { call: "cat-file" };
            let nul = rest
                .iter()
                .position(|byte| *byte == 0)
                .ok_or_else(invalid)?;
            let end = nul + 1 + tree.len() / 2;
            let entry = rest.get(..end).ok_or_else(invalid)?;
            if entry[..nul].splitn(2, |byte| *byte == b' ').nth(1) != Some(b"INDEX.md") {
                retained.extend_from_slice(entry);
            }
            rest = &rest[end..];
        }
        let hash = git
            .run(
                &Call::new("hash-object")
                    .flag("-t")
                    .flag("tree")
                    .flag("--stdin")
                    .stdin(retained),
            )
            .map_err(|err| translate(err, path))?;
        hex_id(&hash.stdout).ok_or(Error::Unreadable {
            call: "hash-object",
        })
    }

    /// Every path the index tracks, relative to the root, with its kind
    /// from the index's mode: a link or a submodule is
    /// [`FileKind::Other`]. A path in conflict is listed once.
    ///
    /// # Errors
    ///
    /// [`Error`] when `git` fails or prints a listing that cannot be read.
    pub(crate) fn tracked(&self) -> Result<std::collections::BTreeMap<String, FileKind>, Error> {
        const CALL: &str = "ls-files";
        let git = self.git(CALL)?;
        let reply = git
            .run(
                &Call::new(CALL)
                    .flag("--stage")
                    .flag("-z")
                    .stdout_cap(usize::try_from(LISTING_CAP).unwrap_or(usize::MAX)),
            )
            .map_err(|err| listing(err, ""))?;
        let mut tracked = std::collections::BTreeMap::new();
        for record in reply
            .stdout
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
        {
            let unreadable = || Error::Unreadable { call: CALL };
            let tab = record
                .iter()
                .position(|byte| *byte == b'\t')
                .ok_or_else(unreadable)?;
            let (meta, rest) = record.split_at(tab);
            let Ok(name) = std::str::from_utf8(&rest[1..]) else {
                continue;
            };
            let kind = match meta.split(|byte| *byte == b' ').next() {
                Some(b"100644") => FileKind::Regular,
                Some(b"100755") => FileKind::Executable,
                Some(_) => FileKind::Other,
                None => return Err(unreadable()),
            };
            tracked.entry(name.to_owned()).or_insert(kind);
        }
        Ok(tracked)
    }

    /// The git blob id of `bytes`, in the repository's object format,
    /// hashed as they are: no filter or line-ending conversion applies, and
    /// nothing is written to the object store.
    ///
    /// # Errors
    ///
    /// [`Error`] when `git` fails or prints no object id.
    pub(crate) fn blob_id(&self, bytes: Vec<u8>) -> Result<String, Error> {
        const CALL: &str = "hash-object";
        let git = self.git(CALL)?;
        let reply = git
            .run(&Call::new(CALL).flag("--stdin").stdin(bytes))
            .map_err(|err| translate(err, ""))?;
        hex_id(&reply.stdout).ok_or(Error::Unreadable { call: CALL })
    }

    /// The git blob id of each file of `paths` in the working tree, hashed
    /// as [`Repository::blob_id`] hashes bytes, in one `git` run. Each path
    /// must name a regular file beneath the root and hold no line feed.
    /// Paths reach `git hash-object --stdin-paths` prefixed with `./`, so
    /// a leading `"` is hashed verbatim instead of C-unquoted by git.
    ///
    /// # Errors
    ///
    /// [`Error`] when a path holds a line feed, `git` fails (a file is
    /// missing or unreadable), or prints other than one id per path.
    pub(crate) fn blob_ids(&self, paths: &[String]) -> Result<Vec<String>, Error> {
        const CALL: &str = "hash-object";
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut stdin = Vec::new();
        for path in paths {
            let path = plain(path)?;
            stdin.extend_from_slice(b"./");
            stdin.extend_from_slice(path.as_bytes());
            stdin.push(b'\n');
        }
        let git = self.git(CALL)?;
        let reply = git
            .run(
                &Call::new(CALL)
                    .flag("--no-filters")
                    .flag("--stdin-paths")
                    .stdin(stdin)
                    .stdout_cap(paths.len().saturating_mul(65).saturating_add(1)),
            )
            .map_err(|err| translate(err, ""))?;
        let ids = reply
            .stdout
            .split_inclusive(|byte| *byte == b'\n')
            .map(hex_id)
            .collect::<Option<Vec<String>>>()
            .ok_or(Error::Unreadable { call: CALL })?;
        if ids.len() == paths.len() {
            Ok(ids)
        } else {
            Err(Error::Unreadable { call: CALL })
        }
    }

    /// For each path changed by a commit reachable from `HEAD`, the
    /// committer time of the newest such commit, in seconds since the Unix
    /// epoch, in one walk of the history: renames are not followed and a
    /// merge is compared with its first parent. Empty when `HEAD` names no
    /// commit.
    ///
    /// # Errors
    ///
    /// [`Error`] when `git` fails, prints past [`LISTING_CAP`], or prints a
    /// listing that cannot be read.
    pub(crate) fn last_changed(&self) -> Result<std::collections::BTreeMap<String, i64>, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let head = match object(&git, "HEAD") {
            Ok(head) => head,
            Err(Error::RevUnknown { .. }) => return Ok(std::collections::BTreeMap::new()),
            Err(err) => return Err(err),
        };
        let rev = Rev::new(head.as_str()).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(
                &log_options(Call::new(CALL))
                    .flag("--no-renames")
                    .flag("--diff-merges=first-parent")
                    .flag("--format=%x01%ct")
                    .flag("-z")
                    .flag("--name-only")
                    .rev(&rev)
                    .deadline(std::time::Duration::from_secs(300))
                    .stdout_cap(usize::try_from(LISTING_CAP).unwrap_or(usize::MAX)),
            )
            .map_err(|err| {
                if matches!(err, cw_git::Error::TooLarge { .. }) {
                    Error::Failed {
                        call: CALL,
                        status: None,
                        detail: "printed past its output cap".to_owned(),
                    }
                } else {
                    translate(err, "")
                }
            })?;
        let mut changed = std::collections::BTreeMap::new();
        let mut time: Option<i64> = None;
        for record in reply.stdout.split(|byte| *byte == 0) {
            let record = record.strip_prefix(b"\n").unwrap_or(record);
            if let Some(stamp) = record.strip_prefix(b"\x01") {
                let parsed = std::str::from_utf8(stamp)
                    .ok()
                    .and_then(|text| text.trim().parse::<i64>().ok())
                    .ok_or(Error::Unreadable { call: CALL })?;
                time = Some(parsed);
                continue;
            }
            if record.is_empty() {
                continue;
            }
            let (Some(time), Ok(name)) = (time, std::str::from_utf8(record)) else {
                continue;
            };
            changed.entry(name.to_owned()).or_insert(time);
        }
        Ok(changed)
    }

    /// File names at a commit for profile detection, without reading blobs.
    pub(crate) fn file_names(&self, commit: &str) -> Result<Vec<String>, Error> {
        let git = self.git("ls-tree")?;
        let commit = object(&git, commit)?;
        let entries = git
            .entries_limited(&commit, "", LISTING_CAP)
            .map_err(|err| listing(err, ""))?;
        let mut names = Vec::new();
        for entry in entries {
            if let Some(file) = named(entry)?
                && file.kind != FileKind::Other
            {
                names.push(file.name);
            }
        }
        Ok(names)
    }

    /// The git tree id of the directory `path` at `commit`, which pins a
    /// standard's every byte in `canon.lock`.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` is not plain segments, names no directory at
    /// the commit, the commit is unknown, or `git` fails.
    pub(crate) fn tree_id(&self, commit: &str, path: &str) -> Result<String, Error> {
        const CALL: &str = "ls-tree";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let path = plain(path)?;
        if path.is_empty() {
            return Err(Error::NotDirectory { path });
        }
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, &path))?;
        let reply = git
            .run(
                &Call::new(CALL)
                    .flag("-z")
                    .flag("--full-tree")
                    .rev(&rev)
                    .path(path.as_str()),
            )
            .map_err(|err| translate(err, &path))?;
        if reply.stdout.is_empty() {
            return Err(Error::NotFound { path });
        }
        let record = std::str::from_utf8(&reply.stdout)
            .ok()
            .and_then(|text| text.strip_suffix('\0'))
            .and_then(|text| text.split_once('\t'))
            .map(|(meta, _)| meta.split(' ').collect::<Vec<_>>())
            .ok_or(Error::Unreadable { call: CALL })?;
        match record.as_slice() {
            ["040000", "tree", id] => {
                hex_id(format!("{id}\n").as_bytes()).ok_or(Error::Unreadable { call: CALL })
            }
            [_, _, _] => Err(Error::NotDirectory { path }),
            _ => Err(Error::Unreadable { call: CALL }),
        }
    }

    /// Whether `commit` is reachable from one of the repository's
    /// remote-tracking refs of `origin` (`refs/remotes/origin/*`), as of its
    /// last fetch; in a full history, a commit the repository does not hold
    /// is not. `None` when the repository has no such ref, or when it is a
    /// shallow clone and no ref reaches the commit: a graft can hide the
    /// ancestry that would, so only a positive is proven there. Reads
    /// nothing over the network.
    ///
    /// # Errors
    ///
    /// [`Error`] when `commit` is not an object id or `git` fails.
    pub(crate) fn on_origin(&self, commit: &str) -> Result<Option<bool>, Error> {
        let git = self.git("for-each-ref")?;
        let tips = tips(&git, &["refs/remotes/origin/"])?;
        if tips.is_empty() {
            return Ok(None);
        }
        held(&git, commit, &tips)
    }

    /// Whether `commit` is reachable from one of `origin`'s branches or from a
    /// tag, as of the repository's last fetch; `None` when it is a shallow
    /// clone and none reaches the commit, as in [`Self::on_origin`]. With no
    /// branch and no tag, no commit is. Reads nothing over the network.
    ///
    /// # Errors
    ///
    /// [`Error`] when `commit` is not an object id or `git` fails.
    pub(crate) fn on_branch_or_tag(&self, commit: &str) -> Result<Option<bool>, Error> {
        let git = self.git("for-each-ref")?;
        let tips = tips(&git, &["refs/remotes/origin/", "refs/tags/"])?;
        held(&git, commit, &tips)
    }

    /// When the remote-tracking ref `reference` (`origin/main`, or
    /// `origin/HEAD`, which is followed to the branch it names) was last
    /// set by a fetch or clone: the time of its newest reflog entry, in
    /// seconds since the Unix epoch (when the ref was updated, not the
    /// committer date of the commit it names). `None` when the ref keeps no
    /// reflog entry (a clone whose ref was never moved, a reflog that
    /// expired or was disabled), or when that entry set the ref to a commit
    /// other than `commit`, the one the caller read, so the time is never
    /// another commit's. A fetch that found the ref already current writes
    /// no entry, so the time is when the ref last moved, and the clone may
    /// have been fetched since. Reads nothing over the network.
    ///
    /// # Errors
    ///
    /// [`Error`] when `reference` names no ref or `git` fails.
    pub(crate) fn fetched(&self, reference: &str, commit: &str) -> Result<Option<i64>, Error> {
        const CALL: &str = "reflog";
        let git = self.git(CALL)?;
        let mut full = format!("refs/remotes/{reference}");
        if reference.ends_with("/HEAD") {
            let rev = Rev::new(&full).map_err(|err| translate(err, ""))?;
            let reply = git
                .run(
                    &Call::new("symbolic-ref")
                        .flag("--quiet")
                        .rev(&rev)
                        .exits(&[0, 1]),
                )
                .map_err(|err| translate(err, ""))?;
            if reply.code == 0 {
                full = String::from_utf8(reply.stdout)
                    .map_err(|_| Error::Unreadable {
                        call: "symbolic-ref",
                    })?
                    .trim_end_matches('\n')
                    .to_owned();
            }
        }
        let rev = Rev::new(&full).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(
                &log_options(Call::new(CALL).flag("show"))
                    .flag("--format=%H %gd")
                    .flag("--date=unix")
                    .flag("-1")
                    .rev(&rev),
            )
            .map_err(|err| translate(err, ""))?;
        let text = String::from_utf8(reply.stdout).map_err(|_| Error::Unreadable { call: CALL })?;
        let line = text.trim();
        if line.is_empty() {
            return Ok(None);
        }
        // `<commit> <ref>@{<seconds>}`: the commit the entry set, and when.
        let (set, selector) = line
            .split_once(' ')
            .ok_or(Error::Unreadable { call: CALL })?;
        if set != commit {
            return Ok(None);
        }
        selector
            .rsplit_once("@{")
            .and_then(|(_, tail)| tail.strip_suffix('}'))
            .and_then(|seconds| seconds.parse().ok())
            .map(Some)
            .ok_or(Error::Unreadable { call: CALL })
    }

    /// The repository's physical root, for a `git` that runs `call` there:
    /// resolved, and holding its own `.git`.
    pub(super) fn root(&self, call: &'static str) -> Result<PathBuf, Error> {
        let worktree = Worktree::new(self.root.clone());
        let root = worktree.resolved().map_err(|err| Error::Failed {
            call,
            status: None,
            detail: format!("cannot change to {err}"),
        })?;
        if !Worktree::new(root.clone()).holds_git() {
            return Err(Error::Failed {
                call,
                status: None,
                detail: format!(
                    "not a git repository: {} holds no .git",
                    self.root.display()
                ),
            });
        }
        Ok(root)
    }

    /// The commit `rev` names, as the kit's id.
    fn object(&self, rev: &str) -> Result<ObjectId, Error> {
        object(&self.git("rev-parse")?, rev)
    }

    /// The kit's sealed `git` for this repository. The kit confines
    /// discovery to a physical root, so the root is resolved first; a root
    /// that cannot be resolved fails as `call` would have. The root must
    /// hold its own `.git` (a directory, or a linked worktree's file), so a
    /// bare repository or a `.git` directory given as the root is not read.
    fn git(&self, call: &'static str) -> Result<Git, Error> {
        Ok(Git::sealed(self.root(call)?, self.search_path.clone()))
    }
}

/// One entry of a listing, as canon reads it.
struct Named {
    name: String,
    kind: FileKind,
    object: ObjectId,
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
    #[error("{path:?}: not a plain path beneath the root")]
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
    #[error("git could not be started: {detail}")]
    Unavailable {
        /// Why the supervisor could not start it.
        detail: String,
    },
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
    /// A canon URL a mirror cannot be made from.
    #[error("invalid canon URL. Use a repository address without embedded credentials")]
    UrlInvalid {
        /// Redacted because the rejected address may contain credentials.
        url: String,
    },
    /// A canon URL in a transport a fetch does not use: only `https://`,
    /// `ssh://`, `git://` and the ssh form `host:path`.
    #[error("a canon is fetched only over https, ssh or git")]
    UrlUnsupported {
        /// Redacted because the rejected address may contain credentials.
        url: String,
    },
    /// The mirror at the URL's directory was cloned from another URL.
    #[error("the origin of mirror {mirror} does not match the declared canon URL")]
    MirrorMismatch {
        /// The mirror's directory.
        mirror: String,
        /// Redacted declaration.
        url: String,
        /// Redacted origin, or `none` when absent.
        origin: String,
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
            Self::Unavailable { .. } => "git_unavailable",
            Self::Failed { .. } => "git_failed",
            Self::Unreadable { .. } => "git_output_unreadable",
            Self::UrlInvalid { .. } => "canon_url_invalid",
            Self::UrlUnsupported { .. } => "canon_url_unsupported",
            Self::MirrorMismatch { .. } => "mirror_mismatch",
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
            | Self::NameInvalid { .. }
            | Self::MirrorMismatch { .. } => Kind::Refused,
            Self::UrlInvalid { .. } | Self::UrlUnsupported { .. } => Kind::Usage,
            Self::RevUnknown { .. } | Self::NotFound { .. } | Self::ObjectMissing { .. } => {
                Kind::NotFound
            }
            Self::Unavailable { .. } => Kind::Config,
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

/// The type git gives each of `objects` in the repository `git` runs in
/// (`commit`, `tag`, `tree`, `blob`), keyed by the id as given; an object
/// the repository does not hold is `missing`. Each id must be a full hex id.
pub(super) fn object_types(
    git: &Git,
    objects: impl IntoIterator<Item = String>,
) -> Result<std::collections::BTreeMap<String, String>, Error> {
    const CALL: &str = "cat-file";
    let mut input = String::new();
    for object in objects {
        if !matches!(object.len(), 40 | 64) || !object.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(Error::RevInvalid { rev: object });
        }
        input.push_str(&object);
        input.push('\n');
    }
    if input.is_empty() {
        return Ok(std::collections::BTreeMap::new());
    }
    let reply = git
        .run(
            &Call::new(CALL)
                .flag("--batch-check=%(objectname) %(objecttype)")
                .stdin(input)
                .stdout_cap(LISTING_CAP.try_into().unwrap_or(usize::MAX)),
        )
        .map_err(|err| translate(err, ""))?;
    let text = String::from_utf8(reply.stdout).map_err(|_| Error::Unreadable { call: CALL })?;
    let mut types = std::collections::BTreeMap::new();
    for line in text.lines() {
        let (object, kind) = line
            .split_once(' ')
            .ok_or(Error::Unreadable { call: CALL })?;
        types.insert(object.to_owned(), kind.to_owned());
    }
    Ok(types)
}

/// Whether `commit`, which the repository `git` runs in holds, is one of
/// the commits `tips` or an ancestor of one. Every tip must be a commit the
/// repository holds.
pub(super) fn reaches(git: &Git, commit: &str, tips: &[String]) -> Result<bool, Error> {
    const CALL: &str = "rev-list";
    if tips.is_empty() {
        return Ok(false);
    }
    if tips.iter().any(|tip| tip == commit) {
        return Ok(true);
    }
    let rev = Rev::new(commit).map_err(|_| Error::RevInvalid {
        rev: commit.to_owned(),
    })?;
    let excluded: String = tips.iter().map(|tip| format!("^{tip}\n")).collect();
    let reply = git
        .run(
            &Call::new(CALL)
                .flag("--max-count=1")
                .flag("--stdin")
                .rev(&rev)
                .stdin(excluded),
        )
        .map_err(|err| translate(err, ""))?;
    Ok(reply.stdout.iter().all(u8::is_ascii_whitespace))
}

/// The commits the refs under `prefixes` name in the repository `git` runs
/// in, annotated tags peeled once. A tag of anything else names none.
fn tips(git: &Git, prefixes: &[&'static str]) -> Result<Vec<String>, Error> {
    const CALL: &str = "for-each-ref";
    let mut call = Call::new(CALL)
        .flag("--format=%(if)%(*objectname)%(then)%(*objectname)%(else)%(objectname)%(end)")
        .stdout_cap(LISTING_CAP.try_into().unwrap_or(usize::MAX));
    for prefix in prefixes {
        call = call.flag(prefix);
    }
    let reply = git.run(&call).map_err(|err| translate(err, ""))?;
    let named: Vec<String> = String::from_utf8(reply.stdout)
        .map_err(|_| Error::Unreadable { call: CALL })?
        .lines()
        .map(ToOwned::to_owned)
        .collect();
    let types = object_types(git, named.iter().cloned())?;
    Ok(named
        .into_iter()
        .filter(|id| types.get(id).is_some_and(|kind| kind == "commit"))
        .collect())
}

/// [`settles`] for a `commit` the repository `git` runs in may not hold: in a
/// full history, one it lacks is reached by no tip.
fn held(git: &Git, commit: &str, tips: &[String]) -> Result<Option<bool>, Error> {
    let types = object_types(git, std::iter::once(commit.to_owned()))?;
    if types.get(commit).map(String::as_str) != Some("commit") {
        return Ok(if shallow(git)? { None } else { Some(false) });
    }
    settles(git, commit, tips)
}

/// Whether `commit`, which the repository `git` runs in holds, is one of
/// `tips` or an ancestor of one, where that can be proven: `Some(true)` when
/// a tip reaches it, `Some(false)` when none does in a full history, and
/// `None` when none does in a shallow clone, whose grafts can cut off the
/// ancestry that would reach it. Every tip must be a commit the repository
/// holds.
pub(super) fn settles(git: &Git, commit: &str, tips: &[String]) -> Result<Option<bool>, Error> {
    if reaches(git, commit, tips)? {
        Ok(Some(true))
    } else if shallow(git)? {
        Ok(None)
    } else {
        Ok(Some(false))
    }
}

/// Whether the repository `git` runs in is a shallow clone.
fn shallow(git: &Git) -> Result<bool, Error> {
    const CALL: &str = "rev-parse";
    let reply = git
        .run(&Call::new(CALL).flag("--is-shallow-repository"))
        .map_err(|err| translate(err, ""))?;
    match reply.stdout.trim_ascii() {
        b"true" => Ok(true),
        b"false" => Ok(false),
        _ => Err(Error::Unreadable { call: CALL }),
    }
}

/// `call`, a `log` or `reflog show`, with the output options every history
/// read states: no signatures, and no external diff or text conversion.
fn log_options(call: Call) -> Call {
    call.flag("--no-show-signature")
        .flag("--no-ext-diff")
        .flag("--no-textconv")
}

/// The path `git rev-parse --show-toplevel` printed: its bytes less the one
/// newline that ends the line, and nothing else. A path's own trailing
/// carriage return or newline is part of its name, and on Unix a path need
/// not be UTF-8. `None` for no path, or, where paths are text, bytes that
/// are not UTF-8.
fn toplevel(stdout: &[u8]) -> Option<PathBuf> {
    let path = stdout.strip_suffix(b"\n").unwrap_or(stdout);
    if path.is_empty() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(path)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(path).ok().map(PathBuf::from)
    }
}

/// The `remote.origin.url` of the repository `git` runs in, when it has one.
fn origin(git: &Git) -> Result<Option<String>, Error> {
    let reply = git
        .run(
            &Call::new("config")
                // Git fetch uses the first URL, whereas --get returns the last.
                // Keep embedded separators so multiple origins never match.
                .flag("--null")
                .flag("--get-all")
                .flag("remote.origin.url")
                .exits(&[0, 1]),
        )
        .map_err(|err| translate(err, ""))?;
    if reply.code != 0 {
        return Ok(None);
    }
    String::from_utf8(reply.stdout)
        .map(|text| Some(text.strip_suffix('\0').unwrap_or(&text).to_owned()))
        .map_err(|_| Error::Unreadable { call: "config" })
}

/// The commit `rev` names. Canon refuses a revision that could be read as
/// an option, or holds a newline, before the kit sees it.
fn object(git: &Git, rev: &str) -> Result<ObjectId, Error> {
    let invalid = || Error::RevInvalid {
        rev: rev.to_owned(),
    };
    if rev.is_empty() || rev.starts_with('-') || rev.contains(['\n', '\0']) {
        return Err(invalid());
    }
    let spec = Rev::new(rev).map_err(|_| invalid())?;
    git.commit(&spec).map_err(|err| translate(err, rev))
}

/// A listed entry with canon's rules applied: a name the working tree would
/// refuse fails, `.DS_Store` is skipped (`None`), a link or a submodule is
/// [`FileKind::Other`] with no size.
fn named(entry: Entry) -> Result<Option<Named>, Error> {
    let name = String::from_utf8(entry.path).map_err(|err| Error::NameInvalid {
        name: String::from_utf8_lossy(err.as_bytes()).into_owned(),
    })?;
    if name.is_empty() || plain(&name).is_err() {
        return Err(Error::OutsideRoot { path: name });
    }
    if name.rsplit('/').next() == Some(".DS_Store") {
        return Ok(None);
    }
    let (kind, size) = match entry.kind {
        EntryKind::File => (FileKind::Regular, entry.size.unwrap_or(0)),
        EntryKind::Executable => (FileKind::Executable, entry.size.unwrap_or(0)),
        EntryKind::Link | EntryKind::Submodule => (FileKind::Other, 0),
    };
    Ok(Some(Named {
        name,
        kind,
        object: entry.object,
        size,
    }))
}

/// A listing's failure as canon's. A listing past its cap is git printing
/// too much, as the old module's output cap reported it, not a file too
/// large.
fn listing(err: cw_git::Error, path: &str) -> Error {
    if matches!(err, cw_git::Error::TooLarge { .. }) {
        Error::Failed {
            call: "ls-tree",
            status: None,
            detail: "printed past its output cap".to_owned(),
        }
    } else {
        translate(err, path)
    }
}

/// The kit's failure as canon's, for the read of `path` (or the revision).
fn translate(err: cw_git::Error, path: &str) -> Error {
    match err {
        cw_git::Error::RevInvalid { rev } => Error::RevInvalid { rev },
        cw_git::Error::RevUnknown { rev } => Error::RevUnknown { rev },
        cw_git::Error::NotDirectory { .. } => Error::NotDirectory {
            path: path.to_owned(),
        },
        cw_git::Error::NotFile { .. } => Error::NotRegular {
            path: path.to_owned(),
        },
        cw_git::Error::ObjectMissing { object } => Error::ObjectMissing {
            object: object.as_str().to_owned(),
        },
        cw_git::Error::TooLarge { .. } => Error::TooLarge {
            path: if path.is_empty() { "." } else { path }.to_owned(),
        },
        cw_git::Error::Unavailable(source) => Error::Unavailable {
            detail: chain(&source),
        },
        cw_git::Error::Failed { call, code, stderr } => Error::Failed {
            call,
            status: code,
            detail: stderr
                .lines()
                .next()
                .unwrap_or("exited with an error")
                .to_owned(),
        },
        cw_git::Error::TimedOut { call, deadline } => Error::Failed {
            call,
            status: None,
            detail: format!("ran past its {}s deadline", deadline.as_secs()),
        },
        cw_git::Error::Interrupted { call, signal } => Error::Failed {
            call,
            status: None,
            detail: format!("interrupted by {}", signal.name()),
        },
        cw_git::Error::OutputLimit { call } => Error::Failed {
            call,
            status: None,
            detail: "printed past its output cap".to_owned(),
        },
        cw_git::Error::Unreadable { call } => Error::Unreadable { call },
    }
}

/// `err` and each of its sources, joined by `: `, so the cause the
/// supervisor saw (git not installed, permission denied) is kept.
fn chain(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(next) = source {
        text.push_str(": ");
        text.push_str(&next.to_string());
        source = next.source();
    }
    text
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
    if path.contains('\\') || path.chars().any(char::is_control) {
        return Err(outside());
    }
    for part in path.split('/') {
        if !is_plain_segment(part) {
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

/// A full object id printed on one line: 40 or 64 lowercase hex digits.
fn hex_id(stdout: &[u8]) -> Option<String> {
    let id = std::str::from_utf8(stdout).ok()?.strip_suffix('\n')?;
    let valid = matches!(id.len(), 40 | 64)
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    valid.then(|| id.to_owned())
}

#[cfg(test)]
mod tests;

/// The path a link in `base` (`""` for the root) pointing at `target` names,
/// normalized, or `None` when it is absolute or leaves the repository.
fn beside(base: &str, target: &str) -> Option<String> {
    if target.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
