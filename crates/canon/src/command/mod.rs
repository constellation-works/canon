//! Maps command arguments to apps and payloads; imports error and output.
//!
//! Command dispatch: the noun enum and one module per noun.
//!
//! Each noun maps to exactly one app in `canon-core`, and lives in its own
//! module with its subcommands, flags, help and handlers; a noun that
//! outgrows one file becomes a directory with one file per verb. Cross-cutting
//! behaviour (the audit log) attaches once, in the kit's chokepoint that
//! every app's `exec` forwards to (STD-02 R24), not here.

mod adopt;
mod amend;
mod audit;
mod baseline;
mod certify;
mod change;
mod check;
mod due;
mod fetch;
mod foresight;
mod gap;
mod health;
mod inbox;
mod init;
mod lint;
mod migrate;
mod reindex;
mod resolve;
mod setup;
mod status;
mod sync;
mod upkeep;

use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Subcommand;
use std::path::PathBuf;

use crate::output::Output;

pub(crate) use adopt::AdoptArgs;
pub(crate) use amend::AmendArgs;
pub(crate) use audit::AuditArgs;
pub(crate) use baseline::BaselineArgs;
pub(crate) use certify::CertifyArgs;
pub(crate) use check::CheckArgs;
pub(crate) use due::DueArgs;
pub(crate) use fetch::FetchArgs;
pub(crate) use foresight::ForesightArgs;
pub(crate) use gap::GapArgs;
pub(crate) use health::HealthArgs;
pub(crate) use inbox::{
    InboxArgs, InboxCommand, InboxDraftArgs, InboxImportArgs, InboxListArgs, InboxResolveArgs,
    InboxShowArgs,
};
pub(crate) use init::InitArgs;
pub(crate) use lint::LintArgs;
pub(crate) use migrate::MigrateArgs;
pub(crate) use reindex::ReindexArgs;
pub(crate) use resolve::ResolveArgs;
pub(crate) use setup::SetupArgs;
pub(crate) use status::StatusArgs;
pub(crate) use sync::SyncArgs;
pub(crate) use upkeep::{Action as UpkeepAction, CloseArgs, KeepArgs, PassArgs, UpkeepArgs};

/// Top-level nouns.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Start a canon: canon.toml and the template for standards
    #[command(after_help = init::INIT_EXAMPLES)]
    Init(InitArgs),
    /// Check that a canon follows the format
    #[command(after_help = lint::LINT_EXAMPLES)]
    Lint(LintArgs),
    /// Give a canon in the old layout its canon.toml and rules.toml, once
    #[command(after_help = migrate::MIGRATE_EXAMPLES)]
    Migrate(MigrateArgs),
    /// Read each adopter's pins, integrity and block, and the upkeep due
    #[command(after_help = status::STATUS_EXAMPLES)]
    Status(StatusArgs),
    /// Compute an upkeep pass's candidates, keep a rule, or close the pass
    #[command(after_help = upkeep::UPKEEP_EXAMPLES)]
    Upkeep(UpkeepArgs),
    /// Report the readings that say whether the canon is governing
    #[command(after_help = health::HEALTH_EXAMPLES)]
    Health(HealthArgs),
    /// Add standards to, or remove them from, this repository's declared set
    #[command(after_help = adopt::ADOPT_EXAMPLES)]
    Adopt(AdoptArgs),
    /// Write one change to a standard in the working tree; commits nothing
    #[command(after_help = amend::AMEND_EXAMPLES)]
    Amend(AmendArgs),
    /// Rewrite stale generated INDEX.md files; commits nothing
    #[command(after_help = reindex::REINDEX_EXAMPLES)]
    Reindex(ReindexArgs),
    /// Clone or update the mirror of the canon this repository declares
    #[command(after_help = fetch::FETCH_EXAMPLES)]
    Fetch(FetchArgs),
    /// Vendor the declared standards at one canon commit
    #[command(after_help = sync::SYNC_EXAMPLES)]
    Sync(SyncArgs),
    /// List the foresight questions and the canon's answer to each
    #[command(after_help = foresight::FORESIGHT_EXAMPLES)]
    Foresight(ForesightArgs),
    /// Run the vendored check.sh and say how far each pin is from the canon
    #[command(after_help = check::CHECK_EXAMPLES)]
    Check(CheckArgs),
    /// Say which adopted standards bind a change, with their rule indexes
    #[command(after_help = resolve::RESOLVE_EXAMPLES)]
    Resolve(ResolveArgs),
    /// Count the repository's findings per rule
    #[command(after_help = audit::AUDIT_EXAMPLES)]
    Audit(AuditArgs),
    /// Lower canon.baseline to current findings, or record one rule's counts
    #[command(after_help = baseline::BASELINE_EXAMPLES)]
    Baseline(BaselineArgs),
    /// Record in the ledger that a reader read files against a standard
    #[command(after_help = certify::CERTIFY_EXAMPLES)]
    Certify(CertifyArgs),
    /// List the files a reader still owes, with each standard's totals
    #[command(after_help = due::DUE_EXAMPLES)]
    Due(DueArgs),
    /// File an inbox item: a gap, a miss or a correction
    #[command(after_help = gap::GAP_EXAMPLES)]
    Gap(GapArgs),
    /// List, show, draft and resolve inbox items
    #[command(after_help = inbox::INBOX_EXAMPLES)]
    Inbox(InboxArgs),
    /// Install the canon skill for an agent harness, or remove it
    #[command(after_help = setup::SETUP_EXAMPLES)]
    Setup(SetupArgs),
}

