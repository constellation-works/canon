//! The `check` app: run the adopter's `<path>/check.sh` and report each
//! pin's distance from the canon when the canon is reachable (design §5.3),
//! or with `--by-rule`, count the findings the scripts print per rule
//! (docs/design/check-script/2_design.md §4). Not audited: it writes
//! nothing. The script it runs is the file in the adopter's working tree,
//! expected to be the copy a sync generated; the launcher does not verify
//! that. It only refuses a path that leaves the root or crosses a link, then
//! runs whatever is there, so the caller must trust that script and the
//! checkout. The integrity checks happen inside the script before it runs
//! any canon check.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The main flow is `run.rs`; with a base commit, `base.rs` reads the
//! baseline and the pins there and `rule.rs` compares them with the working
//! tree's (docs/design/check-script/2_design.md §5, "The ratchet"); with
//! `--by-rule`, `report.rs` runs `execute`, reads the finding lines (`scan`,
//! shared with `baseline`) and `canon.baseline`, and tallies them via
//! `rule.rs`. How a failed run reads (its first failure, how it ended) is
//! `failure.rs`, for both modes. Reading the canon is the `sync` app's (the lower app); running
//! the script is the core's `script` module.

mod base;
mod failure;
mod report;
mod rule;
mod run;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::app::fetch::Refusal as Declaration;
use crate::app::resolve;
use crate::app::sync::Refusal as CanonRefusal;
use crate::composition::{Ctx, Runtime, State};
use crate::format::lint::Problem;
use crate::format::vendor::distance::Distance;
use crate::format::vendor::lock::Unreadable;
use crate::script::Ended;

pub(crate) use report::scan;

/// The most findings a `--by-rule` outcome lists; the counts cover every
/// finding.
pub const FINDINGS: usize = 200;

/// What the `check` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Run the `check.sh` that `canon.toml` at `root` places.
    Run {
        /// The adopting repository's root.
        root: PathBuf,
        /// The canon commit to measure the pins against; `None` for the
        /// mirror's `origin/HEAD`, or the local clone's `HEAD`.
        to: Option<String>,
        /// A local clone of the canon to read instead of the mirror.
        canon: Option<PathBuf>,
        /// The repository's own commit whose `canon.baseline` the working
        /// tree's may not exceed while a pin is unchanged; `None` compares
        /// nothing.
        base: Option<String>,
    },
    /// Count the findings of the adopter at `root`, per rule.
    ByRule {
        /// The adopting repository's root.
        root: PathBuf,
        /// Only these standards, each `STD-nn`; none means every adopted one.
        standards: Vec<String>,
    },
}

impl Command {
    /// What the audit log records: nothing, as a check writes nothing.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Run { .. } | Self::ByRule { .. } => None,
        }
    }
}

/// One rule's count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// `STD-nn`.
    pub standard: String,
    /// The rule's number.
    pub number: u32,
    /// The findings the scripts printed for it.
    pub findings: usize,
    /// The distinct files they are in.
    pub files: usize,
    /// The findings `canon.baseline` tolerates for it, over every path.
    pub baseline: u64,
}

/// One finding, as a script printed it: `STD-nn §Rn <path>[:<line>]: <what>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// `STD-nn`.
    pub standard: String,
    /// The rule's number.
    pub rule: u32,
    /// The path, relative to the root, without its line.
    pub path: String,
    /// The 1-based line, when the script gave one.
    pub line: Option<u32>,
    /// What is wrong, empty when the script gave no reason.
    pub message: String,
}

/// The counts and the bounded list of findings from `--by-rule`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByRule {
    /// The root, as given.
    pub root: PathBuf,
    /// The vendored directory, relative to the root.
    pub path: String,
    /// Each rule with a script or a finding, by standard and number.
    pub rules: Vec<Rule>,
    /// The findings of those rules, by standard, rule, path and line, at
    /// most [`FINDINGS`] of them.
    pub findings: Vec<Finding>,
    /// How many findings the rules hold, listed or not.
    pub total: usize,
    /// The list is cut: `total` is above [`FINDINGS`].
    pub cut: bool,
    /// The output was cut or its tail may be missing, so the counts are
    /// lower bounds.
    pub output_cut: bool,
    /// Something a script started may have outlived it.
    pub unswept: bool,
}

