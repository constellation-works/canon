//! Declares the root command and global flags; imports command and error.
//!
//! The root of the command tree: the program, its global flags and the
//! parse entry point. Each noun's subcommands, flags and help live beside its
//! handlers in `command/` (STD-01 R25: declared once). `--help` is rendered
//! from these doc comments, so they are user-facing text: placeholders like
//! `<id>`, never real ids or tracker numbers (STD-01 R23).

use canon_core::env::{FORMAT, ROOT};
use canon_core::{APP, Error};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use cw_cli::help::{self, Group};
use cw_cli::{Format, completion};
use std::ffi::OsString;
use std::path::PathBuf;

use crate::command::Command;
use crate::error;

/// Help heading for the flags every command accepts.
const GLOBAL: &str = "Global options";

const ROOT_EXAMPLES: &str = concat!(
    "Examples:\n",
    "  canon init my-rules first-canon\n",
    "  canon lint ../my-canon\n",
    "  canon lint --json\n",
    "\n",
    "Exit status: 0 on success, 1 when a command fails, 2 on a usage error.",
);

/// The root help's command groups, in order; the kit renders each command
/// under its heading with its one-line summary.
const GROUPS: &[Group<'_>] = &[
    Group {
        heading: "Setup",
        commands: &["init", "setup", "completions", "help"],
    },
    Group {
        heading: "Canon",
        commands: &["lint", "status", "amend", "foresight", "upkeep", "health"],
    },
    Group {
        heading: "Vendor",
        commands: &["adopt", "fetch", "sync", "check"],
    },
    Group {
        heading: "Review",
        commands: &["baseline", "resolve", "certify", "due"],
    },
    Group {
        heading: "Inbox",
        commands: &["gap", "inbox"],
    },
    Group {
        heading: "Agents",
        commands: &["mcp"],
    },
];

/// The kit's completions subcommand's name.
const COMPLETIONS: &str = "completions";

const COMPLETIONS_EXAMPLES: &str = "\
Examples:
  canon completions zsh
  canon completions fish

The script goes to stdout as is, whatever the output format. Save it where
your shell loads completions, such as a directory on zsh's fpath as _canon.";

const MCP_EXAMPLES: &str = "\
Examples:
  canon mcp
  canon --root ~/data mcp

Point an MCP client at the command. It serves until its input closes.
`setup`, `completions` and `mcp` are not served as tools.";

/// Keep versioned engineering rules, vendor pinned copies into adopting
/// repositories, and report whether each rule is checked, used and worth keeping.
#[derive(Debug, Parser)]
#[command(
    name = "canon",
    version = env!("CANON_VERSION"),
    arg_required_else_help = true,
    propagate_version = true,
    after_help = ROOT_EXAMPLES
)]
pub(crate) struct Cli {
    #[command(flatten)]
    pub(crate) global: GlobalArgs,

    #[command(subcommand)]
    pub(crate) command: Invocation,
}

impl Cli {
    /// Parse a command line as clap declares it. `help_width` is the width
    /// root help wraps to, `None` off a terminal. The checks clap cannot
    /// express are [`GlobalArgs::check`]'s.
    pub(crate) fn parse_args(
        args: &[OsString],
        help_width: Option<usize>,
    ) -> Result<Parsed, clap::Error> {
        let matches = root(help_width).try_get_matches_from(args)?;
        if matches.subcommand_name() == Some(COMPLETIONS) {
            let global = GlobalArgs::from_arg_matches(&matches)?;
            return Ok(Parsed::Completions(matches, global));
        }
        Self::from_arg_matches(&matches).map(|cli| Parsed::Cli(Box::new(cli)))
    }
}

/// What a command line parsed to: a command, or the kit's `completions`
/// subcommand, which needs no data directory and is answered before the
/// runtime starts.
#[derive(Debug)]
pub(crate) enum Parsed {
    /// A command and its global flags.
    Cli(Box<Cli>),
    /// `completions <shell>`, with the matches the kit reads it from and
    /// the global flags, whose check still applies to it.
    Completions(clap::ArgMatches, GlobalArgs),
}

/// Arguments to `mcp`: none of its own; `--root` picks the data directory
/// every tool runs against. The server itself is `crate::mcp`.
#[derive(Debug, Args)]
pub(crate) struct McpArgs {}

/// What an invocation does: run one command, or serve most commands as
/// tools.
#[derive(Debug, Subcommand)]
pub(crate) enum Invocation {
    /// One command.
    #[command(flatten)]
    Run(Command),
    /// Serve most commands as MCP tools on stdin and stdout
    #[command(after_help = MCP_EXAMPLES)]
    Mcp(McpArgs),
}