impl Command {
    /// The command's name as typed, which a remedy may depend on.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Init(_) => "init",
            Self::Lint(_) => "lint",
            Self::Migrate(_) => "migrate",
            Self::Status(_) => "status",
            Self::Upkeep(_) => "upkeep",
            Self::Health(_) => "health",
            Self::Adopt(_) => "adopt",
            Self::Amend(_) => "amend",
            Self::Reindex(_) => "reindex",
            Self::Fetch(_) => "fetch",
            Self::Sync(_) => "sync",
            Self::Foresight(_) => "foresight",
            Self::Check(_) => "check",
            Self::Resolve(_) => "resolve",
            Self::Audit(_) => "audit",
            Self::Baseline(_) => "baseline",
            Self::Certify(_) => "certify",
            Self::Due(_) => "due",
            Self::Gap(_) => "gap",
            Self::Inbox(_) => "inbox",
            Self::Setup(_) => "setup",
        }
    }
}

/// The default directory: the one the command runs in.
pub(super) fn here() -> PathBuf {
    PathBuf::from(".")
}

/// Run one command against `runtime` for the client `origin`, render its
/// outcome with `finish`, then settle its audit record: the line follows the
/// output, and a line that could not be written comes back as the warning.
pub(crate) fn run<R>(
    command: Command,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    match command {
        Command::Init(args) => init::run(args, runtime, origin, finish),
        Command::Lint(args) => lint::run(args, runtime, origin, finish),
        Command::Migrate(args) => migrate::run(args, runtime, origin, finish),
        Command::Status(args) => status::run(args, runtime, origin, finish),
        Command::Upkeep(args) => upkeep::run(args, runtime, origin, finish),
        Command::Health(args) => health::run(args, runtime, origin, finish),
        Command::Adopt(args) => adopt::run(args, runtime, origin, finish),
        Command::Amend(args) => amend::run(args, runtime, origin, finish),
        Command::Reindex(args) => reindex::run(args, runtime, origin, finish),
        Command::Fetch(args) => fetch::run(args, runtime, origin, finish),
        Command::Sync(args) => sync::run(args, runtime, origin, finish),
        Command::Foresight(args) => foresight::run(args, runtime, origin, finish),
        Command::Check(args) => check::run(args, runtime, origin, finish),
        Command::Resolve(args) => resolve::run(args, runtime, origin, finish),
        Command::Audit(args) => audit::run(args, runtime, origin, finish),
        Command::Baseline(args) => baseline::run(args, runtime, origin, finish),
        Command::Certify(args) => certify::run(args, runtime, origin, finish),
        Command::Due(args) => due::run(args, runtime, origin, finish),
        Command::Gap(args) => gap::run(args, runtime, origin, finish),
        Command::Inbox(args) => inbox::run(args, runtime, origin, finish),
        Command::Setup(args) => setup::run(args, runtime, origin, finish),
    }
}
