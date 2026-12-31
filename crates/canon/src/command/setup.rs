//! The `setup` command: install the canon skill and plugin files for an
//! agent harness, or remove them. The handler maps the arguments to the
//! `setup` app's `Command`, calls `app::setup::exec`, and turns the
//! `Outcome` into a payload (STD-02 R2). It is not an MCP tool.

use canon_core::app::setup::{self, Action, Outcome, Provider, ProviderState};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::{Args, ValueEnum};

use crate::output::{Output, Payload, SetupFile, SetupPayload, SetupProvider};

pub(super) const SETUP_EXAMPLES: &str = "\
Examples:
  canon setup
  canon setup --provider claude --provider codex
  canon setup --remove --json

It writes the canon skill for each provider whose directory exists
(~/.claude or CLAUDE_CONFIG_DIR, CODEX_HOME or ~/.codex, ~/.gemini) and
keeps a receipt in the data directory. A file changed since setup wrote it
is preserved. For Antigravity, setup writes plugin.json and mcp.json directly
under ~/.gemini/config/plugins/canon/; for Claude Code and Codex, it prints
the MCP command to run. Restart each harness afterwards. canon must be on
PATH for the MCP server to start.";

/// Arguments to `setup`.
#[derive(Debug, Args)]
pub(crate) struct SetupArgs {
    /// Repeatable: claude, codex or antigravity [default: found or installed]
    // Shown in the words above: the parser's own list would push every
    // option's text onto a second line (STD-01 R22).
    #[arg(
        long = "provider",
        value_name = "PROVIDER",
        value_enum,
        hide_possible_values = true
    )]
    pub(crate) providers: Vec<ProviderArg>,
    /// Remove setup's files, keeping any changed since [default: false]
    #[arg(long)]
    pub(crate) remove: bool,
}

/// A provider as the command line names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum ProviderArg {
    /// Claude Code
    Claude,
    /// Codex
    Codex,
    /// Antigravity
    Antigravity,
}

impl From<ProviderArg> for Provider {
    fn from(arg: ProviderArg) -> Self {
        match arg {
            ProviderArg::Claude => Self::Claude,
            ProviderArg::Codex => Self::Codex,
            ProviderArg::Antigravity => Self::Antigravity,
        }
    }
}

/// Run `setup` through the `setup` app against `runtime` for `origin`,
/// pass the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: SetupArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let mut providers: Vec<Provider> = args.providers.into_iter().map(Provider::from).collect();
    providers.sort();
    providers.dedup();
    let command = if args.remove {
        setup::Command::Remove { providers }
    } else {
        setup::Command::Install { providers }
    };
    let (outcome, audit) = setup::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's outcome as the payload every output mode renders, with a
/// one-line notice naming the steps left to the user (STD-01 R30).
fn output(outcome: Outcome) -> Output {
    let Outcome {
        action,
        providers,
        next,
    } = outcome;
    let action = match action {
        Action::Install => "install",
        Action::Remove => "remove",
    };
    let providers: Vec<SetupProvider> = providers
        .into_iter()
        .map(|report| SetupProvider {
            provider: report.provider.name().to_owned(),
            root: report.root.display().to_string(),
            state: match report.state {
                ProviderState::Installed => "installed",
                ProviderState::Removed => "removed",
                ProviderState::Skipped => "skipped",
            }
            .to_owned(),
            reason: report.reason,
            files: report
                .files
                .into_iter()
                .map(|file| SetupFile {
                    path: file.path,
                    status: file.status.name().to_owned(),
                    reason: file.reason,
                })
                .collect(),
        })
        .collect();
    let done = providers
        .iter()
        .filter(|provider| provider.state != "skipped")
        .count();
    let mut notice = format!("setup: {action} for {done} provider(s)");
    if !next.is_empty() {
        notice.push_str("; next: ");
        notice.push_str(&next.join("; "));
    }
    let mut output = Output::new(Payload::Setup(SetupPayload {
        action: action.to_owned(),
        providers,
        next,
    }));
    output.notice = Some(notice);
    output
}
