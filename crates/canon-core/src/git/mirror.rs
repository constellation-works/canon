//! A canon's mirror under the data directory, and [`published`], which asks
//! a canon's URL whether it has a commit: the one place canon touches the
//! network (design §5.2).
//!
//! A mirror is a clone with no checkout at `<data dir>/canons/<key>`, the
//! key being the URL made safe as one directory name. It is a working
//! repository, not a bare one, so [`super::Repository`] reads it like any
//! clone; its default commit is `origin/HEAD`, the remote's default branch
//! as of the last fetch. Unlike every other read, `git` runs here with the
//! operator's profile and an allow-listed environment, so their credential
//! helpers, ssh agent and proxies apply.

use cw_git::{Call, Git};
use sha2::{Digest as _, Sha256};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{Error, Repository, origin, translate};
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

/// The ref a mirror's default commit is read from.
pub(crate) const DEFAULT_REV: &str = "refs/remotes/origin/HEAD";

/// The file in a mirror's root that says when its last completed fetch began,
/// in RFC 3339. A mirror without it was last fetched by a canon that kept tags
/// the source had dropped, so it proves nothing about the source.
const FETCHED: &str = ".canon-fetched";

/// The deadline of a clone or a fetch, which crosses the network.
const DEADLINE: Duration = Duration::from_secs(300);

/// What an update makes equal to the source, forced and pruned: its branches,
/// as `origin`'s, and its tags. A name left behind would still be readable as
/// `sync --to <name>`.
const REFSPECS: [&str; 2] = [
    "+refs/heads/*:refs/remotes/origin/*",
    "+refs/tags/*:refs/tags/*",
];

/// The most `ls-remote` output read: a remote may hold many branches.
const LISTING: usize = 16 << 20;

/// Placeholder for URL fields in public errors.
const REDACTED: &str = "[redacted]";

/// Marks a first clone whose default has not yet been settled.
const UNSETTLED: &str = ".canon-unsettled";

/// Distinguishes staging directories created by concurrent fetches in one process.
static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A canon's mirror.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mirror {
    url: String,
    canons: PathBuf,
    key: String,
    vars: Vec<(OsString, OsString)>,
}

impl Mirror {
    /// The mirror of `url` under `canons`, fetched with the operator's
    /// variables `vars`.
    ///
    /// # Errors
    ///
    /// [`Error::UrlInvalid`] when the URL is empty, starts with `-`, holds
    /// a control character, embeds credentials, or leaves no name for its directory;
    /// [`Error::UrlUnsupported`] when it is not `https://`, `ssh://`,
    /// `git://` or the ssh form `[user@]host:path`, so a local path, `file://`
    /// or a remote helper (`<helper>::`) is never fetched.
    pub(crate) fn new(
        url: &str,
        canons: PathBuf,
        vars: Vec<(OsString, OsString)>,
    ) -> Result<Self, Error> {
        validate_url(url)?;
        let key = key(url).ok_or_else(invalid_url)?;
        validate_fetch(url)?;
        Ok(Self {
            url: url.to_owned(),
            canons,
            key,
            vars,
        })
    }

    /// The mirror's directory.
    #[must_use]
    pub(crate) fn path(&self) -> PathBuf {
        self.canons.join(&self.key)
    }

    /// Whether the mirror has been fetched.
    #[must_use]
    pub(crate) fn exists(&self) -> bool {
        let mirror = Worktree::new(self.path());
        mirror.holds_git() && matches!(mirror.exists(UNSETTLED), Ok(false))
    }

    /// The mirror as a repository to read commits from, finding `git` on
    /// `search_path`, once its origin is the declared URL.
    ///
    /// # Errors
    ///
    /// [`Error::MirrorMismatch`] when the mirror was cloned from another
    /// URL; [`Error`] when `git` fails.
    pub(crate) fn repository(&self, search_path: Option<OsString>) -> Result<Repository, Error> {
        let repository = Repository::new(self.path(), search_path);
        self.verify(repository.origin()?)?;
        Ok(repository)
    }

