//! Error and usage-error rendering through the kit's sink.

use canon_core::{Env, Error};
use cw_cli::{Format, Mode, Probe, Sink};
use std::io::Write;
use std::process::ExitCode;

use super::terminal::{decide, sink};
use crate::error;

/// Report a failure that is not a command's outcome (a usage error the
/// surface raises itself, the MCP server's own) and return its exit code.
pub(crate) fn fail(sink: &mut Sink, err: &Error) -> ExitCode {
    report(sink, err)
}

/// Report `err` on stderr, with its fix where this surface knows one: one
/// `error:` line and a `hint:` line, or one JSON object in JSON mode
/// (STD-01 R19, R21).
pub(super) fn report<O: Write, E: Write>(sink: &mut Sink<O, E>, err: &Error) -> ExitCode {
    report_for(sink, err, None)
}

/// [`report`] for a failure of `command`, whose fix may name its flags.
pub(super) fn report_for<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    err: &Error,
    command: Option<&str>,
) -> ExitCode {
    sink.report(err, error::hint(err, command)).into()
}

/// Handle an argument-parsing outcome that is not a parsed command line:
/// `--help` and `--version` (stdout, exit 0) or a usage error (stderr, exit
/// 2). `requested` is the format the raw arguments asked for, since they
/// did not parse.
pub(crate) fn finish_parse_error(
    err: &clap::Error,
    env: &Env,
    probe: Probe,
    requested: Option<Format>,
) -> ExitCode {
    let rendered = err.render().to_string();

    if !err.use_stderr() {
        // Help and version are text in every mode.
        let mut sink = sink(decide(env, probe, Some(Format::Table)));
        let written = sink
            .emit_text(rendered.as_str(), ToOwned::to_owned)
            .and_then(|()| sink.finish());

        return match written {
            Ok(()) => ExitCode::SUCCESS,
            Err(write_err) => report(&mut sink, &error::output_error(write_err)),
        };
    }

    let mut sink = sink(decide(env, probe, requested));

    let (first, tail) = rendered.split_once('\n').unwrap_or((&rendered, ""));
    let Some(message) = first.strip_prefix("error: ") else {
        // A help-only parse failure (missing argument or subcommand) still
        // reports a usage error through the sink; in text mode, clap's help
        // follows the error line.
        let message = help_only_usage_message(err, &rendered, first);
        let exit = report(&mut sink, &error::usage_error(&message));
        if sink.terminal().mode() != Mode::Json {
            sink.notice_lines(rendered.lines());
        }
        return exit;
    };

    if sink.terminal().mode() == Mode::Json {
        // One JSON object: the lines that name the argument join the
        // message, and clap's usage and tip are its hint.
        let (named, rest) = json_usage(message, tail);
        let err = error::usage_error(&named);
        let hint = (!rest.is_empty()).then_some(rest.as_str());
        return sink.report(&err, hint).into();
    }

    let exit = report(&mut sink, &error::usage_error(message));

    // As text, clap's usage and tip follow the error line unchanged.
    if !tail.is_empty() {
        sink.notice_lines(tail.lines());
    }

    exit
}

/// A clap usage error as one JSON object's message and hint. The lines
/// right after clap's error line, before the first blank one, name the
/// argument (`  <ID>`) and join the message; the rest (a tip, the usage
/// line, the pointer to `--help`) is the hint, one line each.
fn json_usage(first_line: &str, tail: &str) -> (String, String) {
    let mut lines = tail.lines();
    let named: Vec<&str> = lines
        .by_ref()
        .take_while(|line| !line.trim().is_empty())
        .map(str::trim)
        .collect();
    let message = if named.is_empty() {
        first_line.trim().to_owned()
    } else {
        format!("{} {}", first_line.trim(), named.join(", "))
    };
    let rest = lines
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (message, rest)
}

/// The usage-error message for a clap parse failure rendered without an
/// `error:` prefix (help-only output from `arg_required_else_help`).
fn help_only_usage_message(err: &clap::Error, rendered: &str, first: &str) -> String {
    if err.kind() != clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        return first.to_owned();
    }
    let Some(usage) = rendered
        .lines()
        .find_map(|line| line.strip_prefix("Usage: "))
        .map(str::trim)
        .filter(|usage| !usage.is_empty())
    else {
        return "missing required argument or subcommand; run with '--help'".to_owned();
    };
    if let Some(command) = usage.strip_suffix(" <COMMAND>") {
        let command = command.strip_suffix(" [OPTIONS]").unwrap_or(command).trim();
        return format!(
            "'{command}' requires a subcommand; run '{command} --help' for available commands"
        );
    }
    format!("missing required argument; usage: {usage}")
}
