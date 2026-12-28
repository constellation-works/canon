//! The `sync` app: make an adopter's vendored directory equal to its
//! declaration at one canon commit (design §5.2). Audited, since it
//! writes. It reads the canon from git objects, never a working tree, and
//! runs nothing from it. Before it writes, it asks the canon's declared URL
//! whether that commit is on it, and refuses one that is not, or a URL it
//! cannot read, so no lock pins a commit only a local clone has. Given a
//! directory of mirrors, it asks the URL's mirror there instead, as of its last
//! fetch, for a caller that has no network.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `vendor.rs`; what it writes is
//! `format::vendor`, pure functions over the commit's files. A preview
//! ([`Effect::Preview`]) is the same flow stopped before its first write.

mod vendor;

#[cfg(test)]
mod tests;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::app::fetch::Refusal as Declaration;
use crate::composition::{Ctx, Runtime, State};
use crate::format::config;
use crate::format::config::LATEST;
use crate::format::vendor::Refusal as VendorRefusal;
use crate::format::vendor::incoming::Incoming;
use crate::format::vendor::lock::Unreadable;
use crate::format::vendor::report::{Changed, Entry, Script};

pub(crate) use vendor::{Failure, Head, Located, generation, head, locate};

/// What a sync does with what it computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Write it.
    Write,
    /// Report it and write nothing.
    Preview,
}

/// What the `sync` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Vendor what `canon.toml` at `root` declares.
    Vendor {
        /// The adopting repository's root.
        root: PathBuf,
        /// The canon commit to vendor; `None` for the mirror's
        /// `origin/HEAD`, or the local clone's `HEAD`.
        to: Option<String>,
        /// A local clone of the canon to read instead of the mirror.
        canon: Option<PathBuf>,
        /// A directory of mirrors `fetch` filled, one of which says whether
        /// the canon's URL has the commit; `None` to ask the URL.
        mirrors: Option<PathBuf>,
        /// Whether to write what was computed, or only report it.
        effect: Effect,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments. A
    /// preview only reports, so it records nothing (STD-01 R31).
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Vendor {
                effect: Effect::Write,
                ..
            } => Some(AuditMeta::new("sync")),
            Self::Vendor {
                effect: Effect::Preview,
                ..
            } => None,
        }
    }
}

/// One standard as a sync left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    /// `STD-nn`.
    pub id: String,
    /// Its version now.
    pub version: u32,
    /// Its version before, when it was vendored.
    pub from: Option<u32>,
}

/// A declared standard that the canon retired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retirement {
    /// The id that leaves `[adopt] standards`.
    pub id: String,
    /// Each of its rules as cited, with where it went: the ids and places
    /// that took it over, or `deleted`.
    pub rules: Vec<(String, String)>,
}

/// What a `sync` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The vendored directory equals the declaration at `commit`, or, for a
    /// preview, would after a sync at that commit.
    Synced {
        /// Whether the sync wrote what follows, or only reports it.
        effect: Effect,
        /// The root, as given.
        root: PathBuf,
        /// The canon's URL.
        url: String,
        /// The canon's name.
        name: String,
        /// The commit vendored.
        commit: String,
        /// When the mirror that confirmed the commit was last fetched, in
        /// RFC 3339; `None` when the canon's URL was asked.
        fetched: Option<String>,
        /// The vendored directory, relative to the root.
        path: String,
        /// The file the managed block is in, links followed.
        instruction_file: String,
        /// Each vendored standard.
        standards: Vec<Pinned>,
        /// Each retired standard removed from the declaration.
        retirements: Vec<Retirement>,
        /// Each file and directory removed, relative to the root.
        removed: Vec<String>,
        /// Each file written under the vendored directory, relative to the
        /// root.
        written: Vec<String>,
        /// The changelog entries between the old pins and the new.
        changelog: Vec<Entry>,
        /// The check scripts added, changed or removed.
        scripts: Vec<Script>,
        /// The deviations whose rule changed since they were decided.
        deviations: Vec<Changed>,
        /// The rules that are new, changed, newly binding, reworded or
        /// retired, by standard and number.
        rules: Vec<Incoming>,
    },
}

