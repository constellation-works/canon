//! A fixed-argv JSON call to a configured program: an inbox backend or
//! scribe. The program gets one request on stdin and answers with one JSON
//! document on stdout. It runs under the kit's supervisor in its own process
//! group, with no shell, a deadline, capped output and only the allowed
//! variables of the captured environment (STD-03, STD-05).

use cw_supervise::env::Allow;
use cw_supervise::{Cap, End, Run};
use std::ffi::OsString;
use std::process::Command;
use std::time::Duration;

/// The variables every call gets, beside the ones its caller allows: the
/// program is found on `PATH`, and `HOME` holds its own configuration.
pub(crate) const CALL_VARS: [&str; 2] = ["PATH", "HOME"];

/// The most bytes of a call's stdout kept. A longer answer is refused: a
/// cut JSON document is not an answer.
pub(crate) const ANSWER_CAP: usize = 16 << 20;

/// The most bytes of a call's stderr kept, for the failure's one line.
const STDERR_CAP: usize = 64 << 10;

/// One program, its fixed arguments, its deadline and the variables it
/// gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Call {
    program: String,
    args: Vec<OsString>,
    deadline: Duration,
    vars: Vec<(OsString, OsString)>,
}

impl Call {
    /// `argv` (the program, then its fixed arguments), stopped after
    /// `deadline`, with `vars` as its whole environment: the caller passes
    /// [`CALL_VARS`] and the names it allows, never more. `None` for an
    /// empty `argv`.
    #[must_use]
    pub fn new(
        argv: Vec<String>,
        deadline: Duration,
        vars: Vec<(OsString, OsString)>,
    ) -> Option<Self> {
        let mut argv = argv.into_iter();
        let program = argv.next()?;
        Some(Self {
            program,
            args: argv.map(OsString::from).collect(),
            deadline,
            vars,
        })
    }

    /// The call with `arg` after its fixed arguments: a path passes as it
    /// is, not as text.
    #[must_use]
    pub fn with_arg(mut self, arg: OsString) -> Self {
        self.args.push(arg);
        self
    }

    /// The program, as configured.
    #[must_use]
    pub fn program(&self) -> &str {
        &self.program
    }

    /// Run the program with `extra` after its fixed arguments and `input`
    /// on stdin, and return its stdout.
    ///
    /// # Errors
    ///
    /// [`CallError`] when it could not start, ran past its deadline, was
    /// interrupted, exited other than 0, or answered past [`ANSWER_CAP`].
    pub fn run(&self, extra: &[String], input: &[u8]) -> Result<Vec<u8>, CallError> {
        let program = self.program().to_owned();
        let failed = |why: Why| CallError {
            program: program.clone(),
            why,
        };
        let mut command = Command::new(self.program());
        command.args(&self.args).args(extra);
        let names: Vec<&str> = self
            .vars
            .iter()
            .filter_map(|(name, _)| name.to_str())
            .collect();
        Allow::names(names).apply_from(&mut command, self.vars.iter().cloned());
        let outcome = Run::new(command, self.deadline)
            .stdin(input.to_vec())
            .stdout(Cap::kill(ANSWER_CAP))
            .stderr(Cap::truncate(STDERR_CAP))
            .run()
            .map_err(|err| failed(Why::Start(detail(&err))))?;
        match outcome.end {
            End::Exited(status) if status.success() => Ok(outcome.stdout.bytes),
            End::Exited(status) => {
                let stderr = first_line(&outcome.stderr.bytes);
                match status.code() {
                    Some(code) => Err(failed(Why::Exited {
                        status: format!("status {code}"),
                        stderr,
                    })),
                    None => Err(failed(Why::Signaled { stderr })),
                }
            }
            End::TimedOut => Err(failed(Why::TimedOut(self.deadline.as_secs()))),
            End::OutputLimit => Err(failed(Why::TooLong)),
            End::Interrupted(signal) => Err(failed(Why::Interrupted(signal.name()))),
        }
    }
}

/// Why a call gave no answer, naming the program.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{program}: {why}")]
pub struct CallError {
    /// The program, as configured.
    pub program: String,
    /// What went wrong.
    pub why: Why,
}

impl CallError {
    /// Whether it ran past its deadline.
    #[must_use]
    pub fn timed_out(&self) -> bool {
        matches!(self.why, Why::TimedOut(_))
    }

    /// Whether the program may have run to the end of its work and the reply
    /// was lost or unreadable: a deadline stop, an answer cut or interrupted,
    /// or one that is not the JSON owed. A program that could not start, or
    /// exited with an explicit non-zero status, failed outright; a signal
    /// may have arrived after its side effect (STD-03 R31).
    #[must_use]
    pub fn reply_lost(&self) -> bool {
        matches!(
            self.why,
            Why::TimedOut(_)
                | Why::TooLong
                | Why::Interrupted(_)
                | Why::Malformed(_)
                | Why::Signaled { .. }
        )
    }
}

/// What went wrong with a call.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Why {
    /// It could not be started.
    #[error("could not start: {0}")]
    Start(String),
    /// It exited with a non-zero status.
    #[error("exited with {status}{}", tail(stderr))]
    Exited {
        /// The non-zero exit status.
        status: String,
        /// The first line of its stderr.
        stderr: String,
    },
    /// A signal ended it, so it may have done its work before the reply was lost.
    #[error("exited with a signal{}", tail(stderr))]
    Signaled {
        /// The first line of its stderr.
        stderr: String,
    },
    /// It ran past its deadline, in seconds.
    #[error("ran past its {0}s deadline and was stopped")]
    TimedOut(u64),
    /// It answered past [`ANSWER_CAP`].
    #[error("answered more than {ANSWER_CAP} bytes and was stopped")]
    TooLong,
    /// This process received a stop signal while it ran.
    #[error("interrupted by {0}")]
    Interrupted(&'static str),
    /// It answered with something other than the JSON it owes.
    #[error("answered with malformed JSON: {0}")]
    Malformed(String),
}

/// `": <stderr>"`, or nothing for an empty one.
fn tail(stderr: &str) -> String {
    if stderr.is_empty() {
        String::new()
    } else {
        format!(": {stderr}")
    }
}

/// The first non-empty line of `bytes`, trimmed.
fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// The supervisor's failure as one line.
fn detail(err: &cw_supervise::Error) -> String {
    match err {
        cw_supervise::Error::Spawn { source, .. } => source.to_string(),
        cw_supervise::Error::Unsupported => err.to_string(),
    }
}
