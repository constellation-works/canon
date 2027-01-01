//! Captures the environment and arguments and runs the CLI; imports the CLI and core crates.
//!
//! Core captures environment variables (STD-02 R7) so this crate does not
//! read them; `clippy.toml` enforces that boundary and the one argument read here.
#![expect(
    clippy::disallowed_methods,
    reason = "main is the one read of the arguments: std::env::args_os()"
)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let env = canon_core::capture_env();
    let args: Vec<_> = std::env::args_os().collect();
    canon::run(&args, &env)
}