/// Why a sync wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The declaration cannot be read.
    Declaration(Declaration),
    /// The canon has no mirror yet.
    NotFetched {
        /// The canon's URL.
        url: String,
    },
    /// The canon at the commit is not one the format reads.
    Canon(String),
    /// The canon's `canon.toml` at the commit names a format this tool
    /// does not read.
    Format(config::Refusal),
    /// The adopter's `canon.lock` names a format this tool does not read;
    /// its pins are not taken from other data.
    LockFormat(i64),
    /// A declared standard cannot be vendored.
    Vendor(VendorRefusal),
    /// The instruction file's managed block is malformed.
    Block {
        /// The file, links followed.
        file: String,
    },
    /// A link, anything but a file or a directory, or a name with a
    /// control character is where sync writes or removes.
    Link {
        /// Its path, relative to the root.
        path: String,
    },
    /// The commit to pin is not on the canon's declared source: not a
    /// branch or tag tip there, nor an ancestor of one.
    Unpublished {
        /// The declared source.
        url: String,
        /// The commit.
        commit: String,
    },
    /// The directory of mirrors has none of the canon that says when it was
    /// fetched, so nothing there shows what the source has.
    MirrorMissing {
        /// The declared source.
        url: String,
        /// The directory of mirrors, as given.
        mirrors: String,
    },
    /// No branch or tag of the source reached the commit at the mirror's last
    /// fetch: it is not published, or was published since.
    CommitNotFetched {
        /// The declared source.
        url: String,
        /// The commit.
        commit: String,
        /// When the mirror was last fetched, in RFC 3339.
        fetched: String,
    },
    /// The source was read, but the canon repository is a shallow clone and
    /// none of the source's branches or tags reaches the commit in the
    /// history it holds: a graft can cut off the ancestry that would, so
    /// whether the commit is on the source is unknown. Without `--mirrors`,
    /// that repository is the `--canon` clone, or the mirror when there is
    /// none.
    Shallow {
        /// The declared source.
        url: String,
        /// The commit.
        commit: String,
    },
    /// The source was read through the mirror `--mirrors` names, and that
    /// mirror is a shallow clone none of whose source branches or tags
    /// reaches the commit: the same undecided answer as [`Self::Shallow`],
    /// about the mirror, which is the only repository read for the check.
    MirrorShallow {
        /// The declared source.
        url: String,
        /// The commit.
        commit: String,
        /// The mirror's directory, as it is read.
        mirror: String,
    },
    /// The canon's declared source could not be read to confirm the commit
    /// is on it.
    SourceUnreadable {
        /// The declared source.
        url: String,
        /// Why, in one line.
        reason: String,
    },
    /// Another operation holds the same adopter's worktree lock.
    Busy {
        /// Process reported as holding the lock, if available.
        holder: Option<u32>,
    },
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Declaration(refusal) => refusal.code(),
            Self::NotFetched { .. } | Self::MirrorMissing { .. } => "canon_not_fetched",
            Self::Canon(_) => "canon_invalid",
            Self::Format(refusal) => match refusal {
                config::Refusal::FormatUnsupported(_)
                | config::Refusal::AdoptFormatUnsupported(_) => refusal.code(),
                config::Refusal::Invalid(_) => "canon_invalid",
            },
            Self::LockFormat(_) => "format_unsupported",
            Self::Vendor(refusal) => refusal.code(),
            Self::Block { .. } => "block_malformed",
            Self::Link { .. } => "vendored_link",
            Self::Unpublished { .. } => "canon_commit_unpublished",
            Self::CommitNotFetched { .. } => "canon_commit_not_fetched",
            Self::Shallow { .. } | Self::MirrorShallow { .. } => "shallow_clone",
            Self::SourceUnreadable { .. } => "canon_source_unreadable",
            Self::Busy { .. } => "concurrent_edit",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Declaration(refusal) => refusal.message(),
            Self::NotFetched { url } => {
                format!("the canon {url} has no mirror yet; run canon fetch, or pass --canon <dir>")
            }
            Self::Canon(reason) => format!("the canon: {reason}"),
            Self::Format(refusal) => format!("the canon's {}", refusal.message_for(LATEST)),
            Self::LockFormat(found) => Unreadable::FormatUnsupported(*found).message(),
            Self::Vendor(refusal) => refusal.message(),
            Self::Block { file } => format!(
                "{file} has a malformed managed block (need one opening and one closing \
                 marker line, in order, of one kind); fix it by hand, then sync again"
            ),
            Self::Link { path } => format!(
                "{path:?} is a link, special file or unsafe name where sync writes or removes; \
                 remove it by hand, then sync again"
            ),
            Self::Unpublished { url, commit } => format!(
                "commit {commit} is not on the canon's source {url}, so no lock may pin it; \
                 land the change in the canon, then run canon sync again; nothing was written \
                 to this repository, though the check may have fetched the source's objects \
                 into the canon clone"
            ),
            Self::MirrorMissing { url, mirrors } => format!(
                "{mirrors} has no mirror of the canon {url} that says when it was fetched; run \
                 canon fetch on the host that keeps it, then run canon sync again; nothing was \
                 written to this repository"
            ),
            Self::CommitNotFetched {
                url,
                commit,
                fetched,
            } => format!(
                "commit {commit} was on no branch or tag of the canon's source {url} at the last \
                 canon fetch, {fetched}, so no lock may pin it; if it was published since, run \
                 canon fetch on the host that keeps the mirror, then run canon sync again; \
                 nothing was written to this repository"
            ),
            Self::Shallow { url, commit } => format!(
                "the canon clone is shallow, so no branch or tag of the canon's source {url} \
                 can be shown to reach commit {commit}, nor shown not to; fetch the clone's \
                 whole history (git fetch --unshallow), then run canon sync again; nothing \
                 was written to this repository"
            ),
            Self::MirrorShallow {
                url,
                commit,
                mirror,
            } => format!(
                "the mirror {mirror} of the canon's source {url} is a shallow clone, so no \
                 branch or tag of that source can be shown to reach commit {commit}, nor shown \
                 not to; the refs of the --canon clone are not used for this; if the source is \
                 itself shallow, fetch its whole history there first (git fetch --unshallow); \
                 then remove that directory, run canon fetch on the host that keeps the \
                 mirrors, and run canon sync again; nothing was written to this repository"
            ),
            Self::SourceUnreadable { url, reason } => format!(
                "the canon's source {url} could not be read to confirm the commit is on it \
                 ({reason}); nothing was written to this repository"
            ),
            Self::Busy { holder } => {
                let identity = holder
                    .map(|pid| format!(" (pid {pid})"))
                    .unwrap_or_default();
                format!(
                    "another operation holds this repository's worktree lock{identity}; nothing was written, wait for it to finish and run sync again"
                )
            }
        }
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Declaration(refusal) => refusal.kind(),
            Self::NotFetched { .. } | Self::MirrorMissing { .. } => Kind::NotFound,
            Self::Canon(_)
            | Self::Format(_)
            | Self::LockFormat(_)
            | Self::Vendor(_)
            | Self::Block { .. }
            | Self::Link { .. }
            | Self::Unpublished { .. }
            | Self::CommitNotFetched { .. }
            | Self::Shallow { .. }
            | Self::MirrorShallow { .. } => Kind::Refused,
            Self::SourceUnreadable { .. } => Kind::Io,
            Self::Busy { .. } => Kind::Busy,
        }
    }
}

