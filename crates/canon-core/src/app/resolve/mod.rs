//! The `resolve` app: say which adopted standards bind a change and list
//! each one's rule index (design §6.1). Not audited: it writes nothing. It
//! reads only the declaration and the vendored copy, never the canon.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `read.rs`; the pure part, `rule.rs`.

mod read;
mod rule;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::app::fetch::Refusal as Declaration;
use crate::composition::{Ctx, Runtime, State};
use crate::format::index::Check;
use crate::format::principle::Principle;
use crate::format::vendor::lock::Forward;
use crate::format::vendor::lock::Unreadable;

/// What the `resolve` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Resolve one change against the adopter at `root`.
    Resolve {
        /// The adopting repository's root.
        root: PathBuf,
        /// The paths the change touches: bare paths or `file:`, `dir:` and
        /// `symbol:` selectors.
        paths: Vec<String>,
        /// The change's tags.
        tags: Vec<String>,
        /// The change's words, read for citations.
        text: String,
        /// Only this standard, with its full index.
        standard: Option<String>,
        /// Find standards tagged with this topic.
        topic: Option<String>,
        /// Read each citation as it was written on this date, `YYYY-MM-DD`;
        /// `None` reads it as written today.
        as_of: Option<String>,
    },
}

impl Command {
    /// What the audit log records: nothing, since `resolve` writes
    /// nothing. Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Resolve { .. } => None,
        }
    }
}

/// What a `resolve` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The change was resolved.
    Resolved(Resolved),
}

/// The standards binding a change, the citations it makes, and what could
/// not be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Each binding standard, by id number.
    pub standards: Vec<Bound>,
    /// Each rule the text cites, in the order first cited.
    pub citations: Vec<Citation>,
    /// Retired citations and their destinations at this pin.
    pub forwarded: Vec<Forwarded>,
    /// Cited live canon principles in the vendored copy.
    pub principles: Vec<Principle>,
    /// What could not be resolved; the rest is still answered.
    pub problems: Vec<Problem>,
    /// The rules the indexes list, against the limit.
    pub size: Size,
}

/// A retired citation resolved from the pinned lock.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Forwarded {
    /// The retired id.
    pub id: String,
    /// The version cited, when the historical text is wanted.
    pub version: Option<String>,
    /// What replaced the id.
    #[serde(flatten)]
    pub destination: Forward,
}

/// One standard that binds the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bound {
    /// `STD-nn`.
    pub id: String,
    /// The vendored version.
    pub version: u32,
    /// Why it binds.
    pub reasons: Vec<Reason>,
    /// Bound parts of a format 2 standard.
    pub parts: Vec<String>,
    /// Its rule index.
    pub index: Index,
}

/// Why a standard binds a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// One of its `binds` tags is a tag of the change, matched ignoring
    /// case.
    Tag {
        /// The tag as the change spells it.
        tag: String,
    },
    /// One of its globs matches a path of the change.
    Glob {
        /// The glob.
        glob: String,
        /// The first path it matches.
        path: String,
        /// Where the glob comes from.
        source: GlobSource,
    },
    /// The change's text cites its rules.
    Citation {
        /// The rule numbers cited.
        rules: Vec<u32>,
    },
}

/// Where a bind glob comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobSource {
    /// The standard's own `binds`, in the vendored copy.
    Canon,
    /// The adopter's `[adopt.binds]`.
    Adopter,
}

impl GlobSource {
    /// The name the output spells it with.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Canon => "canon",
            Self::Adopter => "adopter",
        }
    }
}

/// A standard's live rules, whole or reduced to its clusters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Index {
    /// Every live rule, by cluster.
    Full(Vec<Cluster>),
    /// Each cluster's rule count and ranges, when the response would list
    /// more rules than the limit.
    Headings(Vec<Heading>),
}

/// One cluster of a full index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    /// The subgroup holding this cluster, when it is outside the common part.
    pub subgroup: Option<String>,
    /// The `###` heading, or `Rules` before any.
    pub name: String,
    /// Its live rules, in file order.
    pub rules: Vec<Line>,
}

