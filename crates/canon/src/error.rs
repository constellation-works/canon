//! Defines surface failures and remedies; imports no sibling modules.
//!
//! What the surfaces decide about a failure: the remedy to print, and their
//! own failures (output that could not be written, a command line that does
//! not parse, an MCP session that could not be served).
//!
//! Every failure a command can end with is the workspace's one error type,
//! `canon_core::Error` (STD-02 R11). Units translate into it beside their
//! own typed errors (STD-02 R12), so nothing here converts one. How a
//! failure is shown and the exit code its kind calls for are the kit's:
//! `cw_cli::Sink::report` writes it and returns its `cw_cli::Exit`.

use canon_core::{Error, Kind};

/// The code an MCP tool that panicked is answered with.
pub(crate) const TOOL_PANICKED: &str = "tool_panicked";

/// Each fix this surface knows, keyed on the error's stable code (STD-02
/// R10). A remedy is spelled in this surface's commands, so it lives here,
/// and must be runnable as written (STD-02 R26): each keeps the reader on
/// the same data directory.
const HINTS: &[(&str, &str)] = &[
    (
        "adopt_not_declared",
        "pass --canon-url <url> with the canon's repository URL to start [adopt]",
    ),
    (
        "adopt_ids_empty",
        "pass one or more standard ids as STD-nn, such as STD-01",
    ),
    (
        "adopt_remove_canon_url_conflict",
        "drop --canon-url when removing ids, or drop --remove to add ids",
    ),
    (
        "base_unreadable",
        "fix the file the message names at that commit, or pass --base a commit whose canon.toml and canon.lock canon reads",
    ),
    (
        "baseline_invalid",
        "fix or delete the line the message names in canon.baseline, then run the command again",
    ),
    (
        "baseline_raised",
        "lower each entry the message names back to its count at the base, or fix the findings; only a sync that moves the standard's pin may raise its entries",
    ),
    (
        "block_malformed",
        "leave one '<!-- canon:begin -->' line and one '<!-- canon:end -->' line, in that order, in the instruction file, then run 'canon sync' again",
    ),
    (
        "canon_commit_not_fetched",
        "land the change in the canon's repository, run 'canon fetch' on the host that keeps the mirror, then run 'canon sync' again",
    ),
    (
        "canon_commit_unpublished",
        "land the change in the canon's repository (push it, or attach a patch for the canon and stop), then run 'canon sync' again at a commit the canon has",
    ),
    (
        "canon_exists",
        "pass another directory, or move the entry it names out of the way",
    ),
    (
        "canon_invalid",
        "pass --to a canon commit whose canon.toml has a [canon] table and whose standards 'canon lint' passes",
    ),
    (
        "canon_not_fetched",
        "run 'canon fetch' first, or pass --canon <dir> with a local clone of the canon",
    ),
    (
        "canon_not_found",
        "pass the directory that holds canon.toml",
    ),
    (
        "canon_source_unreadable",
        "make the canon's URL in [adopt] canon readable by git with your credentials ('git ls-remote <url>' must list it), then run 'canon sync' again",
    ),
    (
        "canon_url_conflict",
        "drop --canon-url to use the declared canon, or pass --dir with the repository you mean",
    ),
    (
        "canon_url_invalid",
        "use the canon's repository URL, without credentials, as [adopt] canon in canon.toml or --canon-url",
    ),
    (
        "canon_url_unsupported",
        "set [adopt] canon in canon.toml to an https://, ssh:// or git:// URL, or host:path; to read a local clone, run 'canon sync --canon <dir>' without --mirrors",
    ),
    (
        "check_cannot_run",
        "run 'canon sync' if check.sh is missing; otherwise install what the failing check needs (sh, sha256sum or shasum, and python3 for a Python script), then run 'canon check' again",
    ),
    (
        "check_failed",
        "fix each finding check.sh printed, or run 'canon sync' to restore a vendored file changed by hand, then run 'canon check' again",
    ),
    (
        "check_output_cut",
        "reduce script stdout and stderr output below the 1 MiB combined cap, and stop what holds their output open, then run 'canon baseline' again",
    ),
    (
        "concurrent_edit",
        "wait for any other operation to finish, review any intervening changes, then run the command again",
    ),
    (
        "deviation_missing",
        "record an [[adopt.deviation]] on the rule in canon.toml, citing the decision that allows it, then run 'canon baseline --admit' again",
    ),
    (
        "lint_failed",
        "fix each error the lint lists on stdout, then run 'canon lint' again",
    ),
    (
        "mirror_mismatch",
        "move the mirror directory the error names out of the way, then run 'canon fetch' again",
    ),
    (
        "no_provider",
        "create a provider directory (~/.claude, ~/.codex or ~/.gemini), or set CLAUDE_CONFIG_DIR or CODEX_HOME to an existing directory, then run 'canon setup' again",
    ),
    (
        "not_synced",
        "run 'canon sync' to vendor the declared standards, then run the command again",
    ),
    (
        "rev_unknown",
        "pass --rev a commit or branch that exists in this repository, such as HEAD; 'git log --oneline' lists the commits, or commit first if there are none",
    ),
    (
        "scribe_relay_stale",
        "wait for the relay to pull a fresh list (its host may be off), then run the import again",
    ),
    (
        "scribe_relay_unavailable",
        "check the relay spool and timer, then retry when the relay has pulled a fresh, complete list",
    ),
    (
        "standard_ambiguous",
        "the canon has two directories for one id; fix the canon, then run 'canon sync' again",
    ),
    (
        "standard_duplicate",
        "name each id once; 'canon lint' lists the declared set's problems",
    ),
    (
        "standard_invalid",
        "pass standard ids as STD-nn, such as STD-01",
    ),
    (
        "standard_not_adopted",
        "pass only ids listed in [adopt] standards in canon.toml",
    ),
    (
        "standard_unknown",
        "drop the id with 'canon adopt --remove <STD-nn>', or pass --to a canon commit that has it",
    ),
    (
        "store_wal_unavailable",
        "the next write creates the missing files: run a command that writes to this store, with the same --root, then read again",
    ),
    (
        "vendored_link",
        "replace the link with nothing (sync writes the file), then run 'canon sync' again",
    ),
    (
        "workspace_not_a_checkout",
        "run 'git init && git add . && git commit -m \"init\"' in the canon directory so HEAD names a commit, then run the command again",
    ),
];

