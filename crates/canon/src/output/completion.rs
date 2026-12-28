//! `canon completions` output: the kit's shell script, written verbatim to stdout.

use canon_core::Env;
use clap::ArgMatches;
use cw_cli::{Probe, completion};
use std::process::ExitCode;

use super::common::error::fail;
use super::common::terminal::{decide, sink};
use crate::error;

/// Write the completion script for the shell `matches` names, generated from
/// `command`. It needs no data directory, so it runs before the runtime
/// starts; the script ignores the output format.
pub(crate) fn completions(
    matches: &ArgMatches,
    command: &clap::Command,
    env: &Env,
    probe: Probe,
) -> ExitCode {
    let mut sink = sink(decide(env, probe, None));
    if !completion::handle(matches, command, &mut sink) {
        return fail(
            &mut sink,
            &error::usage_error("no completion script for this shell"),
        );
    }
    match sink.finish() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => fail(&mut sink, &error::output_error(err)),
    }
}
