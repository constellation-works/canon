//! The `certify` app: write one row per file into an adopter's
//! certification ledger for one standard
//! (docs/design/certification-ledger/2_design.md §5). Audited, since it
//! writes. The caller names the standard, the files, the result and the
//! reader; the app computes each file's blob id, the pinned version and the
//! date, and takes each file's rule set from the `resolve` app, so a change
//! and a sweep get the same answer.
//!
//! [`exec`] forwards to the kit's chokepoint, [`cw_app::exec`], like every
//! app's. The one flow is `write.rs`; the pure part, `rule.rs`. The ledger's
//! text is `format::ledger`'s.

mod rule;
mod write;

use cw_app::{App, AuditMeta, Finished, Origin};
use cw_base::Kind;
use std::path::PathBuf;

use crate::app::resolve;
use crate::composition::{Ctx, Runtime, State};

/// What the `certify` app can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Write a row for each of `paths` into the ledger of `standard` at
    /// `root`.
    Certify {
        /// The adopting repository's root.
        root: PathBuf,
        /// The standard, `STD-nn`; `std-2` reads as `STD-02`.
        standard: String,
        /// The files read, relative to the root; all are written or none.
        paths: Vec<String>,
        /// The rules found broken and left, each `Rn`; none for `clean`.
        open: Vec<String>,
        /// The reader's label: a model, a crew or a person.
        reader: String,
    },
}

impl Command {
    /// What the audit log records: the command, never its arguments.
    /// Exhaustive, so a new command decides (STD-02 R27).
    pub(crate) fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Certify { .. } => Some(AuditMeta::new("certify")),
        }
    }
}

/// One row a `certify` wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certified {
    /// The file, relative to the root.
    pub path: String,
    /// The git blob id of its bytes in the working tree.
    pub blob: String,
}

/// What a `certify` command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The ledger holds a row for each file.
    Certified {
        /// The root, as given.
        root: PathBuf,
        /// The standard, `STD-nn`.
        standard: String,
        /// The ledger file, relative to the root.
        file: String,
        /// The standard's pinned version, which each row records.
        version: u32,
        /// The result each row records: `clean`, or `open:` and the rules.
        result: String,
        /// The date each row records, `YYYY-MM-DD`, UTC.
        date: String,
        /// The reader each row records.
        reader: String,
        /// Each row written, in path order.
        rows: Vec<Certified>,
        /// The paths whose earlier rows were dropped, no longer tracked or
        /// bound, in path order.
        dropped: Vec<String>,
    },
}

