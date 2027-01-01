//! Serves commands as MCP tools; imports cli, command, error and output.
//!
//! The MCP surface: most commands as tools, all but `setup`, `completions`
//! and `mcp` itself, served by the kit's `cw-mcp` on standard input and
//! output from `canon mcp`.
//!
//! A tool is a second mapping onto the same command, not a second command:
//! its input is the command's own clap `Args` struct (which also derives
//! `Deserialize` and `JsonSchema`; a text argument is read through its
//! type's `FromStr`), its description is the
//! command's summary, and its function wraps the input in the CLI's
//! [`Command`] and calls the same handler, [`command::run`], which runs the
//! app through `app::<app>::exec` and the kit's `cw_app::exec`. So the tool
//! holds no rule, store call or file access, and its result is the value
//! `--json` prints ([`Payload`]). A failure is the command's own
//! error, with the template's code, which the kit answers as a tool error;
//! a failure the payload itself reports (`Output::failure`) returns the
//! payload alone.
//!
//! The server runs against the runtime `run` started from the environment
//! `main` captured; this module reads no environment and never writes to
//! standard output, which carries the protocol. Command and payload warnings
//! (`command.warnings()` and `output.warnings`) are logged only, preserving
//! `--json` payload parity. Only an audit-outcome write warning is attached to
//! the tool result, under `audit_warnings`, so callers see it whatever the log
//! level without colliding with a payload's own `warnings` field.
//!
//! To add a tool for a new command: give its `Args` the same derives as
//! `LintArgs`, and add one line to [`tools`].

use canon_core::{APP, Error, Origin, Runtime, State};
use clap::CommandFactory;
use cw_mcp::schemars::JsonSchema;
use cw_mcp::{Access, Server, ServerInfo, Tool};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::cli::Cli;
use crate::command::{
    self, AdoptArgs, AmendArgs, BaselineArgs, CheckArgs, Command, FetchArgs, GapArgs, InboxArgs,
    InboxCommand, InboxDraftArgs, InboxImportArgs, InboxListArgs, InboxResolveArgs, InboxShowArgs,
    InitArgs, LintArgs, ResolveArgs, StatusArgs, SyncArgs,
};
use crate::error::{self, TOOL_PANICKED};
use crate::output::Payload;

/// Serve every tool on standard input and output until the input closes.
pub(crate) fn serve(runtime: Runtime) -> Result<(), Error> {
    server(runtime)?.serve_stdio().map_err(error::mcp_error)
}

/// The server over `runtime`: the program's name and version (with the
/// source commit, as `canon --version` names it), and every tool.
///
/// # Errors
///
/// `mcp_tool_list` when the kit refuses the tool list.
pub fn server(runtime: Runtime) -> Result<Server<State>, Error> {
    let info = ServerInfo::new(APP, env!("CANON_VERSION"), TOOL_PANICKED);
    Server::new(info, runtime, tools()).map_err(error::mcp_error)
}

/// Every tool, one per registered command that runs, in the order `tools/list`
/// gives them.
fn tools() -> Vec<Tool<State>> {
    vec![
        tool::<InitArgs>(&["init"], Access::Mutating, Command::Init),
        tool::<LintArgs>(&["lint"], Access::ReadOnly, Command::Lint),
        tool::<StatusArgs>(&["status"], Access::ReadOnly, Command::Status),
        tool::<AdoptArgs>(&["adopt"], Access::Mutating, Command::Adopt),
        tool::<AmendArgs>(&["amend"], Access::Mutating, Command::Amend),
        tool::<FetchArgs>(&["fetch"], Access::Mutating, Command::Fetch),
        tool::<SyncArgs>(&["sync"], Access::Mutating, Command::Sync),
        tool::<CheckArgs>(&["check"], Access::Mutating, Command::Check),
        tool::<ResolveArgs>(&["resolve"], Access::ReadOnly, Command::Resolve),
        tool::<BaselineArgs>(&["baseline"], Access::Mutating, Command::Baseline),
        tool::<GapArgs>(&["gap"], Access::Mutating, Command::Gap),
        tool::<InboxListArgs>(&["inbox", "list"], Access::ReadOnly, |args| {
            inbox(InboxCommand::List(args))
        }),
        tool::<InboxShowArgs>(&["inbox", "show"], Access::ReadOnly, |args| {
            inbox(InboxCommand::Show(args))
        }),
        tool::<InboxDraftArgs>(&["inbox", "draft"], Access::Mutating, |args| {
            inbox(InboxCommand::Draft(args))
        }),
        tool::<InboxImportArgs>(&["inbox", "import"], Access::Mutating, |args| {
            inbox(InboxCommand::Import(args))
        }),
        tool::<InboxResolveArgs>(&["inbox", "resolve"], Access::Mutating, |args| {
            inbox(InboxCommand::Resolve(args))
        }),
    ]
}

/// The `inbox` command running one verb.
fn inbox(command: InboxCommand) -> Command {
    Command::Inbox(InboxArgs { command })
}

/// The tool for the command at `path`: named by the path joined with `_`,
/// described by the command's summary, and running `wrap(input)` through
/// the command's handler.
fn tool<I>(path: &[&str], access: Access, wrap: fn(I) -> Command) -> Tool<State>
where
    I: DeserializeOwned + JsonSchema + Send + 'static,
{
    Tool::new::<I>(
        path.join("_"),
        summary(path),
        access,
        move |runtime, origin, input| call(runtime, origin, wrap(input)),
    )
}

/// The command's one-line summary, from its clap declaration (STD-01 R25).
fn summary(path: &[&str]) -> String {
    let mut cmd = Cli::command();
    for name in path {
        match cmd.find_subcommand(name) {
            Some(sub) => cmd = sub.clone(),
            None => return String::new(),
        }
    }
    cmd.get_about().map(ToString::to_string).unwrap_or_default()
}

/// Run `command` through the same handler the command line uses, settle its
/// audit record, and return what `--json` prints, carrying any audit-write
/// warning in `audit_warnings` so the log level cannot hide it and a payload's
/// own `warnings` field stays untouched (STD-02 R31, R32).
fn call(runtime: &Runtime, origin: &Origin, command: Command) -> Result<Value, Error> {
    for warning in command.warnings() {
        tracing::warn!(warning = ?warning, "command warning");
    }
    let (outcome, audit_warning) = command::run(command, runtime, origin, |outcome| outcome);

    let audit_warning = audit_warning.map(|warning| {
        let text = warning.to_string();
        tracing::warn!(warning = ?text, "audit line not written");
        text
    });

    let output = outcome?;
    for warning in &output.warnings {
        tracing::warn!(warning = ?warning, "store warning");
    }

    let mut value = json(&output.payload)?;
    attach_warnings(&mut value, audit_warning);
    Ok(value)
}

/// Attach `audit_warning` under `value["audit_warnings"]` when present,
/// leaving any payload `warnings` field (such as `amend`'s typed warning
/// objects) untouched.
fn attach_warnings(value: &mut Value, audit_warning: Option<String>) {
    let Some(warning) = audit_warning else {
        return;
    };
    if let Some(object) = value.as_object_mut() {
        match object
            .get_mut("audit_warnings")
            .and_then(Value::as_array_mut)
        {
            Some(existing) => existing.push(Value::String(warning)),
            None => {
                object.insert(
                    String::from("audit_warnings"),
                    Value::Array(vec![Value::String(warning)]),
                );
            }
        }
    }
}

/// The payload as the tool's JSON: the same value `--json` prints.
fn json(payload: &Payload) -> Result<Value, Error> {
    serde_json::to_value(payload).map_err(error::encode_error)
}