/// One pin, measured against the canon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// The version `canon.lock` pins.
    pub pinned: u32,
    /// The version at the canon commit, when it has the standard.
    pub current: Option<u32>,
    /// How far apart they are.
    pub distance: Distance,
}

/// The canon commit the pins were measured against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canon {
    /// The canon's URL, as declared.
    pub url: String,
    /// The full commit id.
    pub commit: String,
}

/// A baseline entry that is new or higher than at the base commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raised {
    /// The rule, `STD-nn §Rn`.
    pub rule: String,
    /// The path, relative to the root.
    pub path: String,
    /// Its count in the working tree, as the exact decimal text the
    /// baseline holds, however large.
    pub count: String,
    /// Its count at the base commit, as the exact decimal text the
    /// baseline holds; `None` when it had no entry.
    pub was: Option<String>,
}

/// The baseline compared with the base commit's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    /// The base, as given.
    pub rev: String,
    /// The full commit id it names.
    pub commit: String,
    /// Each entry new or higher than at the base that a moved pin of its
    /// standard admits, in the file's order.
    pub admitted: Vec<Raised>,
}

/// What a `check` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `check.sh` ran. Whether it passed is its exit, which the surface
    /// turns into the command's.
    Checked {
        /// The root, as given.
        root: PathBuf,
        /// The vendored directory, relative to the root.
        path: String,
        /// How the script ended.
        ended: Ended,
        /// What it printed, stdout lines then stderr lines, one entry per line.
        lines: Vec<String>,
        /// It printed past the output cap.
        truncated: bool,
        /// Its output may be missing a tail: a pipe was still held open.
        incomplete: bool,
        /// Something it started may have outlived it.
        unswept: bool,
        /// The canon commit measured against; `None` when no canon is
        /// reachable.
        canon: Option<Canon>,
        /// Each pin in `canon.lock`, measured; empty without a canon or readable pins.
        standards: Vec<Standard>,
        /// Why the pins could not be measured, when the lock could not be
        /// read or an implicitly selected canon was unreachable.
        unreachable: Option<String>,
        /// The baseline compared with the base commit's, when one was given.
        base: Option<Base>,
        /// Problems in the `[adopt]` declaration and the files beside it, as
        /// `canon lint` reports them.
        declaration: Vec<Problem>,
    },
    /// The scripts ran and their findings were counted per rule.
    ByRule(ByRule),
}

impl Outcome {
    /// How the script of a [`Self::Checked`] outcome failed; `None` when it
    /// exited 0, and for [`Self::ByRule`], whose failures are refusals.
    #[must_use]
    pub fn failure(&self) -> Option<ScriptFailure> {
        match self {
            Self::Checked { ended, lines, .. } => failure::ordinary(*ended, lines),
            Self::ByRule(_) => None,
        }
    }
}

/// How the `check.sh` of an ordinary check failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptFailure {
    /// It exited 1: something is tampered with or found.
    Failed {
        /// The first failure it printed, or its first line that is not
        /// blank; `None` when it printed neither.
        detail: Option<String>,
    },
    /// It could not run: it exited other than 0 or 1, was stopped by a
    /// signal or its deadline, or was interrupted.
    CannotRun {
        /// How it ended, without what it printed.
        why: String,
    },
}