    /// Whether the source had `commit` on a branch or tag at this mirror's last
    /// fetch, finding `git` on `search_path`. It reads the mirror and asks the
    /// source nothing. `None` when there is no mirror, or none that says when
    /// it was fetched.
    ///
    /// # Errors
    ///
    /// [`Error::MirrorMismatch`] when the mirror was cloned from another URL;
    /// [`Error`] when the mirror cannot be read or `git` fails.
    pub(crate) fn confirm(
        &self,
        commit: &str,
        search_path: Option<OsString>,
    ) -> Result<Option<Confirmed>, Error> {
        if !self.exists() {
            return Ok(None);
        }
        // Read before the refs: a fetch in between only makes them newer.
        let stamp = match Worktree::new(self.path()).read(FETCHED) {
            Ok(bytes) => String::from_utf8(bytes).unwrap_or_default(),
            Err(WorktreeError::NotFound { .. }) => return Ok(None),
            Err(err) => return Err(failed("fetch", &err)),
        };
        let fetched = stamp.trim_end();
        if OffsetDateTime::parse(fetched, &Rfc3339).is_err() {
            return Ok(None);
        }
        let on_source = self.repository(search_path)?.on_branch_or_tag(commit)?;
        Ok(Some(Confirmed {
            fetched: fetched.to_owned(),
            on_source,
        }))
    }

    /// Clone the mirror, or bring an existing one up to date, and record
    /// `now`, when this fetch began.
    ///
    /// # Errors
    ///
    /// [`Error`] when the canons directory cannot be made or `git` fails.
    pub(crate) fn fetch(&self, now: OffsetDateTime) -> Result<Fetched, Error> {
        if self.exists() {
            let root = resolved(&Worktree::new(self.path()), "fetch")?;
            let git = self.git(root);
            self.verify(origin(&git)?)?;
            let mut call = Call::new("fetch")
                .flag("--quiet")
                .flag("--prune")
                .flag("origin");
            for refspec in REFSPECS {
                call = call.flag(refspec);
            }
            run(&git, &call)?;
            settle(&git)?;
            self.stamp(now)?;
            return Ok(Fetched::Updated);
        }
        let canons = Worktree::new(self.canons.clone());
        canons.make_root().map_err(|err| Error::Failed {
            call: "clone",
            status: None,
            detail: err.to_string(),
        })?;
        let root = resolved(&canons, "clone")?;
        // Clone beside the mirror, then move it into place and settle its
        // default in the final directory, where an update settles it too: a
        // Git configuration scoped to the mirror's path (`includeIf "gitdir:"`)
        // must reach the first discovery as it reaches later ones. Until
        // discovery finishes the marker keeps it unavailable to readers. If it
        // fails the mirror is removed. The staging directory is
        // created exclusively under a name this attempt chose, so a clone
        // another process is making is never touched.
        let staging = staging_name();
        canons
            .create_new_dir(&staging)
            .map_err(|err| failed("clone", &err))?;
        let cloned = run(
            &self.git(root),
            &Call::new("clone")
                .flag("--quiet")
                .flag("--no-checkout")
                .path(&self.url)
                .path(&staging),
        )
        .and_then(|()| {
            Worktree::new(self.canons.join(&staging))
                .create(UNSETTLED, b"", Mode::Plain)
                .map_err(|err| failed("clone", &err))?;
            canons.rename_dir(&staging, &self.key).map_err(|err| {
                // The rename can land and the sync of its parent fail after:
                // then the mirror is already visible and this attempt owns it.
                if matches!(canons.exists(&staging), Ok(false)) {
                    published_unsettled(&canons, &self.key, &staging, &err)
                } else {
                    failed("clone", &err)
                }
            })
        });
        if let Err(err) = cloned {
            // Best effort: this attempt created the directory, so it may remove
            // it. A leftover from an interrupted run is never exposed and never
            // removed, since no later attempt can prove it owns one.
            let _ignored = canons.remove_dir(&staging);
            return Err(err);
        }
        // Clone installs whatever default Git picks for an ambiguous detached
        // `HEAD`; apply the policy an update does.
        let settled = resolved(&Worktree::new(self.path()), "clone")
            .and_then(|root| settle(&self.git(root)))
            .and_then(|()| self.stamp(now));
        if let Err(err) = settled {
            return Err(withdrawn(&canons, &self.key, &staging, err));
        }
        let mirror = Worktree::new(self.path());
        if let Err(err) = mirror.remove_file(UNSETTLED) {
            // The unlink may have succeeded before its directory sync failed.
            // Restore the guard before withdrawal in case withdrawal fails.
            let _ignored = mirror.create(UNSETTLED, b"", Mode::Plain);
            return Err(withdrawn(
                &canons,
                &self.key,
                &staging,
                failed("clone", &err),
            ));
        }
        Ok(Fetched::Cloned)
    }