/// A repository's recorded departure from a binding rule.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Deviation {
    /// Waiver or debt.
    pub kind: String,
    /// The scope named in the record.
    pub scope: Option<String>,
    /// The decision that authorizes it.
    pub decision: String,
}

/// One rule of a full index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The local deviation, when one applies.
    pub deviation: Option<Deviation>,
    /// The rule number.
    pub number: u32,
    /// Its first sentence.
    pub summary: String,
    /// What enforces it, when the vendored copy has a `rules.toml`.
    pub check: Option<Check>,
    /// Whether its local gate covers only part of it, so a reader checks
    /// the rest; `false` without a `rules.toml`.
    pub partial: bool,
}

/// One cluster of a reduced index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// The subgroup holding this cluster, when it is outside the common part.
    pub subgroup: Option<String>,
    /// The `###` heading, or `Rules` before any.
    pub name: String,
    /// How many live rules it has.
    pub count: usize,
    /// Its rule numbers as ranges, `R1–R3, R7`.
    pub ranges: String,
}

/// One rule the change's text cites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    /// `STD-nn`.
    pub standard: String,
    /// The rule number.
    pub rule: u32,
    /// The vendored version.
    pub version: u32,
    /// Whether the rule is retired.
    pub retired: bool,
    /// When the rule is retired: the version that retired it, when the
    /// copy records it.
    pub retired_in: Option<u32>,
    /// When the rule is retired and merged: the live rule it ended in.
    pub merged_into: Option<u32>,
}

/// What could not be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// A stable `snake_case` code.
    pub code: &'static str,
    /// `STD-nn`, unless the problem is a path or an id that names none.
    pub standard: Option<String>,
    /// The cited rule's digits, for a citation; kept as text, since a
    /// number too large to be a rule is still reported.
    pub rule: Option<String>,
    /// The vendored version, when there is one.
    pub pin: Option<u32>,
    /// A one-line message.
    pub message: String,
}

/// The rules the indexes list, against the limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// The limit.
    pub limit: usize,
    /// The live rules of every binding standard.
    pub rules: usize,
    /// Whether the indexes are reduced to headings.
    pub reduced: bool,
}

/// The rules a reader checks in one file for one standard
/// (docs/design/certification-ledger/2_design.md §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RuleSet {
    /// The standard's vendored version.
    pub(crate) version: u32,
    /// The live rules with `check = "review"` or `partial = true`, by
    /// number, in file order.
    pub(crate) rules: Vec<u32>,
    /// Each rule of `rules` as the index lists it, with the adopter's
    /// deviation on it, in the same order.
    pub(crate) lines: Vec<Line>,
    /// For each rule of `rules`, the last version that added or changed it,
    /// as its `rules.toml` entry records: an `added` of `"unknown"` reads as
    /// 0, so it never counts as newer than a row
    /// (docs/design/certification-ledger/2_design.md §11).
    pub(crate) touched: std::collections::BTreeMap<u32, u32>,
}

/// One read of an adopter's declaration and vendored copy, from which each
/// file's [`RuleSet`] is resolved as `resolve --paths <file>` resolves it,
/// so a change and a sweep are pointed at the same rules.
pub(crate) struct RuleSets {
    loaded: read::Loaded,
}

impl RuleSets {
    /// Read the declaration and the vendored copy at `root`.
    ///
    /// # Errors
    ///
    /// [`Error`] as `resolve` refuses: no declaration, nothing vendored, a
    /// lock in a format this tool does not read, or a working tree that
    /// cannot be read.
    pub(crate) fn load(root: &std::path::Path) -> Result<Self, Error> {
        Ok(Self {
            loaded: read::load(root)?,
        })
    }

    /// The adopted standard ids.
    pub(crate) fn adopted(&self) -> &[String] {
        self.loaded.ids()
    }