/// The fixes that name a command's own flags, keyed on the command and the
/// code; they take the place of the code's fix in [`HINTS`] for that
/// command.
const COMMAND_HINTS: &[(&str, &str, &str)] = &[
    (
        "lint",
        "canon_not_found",
        "pass the directory that holds canon.toml; with --rev, the repository's root",
    ),
    (
        "adopt",
        "canon_invalid",
        "fix the problem the message names in the canon ('canon lint' there checks it), then run 'canon fetch', with --canon-url <url> when there is no [adopt] table",
    ),
    (
        "adopt",
        "canon_not_fetched",
        "run the canon fetch command the message names, then list again",
    ),
    (
        "adopt",
        "canon_url_unsupported",
        "--list needs the canon's https://, ssh:// or git:// URL, or host:path, in [adopt] canon or --canon-url; for a local clone, 'canon status <dir> --json' lists its standards",
    ),
    (
        "adopt",
        "rev_unknown",
        "the canon's remote has no default branch; point its HEAD at one, then run 'canon fetch', with --canon-url <url> when there is no [adopt] table",
    ),
    (
        "adopt",
        "standard_retired",
        "adopt the successor the message names, if there is one; 'canon adopt --list' shows what the canon offers",
    ),
    (
        "adopt",
        "standard_unknown",
        "pick an id from 'canon adopt --list'; if the standard is newer than the mirror, run 'canon fetch', with --canon-url <url> when there is no [adopt] table, then adopt it",
    ),
    (
        "amend",
        "canon_invalid",
        "repair the reported problem in the existing template or canon, or fix the reported lint problem in the change, then rerun 'canon amend --input <FILE>'",
    ),
    (
        "baseline",
        "check_cannot_run",
        "run 'canon sync' if check.sh is missing; otherwise install what the failing check needs (sh, sha256sum or shasum, and python3 for a Python script), then run 'canon baseline' again",
    ),
    (
        "baseline",
        "check_failed",
        "run 'canon sync' to restore a vendored file changed by hand, then run 'canon baseline' again",
    ),
    (
        "baseline",
        "rule_invalid",
        "pass --admit one rule as 'STD-nn §Rn', such as 'STD-12 §R13'",
    ),
    (
        "init",
        "rollback_failed",
        "look at each entry the message names, move or remove what 'canon init' left there, then run 'canon init' again",
    ),
    (
        "check",
        "rev_unknown",
        "pass --base a commit or branch that exists in this repository, such as origin/main; in CI, fetch it first",
    ),
];