    /// Record that the fetch which began at `now` completed.
    fn stamp(&self, now: OffsetDateTime) -> Result<(), Error> {
        let at = now
            .replace_nanosecond(0)
            .unwrap_or(now)
            .format(&Rfc3339)
            .map_err(|err| failed("fetch", &err))?;
        Worktree::new(self.path())
            .write(FETCHED, format!("{at}\n").as_bytes(), Mode::Plain)
            .map_err(|err| failed("fetch", &err))
    }

    /// Refuse a mirror whose `remote.origin.url` is not the declared URL:
    /// two URLs folded to one name, or a directory put there by hand.
    fn verify(&self, origin: Option<String>) -> Result<(), Error> {
        match origin {
            Some(found) if found == self.url => Ok(()),
            found => Err(Error::MirrorMismatch {
                mirror: self.path().display().to_string(),
                url: REDACTED.to_owned(),
                origin: if found.is_some() { REDACTED } else { "none" }.to_owned(),
            }),
        }
    }

    /// `git` at `root` with the operator's profile.
    fn git(&self, root: PathBuf) -> Git {
        Git::operator(root, self.vars.clone()).deadline(DEADLINE)
    }
}

/// What a mirror says of a commit, as of its last fetch.
pub(crate) struct Confirmed {
    /// When that fetch began, in RFC 3339.
    pub(crate) fetched: String,
    /// Whether one of the source's branches or tags reached the commit;
    /// `None` when the mirror is shallow and shows none that does.
    pub(crate) on_source: Option<bool>,
}

/// What a fetch did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fetched {
    /// The mirror was cloned.
    Cloned,
    /// An existing mirror was updated.
    Updated,
}

/// Why the published mirror could not be cleanly withdrawn.
enum WithdrawalFailure {
    /// An entry occupies the public key after this attempt's clone failed.
    FinalKeyOccupied {
        key: PathBuf,
        reason: String,
        marker: Option<bool>,
        staging: Option<PathBuf>,
    },
    /// The public key is clear, but private staging cleanup failed.
    StagingLeft {
        path: PathBuf,
        reason: String,
        marker: Option<bool>,
    },
    /// The filesystem did not let us verify whether the final key is clear.
    Unconfirmed { path: PathBuf, reason: String },
}

impl WithdrawalFailure {
    /// The location and recovery action to include in a fetch error.
    fn recovery(&self) -> String {
        match self {
            Self::FinalKeyOccupied {
                key,
                reason,
                marker,
                staging,
            } => {
                let marker = marker_note(key, *marker);
                let staging = staging.as_ref().map_or_else(String::new, |path| {
                    format!(
                        "; a private staging path also remains at {}",
                        path.display()
                    )
                });
                format!(
                    "the final mirror key remains occupied at {} ({reason}){marker}{staging}; inspect that entry before retrying",
                    key.display()
                )
            }
            Self::StagingLeft {
                path,
                reason,
                marker,
            } => {
                let marker = marker_note(path, *marker);
                format!(
                    "the public mirror key is clear; a private staging directory remains at {} ({reason}){marker}; retry the fetch without removing it",
                    path.display()
                )
            }
            Self::Unconfirmed { path, reason } => format!(
                "mirror withdrawal could not be confirmed at {} ({reason}); inspect the final mirror key before retrying",
                path.display()
            ),
        }
    }
}