/// Why a `certify` wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No path was given.
    NoPaths,
    /// The reader's label is empty, blank or holds a control character.
    Reader,
    /// A `--open` entry is not `Rn`.
    Rule(String),
    /// The standard is not an id `STD-nn`.
    StandardInvalid(String),
    /// The repository does not adopt the standard.
    NotAdopted(String),
    /// The standard's vendored copy cannot be read whole.
    Vendored {
        /// The code `resolve` gives the problem.
        code: &'static str,
        /// Its message.
        message: String,
    },
    /// A path is not a relative path of plain segments beneath the root.
    PathInvalid(String),
    /// A path is the vendored directory or beneath it.
    PathVendored {
        /// The path.
        path: String,
        /// The vendored directory.
        vendored: String,
    },
    /// The index does not track the path.
    NotTracked(String),
    /// The index tracks the path as a link or a submodule.
    NotRegular(String),
    /// The standard does not bind the path.
    NotBound {
        /// The path.
        path: String,
        /// The standard.
        standard: String,
    },
    /// A `--open` rule is not in the file's rule set.
    NotInRuleSet {
        /// The path.
        path: String,
        /// The standard.
        standard: String,
        /// The rule number.
        rule: u32,
        /// The file's rule set, by number.
        rules: Vec<u32>,
    },
    /// The ledger file cannot be parsed; the message names the line.
    Ledger(String),
    /// Another operation holds the repository's worktree lock.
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
            Self::NoPaths => "paths_missing",
            Self::Reader => "reader_invalid",
            Self::Rule(_) => "rule_invalid",
            Self::StandardInvalid(_) => "standard_id_invalid",
            Self::NotAdopted(_) => "standard_not_adopted",
            Self::Vendored { code, .. } => code,
            Self::PathInvalid(_) => "path_invalid",
            Self::PathVendored { .. } => "path_vendored",
            Self::NotTracked(_) => "path_not_tracked",
            Self::NotRegular(_) => "path_not_regular",
            Self::NotBound { .. } => "path_not_bound",
            Self::NotInRuleSet { .. } => "rule_not_in_set",
            Self::Ledger(_) => "ledger_invalid",
            Self::Busy { .. } => "concurrent_edit",
        }
    }

    /// A one-line message; each says nothing was written.
    #[must_use]
    pub fn message(&self) -> String {
        let said = match self {
            Self::NoPaths => "name one or more files to certify".to_owned(),
            Self::Reader => {
                "--by is empty or holds a control character; pass the reader's label, such as \
                 a model, a crew or a person"
                    .to_owned()
            }
            Self::Rule(given) => format!("--open {given:?} is not a rule such as R24"),
            Self::StandardInvalid(given) => {
                format!("--standard {given:?} is not a standard id STD-nn")
            }
            Self::NotAdopted(id) => format!("this repository does not adopt {id}"),
            Self::Vendored { message, .. } => message.clone(),
            Self::PathInvalid(path) => {
                format!("{path:?} is not a path of plain segments beneath the repository's root")
            }
            Self::PathVendored { path, vendored } => format!(
                "{path} is in the vendored directory {vendored}, which holds the canon's bytes"
            ),
            Self::NotTracked(path) => format!("{path} is not a file git tracks"),
            Self::NotRegular(path) => {
                format!("{path} is tracked as a link or a submodule, not a regular file")
            }
            Self::NotBound { path, standard } => {
                format!("{standard} does not bind {path}, as canon resolve --paths reads it")
            }
            Self::NotInRuleSet {
                path,
                standard,
                rule,
                rules,
            } => {
                let set = if rules.is_empty() {
                    "none".to_owned()
                } else {
                    rules
                        .iter()
                        .map(|number| format!("R{number}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                format!(
                    "--open R{rule} is not in {path}'s rule set for {standard}, the rules a \
                     reader checks there: {set}"
                )
            }
            Self::Ledger(message) => format!("{message}; fix the ledger file by hand"),
            Self::Busy { holder } => {
                let identity = holder
                    .map(|pid| format!(" (pid {pid})"))
                    .unwrap_or_default();
                format!(
                    "another operation holds this repository's worktree lock{identity}; wait \
                     for it to finish and run certify again"
                )
            }
        };
        format!("{said}; nothing was written")
    }

    /// How the refusal is classified. Exhaustive (STD-02 R27).
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::NoPaths
            | Self::Reader
            | Self::Rule(_)
            | Self::StandardInvalid(_)
            | Self::PathInvalid(_) => Kind::Usage,
            Self::NotAdopted(_)
            | Self::Vendored { .. }
            | Self::PathVendored { .. }
            | Self::NotTracked(_)
            | Self::NotRegular(_)
            | Self::NotBound { .. }
            | Self::NotInRuleSet { .. } => Kind::Refused,
            Self::Ledger(_) => Kind::Corrupt,
            Self::Busy { .. } => Kind::Busy,
        }
    }
}

/// Why a `certify` command failed; nothing was written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The certification is refused.
    #[error("{root}: {message}", root = root.display(), message = refusal.message())]
    Refused {
        /// The root, as given.
        root: PathBuf,
        /// Why.
        refusal: Refusal,
    },
    /// The declaration or the vendored copy cannot be read, as `resolve`
    /// refuses it.
    #[error(transparent)]
    Resolve(#[from] resolve::Error),
    /// Listing the tracked files or hashing a file failed.
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// The working tree could not be read or written.
    #[error(transparent)]
    Worktree(#[from] crate::worktree::Error),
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
        }
    }
}

/// The `certify` app's one translator into the workspace's error type
/// (STD-02 R12): a resolve, git or working-tree failure crosses as its own
/// error.
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Resolve(resolve) => resolve.into(),
            Error::Git(git) => git.into(),
            Error::Worktree(worktree) => worktree.into(),
            Error::Refused { .. } => Self::new(err.kind(), err.code(), err),
        }
    }
}

/// The `certify` app as the kit's chokepoint sees it.
#[derive(Debug)]
pub(crate) struct CertifyApp;

impl App for CertifyApp {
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
            Command::Certify {
                root,
                standard,
                paths,
                open,
                reader,
            } => write::certify(
                ctx,
                root,
                &write::Claim {
                    standard: &standard,
                    paths: &paths,
                    open: &open,
                    reader: &reader,
                },
            ),
        }
    }

    fn target(_outcome: &Outcome) -> Option<String> {
        None
    }
}

/// Run one `certify` command through the kit's chokepoint, for the client
/// `origin`. Its audit record starts before it runs, as a failure, and is
/// settled by the caller once the outcome is shown.
pub fn exec(runtime: &Runtime, origin: &Origin, command: Command) -> Finished<Outcome> {
    cw_app::exec::<CertifyApp>(runtime, origin, command)
}

#[cfg(test)]
mod tests;