/// The surface's own failures.
#[derive(Debug, thiserror::Error)]
enum SurfaceError {
    /// The kit could not write the output.
    #[error(transparent)]
    Output(cw_cli::Error),
    /// The command line does not parse: clap's own sentence.
    #[error("{0}")]
    Usage(String),
    /// A payload could not be encoded as a tool's JSON.
    #[error("cannot encode the result as JSON")]
    Encode(#[source] serde_json::Error),
    /// The MCP server could not be built or served.
    #[error(transparent)]
    Mcp(cw_mcp::Error),
    /// An adopter's `check.sh` found something; its payload, already
    /// printed, holds what it printed.
    #[error("{path}/check.sh failed{finding}")]
    CheckFailed {
        /// The vendored directory.
        path: String,
        /// `: ` and the first failure it printed, or nothing.
        finding: String,
    },
    /// An adopter's `check.sh` could not run.
    #[error("{path}/check.sh could not run ({why})")]
    CheckCannotRun {
        /// The vendored directory.
        path: String,
        /// How it ended.
        why: String,
    },
    /// An import stopped part-way; its payload, already printed, says what
    /// it did. The code and kind are those of what stopped it.
    #[error("{message}")]
    ImportStopped {
        /// The kind of what stopped it.
        kind: Kind,
        /// Its stable code.
        code: &'static str,
        /// One line naming the entry it stopped at and why.
        message: String,
    },
    /// A lint found errors; its payload, already printed, lists them.
    #[error(
        "{dir}: {} has {errors} lint error(s)",
        if *adopter { "the adopter declaration" } else { "the canon" }
    )]
    LintFailed {
        /// The directory the canon or adopter declaration was read from.
        dir: String,
        /// How many errors the lint found.
        errors: usize,
        /// True when `canon.toml` holds `[adopt]` and no `[canon]`.
        adopter: bool,
    },
}

impl SurfaceError {
    /// A stable `snake_case` code for this failure (STD-01 R19).
    fn code(&self) -> &'static str {
        match self {
            Self::Output(cw_cli::Error::Output(_)) => "output_error",
            Self::Output(cw_cli::Error::Encode(_)) => "output_encode_error",
            Self::Output(cw_cli::Error::Summaries { .. }) => "help_summaries",
            Self::Usage(_) => "usage_error",
            Self::Encode(_) => "output_encode_error",
            Self::Mcp(cw_mcp::Error::DuplicateTool { .. } | cw_mcp::Error::InputSchema { .. }) => {
                "mcp_tool_list"
            }
            Self::Mcp(cw_mcp::Error::Panicked { .. }) => TOOL_PANICKED,
            Self::Mcp(cw_mcp::Error::Runtime(_)) => "mcp_runtime",
            Self::Mcp(cw_mcp::Error::Connection(_)) => "mcp_connection",
            Self::CheckFailed { .. } => "check_failed",
            Self::CheckCannotRun { .. } => "check_cannot_run",
            Self::LintFailed { .. } => "lint_failed",
            Self::ImportStopped { code, .. } => code,
        }
    }

    /// How this failure is classified.
    fn kind(&self) -> Kind {
        match self {
            Self::Output(err) => err.kind(),
            Self::Usage(_) => Kind::Usage,
            Self::Encode(_) => Kind::Internal,
            Self::Mcp(err) => err.kind(),
            Self::CheckFailed { .. } | Self::LintFailed { .. } => Kind::Refused,
            Self::CheckCannotRun { .. } => Kind::Usage,
            Self::ImportStopped { kind, .. } => *kind,
        }
    }
}