/// Whether `commit`, which `repository` holds, is on the remote at `url`:
/// one of the commits its branches and tags advertise, or an ancestor of
/// one; another ref, such as a pull request's, does not count. `git`
/// runs with the operator's variables `vars`, as a fetch's does, so their
/// credentials apply. The refs are listed with `ls-remote`; the history of
/// any advertised tip `repository` lacks is fetched into it first, by ref
/// name, as objects only: no ref, tag or `FETCH_HEAD` is written. A local
/// path is read like any remote; a remote helper (`<helper>::`) never is.
/// `Some(true)` when an advertised tip reaches the commit, `Some(false)`
/// when none does in `repository`'s full history, and `None` when none
/// does and `repository` is a shallow clone, whose grafts can cut off the
/// ancestry that would: there the answer is unknown, never `false`.
///
/// # Errors
///
/// [`Error::UrlInvalid`] when the URL is empty, starts with `-`, holds a
/// control character, embeds credentials or names a remote helper; [`Error`] when the remote
/// cannot be listed or fetched from, or `git` fails.
pub(crate) fn published(
    repository: &Repository,
    url: &str,
    commit: &str,
    vars: Vec<(OsString, OsString)>,
) -> Result<Option<bool>, Error> {
    validate_publication(url)?;
    let git = Git::operator(repository.root("ls-remote")?, vars).deadline(DEADLINE);
    let listed = git
        .run(
            &Call::new("ls-remote")
                .path(url)
                .path("refs/heads/*")
                .path("refs/tags/*")
                .stdout_cap(LISTING),
        )
        .map_err(|err| translate(err, ""))?;
    let listed =
        String::from_utf8(listed.stdout).map_err(|_| Error::Unreadable { call: "ls-remote" })?;
    // Each ref's target, peeled through an annotated tag where the listing
    // gives the peeled id.
    let mut refs: std::collections::BTreeMap<&str, (&str, Option<&str>)> =
        std::collections::BTreeMap::new();
    for line in listed.lines() {
        let (object, name) = line
            .split_once('\t')
            .ok_or(Error::Unreadable { call: "ls-remote" })?;
        if let Some(tagged) = name.strip_suffix("^{}") {
            if let Some(entry) = refs.get_mut(tagged) {
                entry.1 = Some(object);
            }
        } else {
            refs.insert(name, (object, None));
        }
    }
    if refs
        .values()
        .any(|(object, peeled)| peeled.unwrap_or(object) == commit)
    {
        return Ok(Some(true));
    }
    let types = super::object_types(&git, refs.values().map(|(object, _)| (*object).to_owned()))?;
    let missing: Vec<&str> = refs
        .iter()
        .filter(|(_, (object, _))| types.get(*object).is_none_or(|kind| kind == "missing"))
        .map(|(name, _)| *name)
        .collect();
    if !missing.is_empty() {
        let mut call = Call::new("fetch")
            .flag("--quiet")
            .flag("--no-tags")
            .flag("--no-write-fetch-head")
            .flag("--no-recurse-submodules")
            .path(url);
        for name in &missing {
            call = call.path(*name);
        }
        run(&git, &call)?;
    }
    let tips: Vec<String> = refs
        .values()
        .map(|(object, peeled)| peeled.unwrap_or(object).to_owned())
        .collect();
    let types = super::object_types(&git, tips.iter().cloned())?;
    let tips: Vec<String> = tips
        .into_iter()
        .filter(|tip| types.get(tip).is_some_and(|kind| kind == "commit"))
        .collect();
    super::settles(&git, commit, &tips)
}