    /// The declared vendored directory, relative to the root.
    pub(crate) fn vendored_path(&self) -> &str {
        self.loaded.path()
    }

    /// Whether `path` is the declared vendored directory or beneath it,
    /// which holds the canon's bytes and is never certified.
    pub(crate) fn is_vendored(&self, path: &str) -> bool {
        rule::inside(path, self.loaded.path())
    }

    /// The vendored version of the standard `id`, when the copy holds it
    /// and the profile applies it.
    pub(crate) fn version(&self, id: &str) -> Option<u32> {
        self.loaded.version(id)
    }

    /// Why the standard `id`'s vendored copy cannot be read whole, when it
    /// cannot: not vendored, ambiguous, invalid, or its `binds` or
    /// `rules.toml` unreadable.
    pub(crate) fn problem(&self, id: &str) -> Option<Problem> {
        self.loaded.problem(id)
    }

    /// The live rules of the standard `id` a portable script enforces in
    /// this repository, by number; none when the copy does not hold the
    /// standard or the profile does not apply it.
    pub(crate) fn scripted(&self, id: &str) -> Vec<u32> {
        self.loaded.scripted(id)
    }

    /// The rule set of the file `path` for the standard `id`, or `None` when
    /// the standard does not bind the path.
    pub(crate) fn of(&self, path: &str, id: &str) -> Option<RuleSet> {
        self.loaded.rule_set(path, id)
    }
}

/// Why the change cannot be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The declaration cannot be read.
    Declaration(Declaration),
    /// The vendored lock names an unsupported format.
    LockFormat(i64),
    /// `--as-of` is not a date.
    AsOf(String),
    /// Nothing is vendored at the declared path.
    NotSynced {
        /// The declared path.
        path: String,
    },
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Declaration(refusal) => refusal.code(),
            Self::LockFormat(_) => "format_unsupported",
            Self::AsOf(_) => "as_of_invalid",
            Self::NotSynced { .. } => "not_synced",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Declaration(refusal) => refusal.message(),
            Self::LockFormat(found) => Unreadable::FormatUnsupported(*found).message(),
            Self::AsOf(given) => {
                format!("--as-of {given:?} is not a date such as 2027-01-14 (YYYY-MM-DD)")
            }
            Self::NotSynced { path } => {
                format!("nothing is vendored at {path:?}; run canon sync first")
            }
        }
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Declaration(refusal) => refusal.kind(),
            Self::AsOf(_) => Kind::Usage,
            Self::NotSynced { .. } | Self::LockFormat(_) => Kind::Refused,
        }
    }
}

/// Why a `resolve` command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The change cannot be resolved; nothing was read past the refusal.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// The working tree could not be read.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { refusal, .. } => refusal.code(),
            Self::Worktree(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Worktree(err) => err.kind(),
        }
    }
}

/// The `resolve` app's one translator into the workspace's error type
/// (STD-02 R12): a working-tree failure crosses as its own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Worktree(worktree) => worktree.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `resolve` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct ResolveApp;

impl App for ResolveApp {
    type State = State;
    type Command = Command;
    type Outcome = Outcome;
    type Error = Error;

    fn audit(command: &Command) -> Option<AuditMeta> {
        command.audit()
    }

    /// Dispatch only: the audit record and the error translation are the
    /// chokepoint's.
    fn run(_ctx: &Ctx<'_>, command: Command) -> Result<Outcome, Error> {
        match command {
            Command::Resolve {
                root,
                paths,
                tags,
                text,
                standard,
                topic,
                as_of,
            } => read::resolve(
                &root,
                &read::Ask {
                    paths: &paths,
                    tags: &tags,
                    words: read::Words {
                        text: &text,
                        as_of: as_of.as_deref(),
                    },
                    standard: standard.as_deref(),
                    topic: topic.as_deref(),
                },
            ),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `resolve` command through the kit's chokepoint, for the client
/// `origin`.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<ResolveApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