/// The surface's one translator into the workspace's error type
/// (STD-02 R12).
impl From<SurfaceError> for Error {
    fn from(err: SurfaceError) -> Self {
        Self::new(err.kind(), err.code(), err)
    }
}

/// An output failure as the workspace's error type.
pub(crate) fn output_error(source: cw_cli::Error) -> Error {
    SurfaceError::Output(source).into()
}

/// A payload that could not become a tool's JSON, as the workspace's
/// error type.
pub(crate) fn encode_error(source: serde_json::Error) -> Error {
    SurfaceError::Encode(source).into()
}

/// The MCP server's own failure, as the workspace's error type.
pub(crate) fn mcp_error(source: cw_mcp::Error) -> Error {
    SurfaceError::Mcp(source).into()
}

/// A lint that found errors in the canon or adopter declaration read from
/// `dir`, as the workspace's error type: the command printed its payload and
/// still exits 1 (STD-01 R20).
pub(crate) fn lint_failed(dir: &str, errors: usize, adopter: bool) -> Error {
    SurfaceError::LintFailed {
        dir: dir.to_owned(),
        errors,
        adopter,
    }
    .into()
}

/// An import that stopped part-way, as the workspace's error type: the
/// command printed its payload and exits with its cause's code (STD-01 R20).
pub(crate) fn import_stopped(kind: Kind, code: &'static str, message: &str) -> Error {
    SurfaceError::ImportStopped {
        kind,
        code,
        message: message.to_owned(),
    }
    .into()
}

/// An adopter's `check.sh` under `path` that exited 1, with the first
/// failure it printed, as the workspace's error type: the command printed
/// its payload and exits 1 (STD-01 R20).
pub(crate) fn check_failed(path: &str, finding: Option<&str>) -> Error {
    SurfaceError::CheckFailed {
        path: path.to_owned(),
        finding: finding.map(|line| format!(": {line}")).unwrap_or_default(),
    }
    .into()
}

/// An adopter's `check.sh` under `path` that could not run, as the
/// workspace's error type: the command printed its payload and exits 2,
/// the script's own code for it.
pub(crate) fn check_cannot_run(path: &str, why: &str) -> Error {
    SurfaceError::CheckCannotRun {
        path: path.to_owned(),
        why: why.to_owned(),
    }
    .into()
}

/// A command line that is not usable as typed, as the workspace's error
/// type, which `Sink::report` exits 2 for. The message is clap's sentence
/// without its `error: ` prefix, a check of the surface's own that clap
/// cannot express (`GlobalArgs::check`), or, for a help-only parse
/// failure, the sentence `help_only_usage_message` synthesizes from
/// clap's help (`'canon inbox' requires a subcommand; run 'canon inbox
/// --help' for available commands`). That synthesized message carries
/// its own remedy: `usage_error` has no entry in `hint`, so JSON mode
/// reports it with `hint: null`. A command handler raises one the same
/// way.
pub(crate) fn usage_error(message: &str) -> Error {
    SurfaceError::Usage(message.to_owned()).into()
}

/// The fix for a failure of `command`, where it is known and not already
/// in the message (STD-01 R21).
pub(crate) fn hint(err: &Error, command: Option<&str>) -> Option<&'static str> {
    let code = err.code();
    let own = command.and_then(|command| {
        COMMAND_HINTS
            .iter()
            .find(|(name, known, _)| *name == command && *known == code)
            .map(|(_, _, hint)| *hint)
    });
    own.or_else(|| {
        HINTS
            .iter()
            .find(|(known, _)| *known == code)
            .map(|(_, hint)| *hint)
    })
}