/// The commit `rev` names in the mirror `repository`, whose branches are only
/// `origin`'s. `HEAD` and its alias `@` are the remote's default and
/// `origin/<name>` always the remote's branch, though Git would take a tag
/// of that name first. Any other name is read as Git reads it, then as a
/// branch of the remote.
///
/// # Errors
///
/// [`Error::RevUnknown`] when nothing in the mirror has the name; [`Error`]
/// when `rev` is not one `git` can be given or `git` fails.
pub(crate) fn commit(repository: &Repository, rev: &str) -> Result<String, Error> {
    if let Some(suffix) = rev.strip_prefix("HEAD")
        && (suffix.is_empty() || suffix.starts_with(['~', '^', ':']) || suffix.starts_with("@{"))
    {
        return repository.commit(&format!("{DEFAULT_REV}{suffix}"));
    }
    // Git's `@` is its alias for `HEAD`, and the mirror's own `HEAD` is
    // unborn. It is the alias alone or before a revision operator: `~`, `^`
    // and `:` never occur in a ref name, nor does `@{`. Any other name that
    // starts with `@` (a branch or tag such as `@topic`, `@+topic` or `@@`)
    // is read as a ref.
    if let Some(suffix) = rev.strip_prefix('@')
        && (suffix.is_empty() || suffix.starts_with(['~', '^', ':', '{']))
    {
        return repository.commit(&format!("{DEFAULT_REV}{suffix}"));
    }
    if rev.starts_with("origin/") {
        return repository.commit(&format!("refs/remotes/{rev}"));
    }
    let found = repository.commit(rev);
    if !matches!(found, Err(Error::RevUnknown { .. })) || rev.starts_with("refs/") {
        return found;
    }
    // Unknown there too, the refusal names what was asked for.
    match repository.commit(&format!("refs/remotes/origin/{rev}")) {
        Err(Error::RevUnknown { .. }) => found,
        branch => branch,
    }
}

/// Bring a mirror just cloned or updated to the one state both leave: no
/// branch of its own, and the remote's default.
fn settle(git: &Git) -> Result<(), Error> {
    // A clone makes a local branch, which no fetch would move.
    let listed = git
        .run(
            &Call::new("for-each-ref")
                .flag("--format=%(refname)")
                .flag("refs/heads/")
                .stdout_cap(LISTING),
        )
        .map_err(|err| translate(err, ""))?;
    let listed = String::from_utf8(listed.stdout).map_err(|_| Error::Unreadable {
        call: "for-each-ref",
    })?;
    for name in listed.lines() {
        run(
            git,
            &Call::new("update-ref")
                .flag("--no-deref")
                .flag("-d")
                .path(name),
        )?;
    }
    settle_head(git)
}

/// Make `origin/HEAD` match the remote's default: set it when Git can infer
/// one, and delete it otherwise, so a clone and an update agree.
fn settle_head(git: &Git) -> Result<(), Error> {
    // A reachable remote may have no default branch Git can name.
    // Keep transport failures distinct from that successful result.
    if inferable_head(git)? {
        run(
            git,
            &Call::new("remote")
                .flag("set-head")
                .flag("origin")
                .flag("--auto"),
        )
    } else {
        run(
            git,
            &Call::new("update-ref")
                .flag("--no-deref")
                .flag("-d")
                .flag(DEFAULT_REV),
        )
    }
}

/// Whether the remote advertises a `HEAD` that `remote set-head --auto` can
/// resolve: a symbolic `HEAD`, or a detached one that is the tip of exactly
/// one branch, which Git infers. An empty or unborn remote, a dangling
/// `HEAD` and a detached one at no branch tip or at several advertise no
/// default. A transport failure is an error, never `false`.
fn inferable_head(git: &Git) -> Result<bool, Error> {
    let head = git
        .run(
            &Call::new("ls-remote")
                .flag("--symref")
                .flag("origin")
                .flag("HEAD")
                .flag("refs/heads/*")
                .stdout_cap(LISTING),
        )
        .map_err(|err| translate(err, ""))?;
    let mut detached = None;
    for line in head.stdout.split(|byte| *byte == b'\n') {
        let Some(name) = line.strip_suffix(b"\tHEAD") else {
            continue;
        };
        if name.starts_with(b"ref: ") {
            return Ok(true);
        }
        detached = Some(name);
    }
    let Some(tip) = detached else {
        return Ok(false);
    };
    let at_tip = head
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| {
            line.strip_prefix(tip)
                .is_some_and(|rest| rest.starts_with(b"\trefs/heads/"))
        })
        .count();
    Ok(at_tip == 1)
}

/// Run `call`, translating the kit's failure.
fn run(git: &Git, call: &Call) -> Result<(), Error> {
    git.run(call)
        .map(|_reply| ())
        .map_err(|err| translate(err, ""))
}

/// The name of one clone attempt's staging directory, beside the mirror. The
/// process, time and sequence distinguish attempts. It holds no part of the
/// key, since a key near the filesystem's component limit would push the name
/// past that limit; its leading `.` keeps it apart from every key, which never
/// begins with one.
fn staging_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let sequence = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(".{}-{nanos}-{sequence}.clone", std::process::id())
}