/// Why a `sync` command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The sync is refused; nothing was written.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// Reading the canon from git failed.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The working tree could not be read or written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// The repository's lock could not be taken: the data directory or the
    /// lock file is refused, or cannot be created or locked.
    #[error(transparent)]
    Store(cw_base::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { refusal, .. } => refusal.code(),
            Self::Git(err) => err.code(),
            Self::Worktree(err) => err.code(),
            Self::Store(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Git(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
            Self::Store(err) => err.kind(),
        }
    }
}

/// The `sync` app's one translator into the workspace's error type
/// (STD-02 R12): a git or working-tree failure crosses as its own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Git(git) => git.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Store(store) => store,
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `sync` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct SyncApp;

impl App for SyncApp {
    type State = State;
    type Command = Command;
    type Outcome = Outcome;
    type Error = Error;

    fn audit(command: &Command) -> Option<AuditMeta> {
        command.audit()
    }

    /// Dispatch only: the audit record and the error translation are the
    /// chokepoint's.
    fn run(ctx: &Ctx<'_>, command: Command) -> Result<Outcome, Error> {
        match command {
            Command::Vendor {
                root,
                to,
                canon,
                mirrors,
                effect,
            } => vendor::vendor(
                ctx,
                &root,
                to.as_deref(),
                canon.as_deref(),
                mirrors.as_deref(),
                effect,
            ),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `sync` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<SyncApp>(runtime, origin, command)
}
