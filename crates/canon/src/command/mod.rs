//! Maps command arguments to apps and payloads; imports error and output.
//!
//! Command dispatch: the noun enum and one module per noun.
//!
//! Each noun maps to exactly one app in `canon-core`, and lives in its own
//! module with its subcommands, flags, help and handlers; a noun that
//! outgrows one file becomes a directory with one file per verb. Cross-cutting
//! behaviour (the audit log) attaches once, in the kit's chokepoint that
//! every app's `exec` forwards to (STD-02 R24), not here.

mod common;

mod status;

mod init;

mod lint;

mod migrate;

mod note;

use crate::output::Output;
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Subcommand;

pub(crate) use init::InitArgs;
pub(crate) use lint::LintArgs;
pub(crate) use migrate::MigrateArgs;
pub(crate) use note::{AddArgs, ListArgs, NoteCommand, ShowArgs};
pub(crate) use status::StatusArgs;

/// Top-level nouns.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Show the data directory and the store format
    #[command(after_help = status::STATUS_EXAMPLES)]
    Status(StatusArgs),
    /// Start a canon: canon.toml and the template for standards
    #[command(after_help = init::INIT_EXAMPLES)]
    Init(InitArgs),
    /// Check that a canon follows the format
    #[command(after_help = lint::LINT_EXAMPLES)]
    Lint(LintArgs),
    /// Give a canon in the old layout its canon.toml and rules.toml, once
    #[command(after_help = migrate::MIGRATE_EXAMPLES)]
    Migrate(MigrateArgs),
    /// Add, list and show notes
    #[command(subcommand, after_help = note::NOTE_EXAMPLES)]
    Note(NoteCommand),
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
        Command::Status(args) => status::run(args, runtime, origin, finish),
        Command::Init(args) => init::run(args, runtime, origin, finish),
        Command::Lint(args) => lint::run(args, runtime, origin, finish),
        Command::Migrate(args) => migrate::run(args, runtime, origin, finish),
        Command::Note(command) => note::run(command, runtime, origin, finish),
    }
}