/// Whether the unsettled marker's state could be checked beneath `root`.
fn marker_state(root: &Path) -> Option<bool> {
    let worktree = Worktree::new(root.to_path_buf());
    match worktree.exists(UNSETTLED) {
        Ok(false) => Some(false),
        Ok(true) => worktree.read(UNSETTLED).ok().map(|_| true),
        Err(_) => None,
    }
}

/// A marker claim is included only when the working-tree check succeeded.
fn marker_note(root: &Path, state: Option<bool>) -> String {
    let marker = root.join(UNSETTLED).display().to_string();
    match state {
        Some(true) => format!("; unsettled marker is present at {marker}"),
        Some(false) => format!("; unsettled marker is absent at {marker}"),
        None => String::new(),
    }
}

/// Take back the mirror this attempt published: rename it out of sight
/// first, then remove it, so no failed fetch leaves a visible mirror.
fn take_back(canons: &Worktree, key: &str, staging: &str) -> Result<(), WithdrawalFailure> {
    let key_path = canons.root().join(key);
    let staging_path = canons.root().join(staging);
    match canons.exists(staging) {
        Ok(false) => {}
        Ok(true) => {
            return match canons.exists(key) {
                Ok(true) => Err(WithdrawalFailure::FinalKeyOccupied {
                    key: key_path.clone(),
                    reason: format!(
                        "the private staging name {} is already occupied",
                        staging_path.display()
                    ),
                    marker: marker_state(&key_path),
                    staging: Some(staging_path),
                }),
                Ok(false) => Err(WithdrawalFailure::Unconfirmed {
                    path: key_path,
                    reason: format!(
                        "the private staging name {} is occupied while the final key is clear",
                        staging_path.display()
                    ),
                }),
                Err(err) => Err(WithdrawalFailure::Unconfirmed {
                    path: key_path,
                    reason: format!(
                        "the private staging name {} is occupied; cannot check the final key: {err}",
                        staging_path.display()
                    ),
                }),
            };
        }
        Err(err) => {
            return Err(WithdrawalFailure::Unconfirmed {
                path: key_path,
                reason: format!("cannot check the private staging name: {err}"),
            });
        }
    }

    if let Err(err) = canons.rename_dir(key, staging) {
        // A sync failure can follow a successful rename. Since this attempt
        // created the private name and checked it was clear before renaming,
        // its presence proves the rename landed; the public name may now be
        // occupied by a peer.
        match canons.exists(staging) {
            Ok(true) => {}
            Ok(false) => {
                return match canons.exists(key) {
                    Ok(true) => Err(WithdrawalFailure::FinalKeyOccupied {
                        key: key_path.clone(),
                        reason: err.to_string(),
                        marker: marker_state(&key_path),
                        staging: None,
                    }),
                    Ok(false) => Err(WithdrawalFailure::Unconfirmed {
                        path: key_path,
                        reason: err.to_string(),
                    }),
                    Err(check) => Err(WithdrawalFailure::Unconfirmed {
                        path: key_path,
                        reason: format!("{err}; cannot check the final key: {check}"),
                    }),
                };
            }
            Err(check) => {
                return Err(WithdrawalFailure::Unconfirmed {
                    path: key_path,
                    reason: format!("{err}; cannot check the private staging name: {check}"),
                });
            }
        }
    }

    if let Err(err) = canons.remove_dir(staging) {
        let _ignored = Worktree::new(staging_path.clone()).create(UNSETTLED, b"", Mode::Plain);
        let marker = marker_state(&staging_path);
        return match canons.exists(key) {
            Ok(false) => Err(WithdrawalFailure::StagingLeft {
                path: staging_path,
                reason: err.to_string(),
                marker,
            }),
            Ok(true) => Err(WithdrawalFailure::FinalKeyOccupied {
                key: key_path.clone(),
                reason: format!("{err}; private staging cleanup also failed"),
                marker: marker_state(&key_path),
                staging: Some(staging_path),
            }),
            Err(check) => Err(WithdrawalFailure::Unconfirmed {
                path: key_path,
                reason: format!(
                    "private staging cleanup failed at {} ({err}); cannot check the final key: {check}",
                    staging_path.display()
                ),
            }),
        };
    }

    match canons.exists(key) {
        Ok(false) => Ok(()),
        Ok(true) => Err(WithdrawalFailure::FinalKeyOccupied {
            key: key_path.clone(),
            reason: "the failed mirror was withdrawn, but another entry now occupies it".to_owned(),
            marker: marker_state(&key_path),
            staging: None,
        }),
        Err(err) => Err(WithdrawalFailure::Unconfirmed {
            path: key_path,
            reason: format!("the staging directory was removed; cannot check the final key: {err}"),
        }),
    }
}