/// Why a check did not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The declaration cannot be read.
    Declaration(Declaration),
    /// The vendored directory has no `check.sh`.
    NotSynced {
        /// The vendored directory.
        path: String,
    },
    /// The vendored `canon.lock` names a format this tool does not read;
    /// nothing was run or measured.
    LockFormat(i64),
    /// The generated list belongs to another profile or decline list.
    ChecksStale,
    /// The pins changed while the canon was being measured.
    Changed,
    /// A write replaced part of the vendor generation while `check.sh`
    /// ran, so its result may describe two generations; it is not reported.
    Superseded {
        /// The first path, in order, found changed.
        path: String,
    },
    /// A canon commit was asked for and the canon has no mirror.
    NotFetched {
        /// The canon's URL.
        url: String,
    },
    /// The canon at the commit cannot be read.
    Canon(CanonRefusal),
    /// The base commit's declaration or lock does not parse, so the
    /// baseline cannot be compared with it.
    BaseUnreadable {
        /// The base, as given.
        rev: String,
        /// The file, relative to the root.
        file: String,
        /// What is wrong with it.
        why: String,
    },
    /// A baseline entry is new or higher than at the base commit while the
    /// pinned tree of its standard is the base's.
    BaselineRaised {
        /// The base, as given.
        rev: String,
        /// Each such entry, in the file's order.
        raised: Vec<Raised>,
    },
    /// In `--by-rule`, a standard is not an id `STD-nn`.
    StandardInvalid(String),
    /// In `--by-rule`, the repository does not adopt the standard.
    NotAdopted(String),
    /// In `--by-rule` (or `baseline`), the scripts could not run: `check.sh`
    /// exited other than 0 or 1, was stopped by a signal or its deadline, or
    /// was interrupted.
    CannotRun {
        /// The vendored directory.
        path: String,
        /// How it ended, with the first line it printed about it.
        why: String,
    },
    /// In `--by-rule` (or `baseline`), `check.sh` exited 1 and printed no
    /// finding, so no script ran: a vendored file differs from its checksum,
    /// or the instruction file lost its managed block.
    Failed {
        /// The vendored directory.
        path: String,
        /// The first failure it printed.
        detail: String,
    },
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Declaration(refusal) => refusal.code(),
            Self::NotSynced { .. } | Self::CannotRun { .. } => "check_cannot_run",
            Self::ChecksStale => "checks_stale",
            Self::LockFormat(_) => "format_unsupported",
            Self::Changed | Self::Superseded { .. } => "concurrent_edit",
            Self::NotFetched { .. } => "canon_not_fetched",
            Self::Canon(refusal) => refusal.code(),
            Self::BaseUnreadable { .. } => "base_unreadable",
            Self::BaselineRaised { .. } => "baseline_raised",
            Self::Failed { .. } => "check_failed",
            Self::StandardInvalid(_) => "standard_id_invalid",
            Self::NotAdopted(_) => "standard_not_adopted",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Declaration(refusal) => refusal.message(),
            Self::NotSynced { path } => {
                format!("{path}/check.sh does not exist; run canon sync first")
            }
            Self::ChecksStale => {
                "check.sh was generated for another profile or decline list; run canon sync".into()
            }
            Self::LockFormat(found) => Unreadable::FormatUnsupported(*found).message(),
            Self::Changed => {
                "the vendored pins changed during check; run canon check again".to_owned()
            }
            Self::Superseded { path } => format!(
                "{path} changed while check.sh ran, so its result may mix two vendor \
                 generations and is not reported; run canon check again"
            ),
            Self::NotFetched { url } => {
                format!("the canon {url} has no mirror yet; run canon fetch, or pass --canon <dir>")
            }
            Self::Canon(refusal) => refusal.message(),
            Self::BaseUnreadable { rev, file, why } => format!(
                "{file} at {rev} cannot be read ({why}), so canon.baseline cannot be compared \
                 with it"
            ),
            Self::BaselineRaised { rev, raised } => raised_message(rev, raised),
            Self::CannotRun { path, why } => format!("{path}/check.sh could not run ({why})"),
            Self::Failed { path, detail } => {
                format!("{path}/check.sh failed before any script ran: {detail}")
            }
            Self::StandardInvalid(given) => {
                format!("--standard {given:?} is not a standard id STD-nn")
            }
            Self::NotAdopted(id) => format!("this repository does not adopt {id}"),
        }
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Declaration(refusal) => refusal.kind(),
            Self::NotSynced { .. } | Self::CannotRun { .. } | Self::StandardInvalid(_) => {
                Kind::Usage
            }
            Self::LockFormat(_) | Self::ChecksStale | Self::NotAdopted(_) => Kind::Refused,
            Self::Changed | Self::Superseded { .. } => Kind::Busy,
            Self::NotFetched { .. } => Kind::NotFound,
            Self::Canon(refusal) => refusal.kind(),
            Self::BaseUnreadable { .. } | Self::BaselineRaised { .. } | Self::Failed { .. } => {
                Kind::Refused
            }
        }
    }
}