/// Flags accepted before or after any subcommand (STD-01 R4).
#[derive(Debug, Args)]
pub(crate) struct GlobalArgs {
    // The data directory. Its help names the variable from the kit's
    // declaration (STD-01 R25), so no variable name is typed here.
    #[arg(
        long,
        global = true,
        value_name = "DIR",
        help = root_help(),
        help_heading = GLOBAL
    )]
    pub(crate) root: Option<PathBuf>,

    // The output format; its help is derived the same way. Its allowed values
    // are named in that help, so clap's own list is hidden.
    #[arg(
        long,
        global = true,
        value_enum,
        value_name = "FORMAT",
        hide_possible_values = true,
        help = format_help(),
        help_heading = GLOBAL
    )]
    pub(crate) format: Option<Format>,

    /// Same as --format json [default: false]
    #[arg(long, global = true, help_heading = GLOBAL)]
    pub(crate) json: bool,
}

impl GlobalArgs {
    /// The checks clap cannot express, as the surface's own usage error
    /// (exit 2, through the kit's `Sink::report` like any other failure).
    ///
    /// `conflicts_with` does not see a global flag given at a different
    /// subcommand level (`--json status --format table`), so the
    /// `--json`/`--format` conflict is checked here.
    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.json && self.format.is_some_and(|format| format != Format::Json) {
            return Err(error::usage_error(
                "--json cannot be used with a --format other than json",
            ));
        }
        Ok(())
    }

    /// The output format the flags ask for, or `None` to defer to the
    /// environment and then `auto`.
    pub(crate) fn requested_format(&self) -> Option<Format> {
        if self.json {
            Some(Format::Json)
        } else {
            self.format
        }
    }
}

/// Every command path in the CLI tree, starting with the root (`"canon"`),
/// paired with its built [`clap::Command`]. Used by help and golden tests so a
/// newly added command cannot be forgotten (STD-01 R22, R24).
#[must_use]
pub fn every_command() -> Vec<(String, clap::Command)> {
    fn collect(
        cmd: &clap::Command,
        path: &mut Vec<String>,
        out: &mut Vec<(String, clap::Command)>,
    ) {
        out.push((path.join(" "), cmd.clone()));
        for sub in cmd.get_subcommands() {
            if sub.get_name() == "help" {
                continue;
            }
            path.push(sub.get_name().to_owned());
            collect(sub, path, out);
            path.pop();
        }
    }
    let mut root = root(None);
    root.build();
    let mut out = Vec::new();
    collect(&root, &mut vec![String::from("canon")], &mut out);
    out
}

/// `--root`'s help: the variable's name comes from its declaration
/// (`canon_core::env::ROOT`), the default directory from the program's
/// name (STD-01 R25).
fn root_help() -> String {
    format!(
        "Data directory [default: ${}, else ~/.{APP}]",
        ROOT.name_for(APP)
    )
}

/// `--format`'s help: its allowed values, and its default with the variable
/// named from `canon_core::env::FORMAT`. What each value prints is in
/// `docs/usage.md`.
fn format_help() -> String {
    format!(
        "auto, table or json [default: ${}, else auto]",
        FORMAT.name_for(APP)
    )
}

/// The command tree with the kit's `completions <shell>` mounted and its
/// root help grouped by the kit, wrapped to `help_width` (`None` keeps one
/// line per command).
fn root(help_width: Option<usize>) -> clap::Command {
    let completions = completion::command()
        .mut_arg("shell", |arg| {
            arg.help("The shell to print completions for")
        })
        .after_help(COMPLETIONS_EXAMPLES);
    help::grouped(Cli::command().subcommand(completions), GROUPS, help_width)
}

/// The command tree a completion script is generated from: [`root`] without
/// `--version`, which the kit's copy of the visible tree cannot carry.
pub(crate) fn completion_root() -> clap::Command {
    root(None).disable_version_flag(true)
}

/// The format a command line that failed to parse asked for, so the usage
/// error can be reported in it (STD-01 R19). Parsing failed, so this reads
/// the raw arguments up to `--`: `--json`, `--format <value>` or
/// `--format=<value>`, the last one winning. A bare `--format` does not
/// consume `--` or another flag as its value. A value that names no format
/// asks for text; `None` defers to `CANON_FORMAT`.
pub(crate) fn raw_requested_format(args: &[OsString]) -> Option<Format> {
    let named = |value: &str| Format::parse(value).unwrap_or(Format::Auto);
    let mut requested = None;
    let mut iter = args
        .iter()
        .skip(1)
        .map(|os_arg| os_arg.to_string_lossy())
        .peekable();
    while let Some(arg) = iter.next() {
        match arg.as_ref() {
            "--" => break,
            "--json" => requested = Some(Format::Json),
            "--format" => {
                let value = iter.next_if(|next| !is_flag(next));
                requested = Some(value.map_or(Format::Auto, |value| named(&value)));
            }
            other => {
                if let Some(value) = other.strip_prefix("--format=") {
                    requested = Some(named(value));
                }
            }
        }
    }
    requested
}

/// Whether `token` looks like `--` or a flag (`-x`, `--json`) rather than a
/// value for `--format`.
fn is_flag(token: &str) -> bool {
    token.starts_with('-') && token.len() > 1
}