/// `cause` as the error of an attempt that took its mirror back. An incomplete
/// withdrawal adds the final-key state and any leftover staging path.
fn withdrawn(canons: &Worktree, key: &str, staging: &str, cause: Error) -> Error {
    match take_back(canons, key, staging) {
        Ok(()) => cause,
        Err(failure) => Error::Failed {
            call: "clone",
            status: None,
            detail: format!("{cause}; {}", failure.recovery()),
        },
    }
}

/// The error of a clone whose rename into place landed but whose parent
/// directory sync failed. It reports successful withdrawal only when the
/// final key is clear, and otherwise reports the occupied key and verified
/// marker state.
fn published_unsettled(
    canons: &Worktree,
    key: &str,
    staging: &str,
    cause: &dyn std::fmt::Display,
) -> Error {
    let detail = match take_back(canons, key, staging) {
        Ok(()) => format!(
            "published the mirror, then could not make it durable ({cause}); it was removed, so run the fetch again"
        ),
        Err(failure) => format!(
            "published the mirror, then could not make it durable ({cause}); {}",
            failure.recovery()
        ),
    };
    Error::Failed {
        call: "clone",
        status: None,
        detail,
    }
}

/// A failed `call` that ended in the filesystem.
fn failed(call: &'static str, err: &dyn std::fmt::Display) -> Error {
    Error::Failed {
        call,
        status: None,
        detail: err.to_string(),
    }
}

/// The physical path of `worktree`'s root.
fn resolved(worktree: &Worktree, call: &'static str) -> Result<PathBuf, Error> {
    worktree.resolved().map_err(|err| Error::Failed {
        call,
        status: None,
        detail: format!("cannot change to {err}"),
    })
}

/// `url` as one directory name: its scheme and user dropped, every run of
/// characters other than letters, digits, `.`, `_` and `-` made one `-`,
/// a trailing `.git` dropped, no leading or trailing `-` or `.`, and then
/// `-` and the first 8 hex digits of the SHA-256 of the whole URL, so two
/// URLs that fold to one name keep two mirrors.
#[must_use]
pub(crate) fn key(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest
        .split_once('@')
        .filter(|(user, _)| !user.contains('/'))
        .map_or(rest, |(_, rest)| rest);
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let mut out = String::with_capacity(rest.len());
    for ch in rest.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches(['-', '.']);
    if out.is_empty() {
        return None;
    }
    let mut key = format!("{out}-");
    for byte in Sha256::digest(url.as_bytes()).iter().take(4) {
        let _infallible = write!(key, "{byte:02x}");
    }
    Some(key)
}

/// Keep the public error fields safe even in debug output.
fn invalid_url() -> Error {
    Error::UrlInvalid {
        url: REDACTED.to_owned(),
    }
}

