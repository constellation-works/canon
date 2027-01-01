//! Captures the environment and arguments and runs the CLI; imports the CLI and core crates.
//!
//! Core captures environment variables (STD-02 R7) so this crate does not
//! read them. `clippy.toml` disallows argument reads, but the entry-point module
//! is exempted from that lint. `main` currently reads arguments once with
//! `args_os()`.
#![expect(
    clippy::disallowed_methods,
    reason = "the entry point reads process arguments and passes them down"
)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let env = canon_core::capture_env();
    let args: Vec<_> = std::env::args_os().collect();
    canon::run(&args, &env)
}