/// Why a `check` command failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The check is refused: nothing ran, or, for
    /// [`Refusal::Superseded`], the script ran across a write and its result
    /// is withheld, or for `--by-rule`, `check.sh` could not run or failed
    /// before any script ran.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// For `--by-rule`, the declaration or vendored copy cannot be read, as
    /// `resolve` refuses it.
    #[error(transparent)]
    Resolve(#[from] resolve::Error),
    /// Reading the canon from git failed.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The working tree could not be read.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
    /// `check.sh` could not be started.
    #[error(transparent)]
    Script(#[from] crate::script::Error),
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { refusal, .. } => refusal.code(),
            Self::Resolve(err) => err.code(),
            Self::Git(err) => err.code(),
            Self::Worktree(err) => err.code(),
            Self::Script(err) => err.code(),
        }
    }

    /// How this failure is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Refused { refusal, .. } => refusal.kind(),
            Self::Resolve(err) => err.kind(),
            Self::Git(err) => err.kind(),
            Self::Worktree(err) => err.kind(),
            Self::Script(err) => err.kind(),
        }
    }
}

/// The `check` app's one translator into the workspace's error type
/// (STD-02 R12): a resolve, git, working-tree or script failure crosses as
/// its own error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Resolve(resolve) => resolve.into(),
            Error::Git(git) => git.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Script(script) => script.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `check` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct CheckApp;

impl App for CheckApp {
    type State = State;
    type Command = Command;
    type Outcome = Outcome;
    type Error = Error;

    fn audit(command: &Command) -> Option<AuditMeta> {
        command.audit()
    }

    /// Dispatch only: the error translation is the chokepoint's.
    fn run(ctx: &Ctx<'_>, command: Command) -> Result<Outcome, Error> {
        match command {
            Command::Run {
                root,
                to,
                canon,
                base,
            } => run::check(
                ctx,
                &root,
                &run::Against {
                    to: to.as_deref(),
                    canon: canon.as_deref(),
                    base: base.as_deref(),
                },
            ),
            Command::ByRule { root, standards } => report::by_rule(ctx, root, &standards),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `check` command through the kit's chokepoint, for the client
/// `origin`.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<CheckApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;

/// The message for entries `raised` since `rev`: the first three, and how
/// many more.
fn raised_message(rev: &str, raised: &[Raised]) -> String {
    const SHOWN: usize = 3;
    let mut named: Vec<String> = raised
        .iter()
        .take(SHOWN)
        .map(|entry| match &entry.was {
            Some(was) => format!("{} {} {} (was {was})", entry.rule, entry.path, entry.count),
            None => format!("{} {} {} (new)", entry.rule, entry.path, entry.count),
        })
        .collect();
    if raised.len() > SHOWN {
        named.push(format!("and {} more", raised.len() - SHOWN));
    }
    format!(
        "canon.baseline has {} entr{} new or higher than at {rev} while the pin of its \
         standard is unchanged: {}",
        raised.len(),
        if raised.len() == 1 { "y" } else { "ies" },
        named.join(", ")
    )
}