/// Reject secrets before deriving a mirror path, reporting a URL or calling Git.
/// Only SSH accepts a login. Keep authorities literal so decoding cannot
/// introduce a password separator or an extra userinfo delimiter.
pub(crate) fn validate_url(url: &str) -> Result<(), Error> {
    if url.is_empty() || url.starts_with('-') || url.chars().any(char::is_control) {
        return Err(invalid_url());
    }
    let (authority, ssh) = match url.split_once("://") {
        Some((scheme, rest)) => {
            let host = rest.split('/').next().unwrap_or_default();
            if host.is_empty() && scheme != "file" {
                return Err(invalid_url());
            }
            (host, scheme == "ssh")
        }
        None => {
            // In user:password@host:path the first colon looks like an
            // scp path separator. Inspect the login before splitting there.
            // An escaped `@` (`user:password%40host:path`) is the same
            // login shape once decoded; a `%40` in an ssh path
            // (`git@host:repo%40name.git`, `host:repo%40name.git`) is not.
            // Nor is one after a bracketed IPv6 host, whose `]:` already
            // marks where the path starts.
            let first = url.split('/').next().unwrap_or_default();
            let decoded = first.replace("%40", "@");
            let scp = scp_split(url);
            let ipv6 = scp.is_some_and(|(host, _)| {
                host.strip_prefix('[')
                    .and_then(|rest| rest.strip_suffix(']'))
                    .is_some_and(|address| address.parse::<core::net::Ipv6Addr>().is_ok())
            });
            if first
                .split_once('@')
                .is_some_and(|(login, _)| login.contains(':'))
                || (!ipv6
                    && !first.contains('@')
                    && decoded
                        .split_once('@')
                        .is_some_and(|(login, rest)| login.contains(':') && rest.contains(':')))
            {
                return Err(invalid_url());
            }
            let Some((host, _)) = scp else {
                return Ok(());
            };
            if host.contains('/') {
                return Ok(());
            }
            (host, true)
        }
    };
    if authority.contains('%')
        || authority.split_once('@').is_some_and(|(login, host)| {
            !ssh || login.is_empty() || login.contains(':') || host.is_empty() || host.contains('@')
        })
    {
        return Err(invalid_url());
    }
    Ok(())
}

/// Refuse a URL no mirror is fetched from, before a mirror is looked for:
/// [`Error::UrlInvalid`] as [`validate_url`], [`Error::UrlUnsupported`] for a
/// local path, `file://`, a remote helper or any other transport.
pub(crate) fn validate_fetch(url: &str) -> Result<(), Error> {
    validate_url(url)?;
    if !supported(url) {
        return Err(Error::UrlUnsupported {
            url: REDACTED.to_owned(),
        });
    }
    Ok(())
}

/// Publication may read a local path, but never invoke a remote helper.
pub(crate) fn validate_publication(url: &str) -> Result<(), Error> {
    validate_url(url)?;
    if remote_helper(url) {
        return Err(invalid_url());
    }
    Ok(())
}

/// Whether `url` is in a transport a fetch uses: `https://`, `ssh://`,
/// `git://` (lower case, as git spells them), or the ssh form
/// `[user@]host:path` (no `/` in its host, whose bracketed IPv6 literal may
/// hold colons). A remote helper (`<helper>::`) is none of these.
fn supported(url: &str) -> bool {
    if remote_helper(url) {
        return false;
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        return matches!(scheme, "https" | "ssh" | "git") && !rest.is_empty();
    }
    scp_split(url)
        .is_some_and(|(host, path)| !host.is_empty() && !host.contains('/') && !path.is_empty())
}

/// Whether `url` names a remote helper, `<helper>::<address>`, which git runs
/// as a program. A `::` after a `/` or a `[` belongs to an address or a path
/// instead (git reads `ssh://host::x/y` and `a/b::c` that way), so it does not
/// name one.
fn remote_helper(url: &str) -> bool {
    url.find("::")
        .is_some_and(|at| !url[..at].contains(['/', '[']))
}

/// Splits the ssh form `[user@]host:path` at the colon that ends its host. A
/// bracketed IPv6 host (`[::1]`), opened after an optional `user@`, ends at
/// its `]`, which must be followed by the colon; any other host ends at the
/// first colon, as git reads it.
fn scp_split(url: &str) -> Option<(&str, &str)> {
    let bracket = url.find('[').filter(|&open| {
        let user = &url[..open];
        user.is_empty() || (user.ends_with('@') && !user.contains(['/', ':']))
    });
    let colon = match bracket {
        Some(open) => {
            let close = open + url[open..].find(']')?;
            let colon = close + 1;
            url[colon..].starts_with(':').then_some(colon)?
        }
        None => url.find(':')?,
    };
    Some((&url[..colon], &url[colon + 1..]))
}
