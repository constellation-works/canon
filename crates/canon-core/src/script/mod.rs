//! Runs check.sh and configured programs under the kit's supervisor; imports redact.
//!
//! The one module that runs a child other than `git`: an adopter's
//! `check.sh` (design §5.3), and [`Call`], a configured program spoken to
//! in JSON (an inbox backend or scribe, design §7 and §12.2). The
//! script is `<path>/check.sh` in the adopter's working tree, expected to be
//! the copy a sync generated; the launcher does not verify that, it only
//! refuses a path that leaves the root or crosses a link. The file is run as
//! `sh ./<path>/check.sh` from the adopter's root, in its own process group,
//! with a deadline, its stdout and stderr captured separately at 1 MiB per
//! pipe (at most 2 MiB transiently) and bounded to one 1 MiB combined output
//! and display cap, and an
//! environment of only the variables composition hands in (STD-05).
//! Whatever outlives the script in its group is swept. That containment
//! bounds the child; it does not authenticate the script, whose integrity
//! checks run inside it — only run a checkout whose `check.sh` you trust.

mod call;

use cw_base::Kind;
use cw_supervise::env::Allow;
use cw_supervise::{Cap, End, Run};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

pub(crate) use call::{CALL_VARS, Call, DiagnosticSource, Diagnostics};
pub use call::{CallError, Why};

/// How long a check may run before its group is stopped.
pub const DEADLINE: Duration = Duration::from_secs(600);

/// The most bytes of a check's combined stdout and stderr kept and displayed;
/// each pipe is captured up to this cap under `cw-supervise` (at most twice
/// this transiently during capture), and anything past this combined bound is
/// trimmed and marked truncated before counting, display or baseline writes.
pub(crate) const OUTPUT_CAP: usize = 1 << 20;

/// Minimum bytes of stderr kept in the combined display when total output
/// exceeds [`OUTPUT_CAP`], trimming stdout instead so early stderr diagnostics
/// stay visible.
const STDERR_DISPLAY_RESERVE: usize = 64 << 10;

/// The variables a check gets from the captured environment, and nothing
/// else (STD-05): `sh` and the tools a check calls are found on `PATH`,
/// and the locale and temporary directory are the operator's. No terminal
/// variable: the output is captured, never a terminal.
pub(crate) const VARS: [&str; 5] = ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"];

/// The name of the script under the vendored directory.
const SCRIPT: &str = "check.sh";

/// How a check ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It exited with this code.
    Exited(i32),
    /// A signal ended it.
    Signaled,
    /// It ran past [`DEADLINE`].
    TimedOut,
    /// The command was interrupted while it ran.
    Interrupted,
}

impl Ended {
    /// The exit code, when it exited on its own.
    #[must_use]
    pub fn code(self) -> Option<i32> {
        match self {
            Self::Exited(code) => Some(code),
            Self::Signaled | Self::TimedOut | Self::Interrupted => None,
        }
    }
}

/// What a check printed and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ran {
    /// How it ended.
    pub ended: Ended,
    /// Its stdout lines followed by its stderr lines, within [`OUTPUT_CAP`].
    /// Streams are captured separately, so this is not the interleaving the
    /// child wrote.
    pub lines: Vec<String>,
    /// Leading entries of `lines` that came from stdout; the rest came from
    /// stderr.
    stdout_len: usize,
    /// Total output exceeded [`OUTPUT_CAP`], or either pipe was cut at it.
    pub truncated: bool,
    /// Its output may be missing a tail: something still held a pipe
    /// when it ended.
    pub incomplete: bool,
    /// Something it started may have outlived it: its group was not swept.
    pub unswept: bool,
}

impl Ran {
    /// The lines printed on stdout, the only stream findings are read from.
    #[must_use]
    pub(crate) fn stdout_lines(&self) -> &[String] {
        self.lines.get(..self.stdout_len).unwrap_or(&self.lines)
    }
}

/// An adopter's `check.sh`, beneath a root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Script {
    root: PathBuf,
    vars: Vec<(OsString, OsString)>,
}

impl Script {
    /// The script of the adopter at `root`, run with those of `vars` that
    /// [`VARS`] names in its environment (`sh` is found on their `PATH`).
    #[must_use]
    pub fn new(root: PathBuf, vars: Vec<(OsString, OsString)>) -> Self {
        Self { root, vars }
    }

    /// Run `./<path>/check.sh`, `path` relative to the root, from the root;
    /// the `./` keeps a path that starts with `-` from reading as an option.
    /// `inspect_stderr` reads all captured stderr before display trimming so
    /// diagnostic markers survive a cut stdout.
    ///
    /// # Errors
    ///
    /// [`Error::Unavailable`] when `sh` could not be started.
    pub fn run<M>(
        &self,
        path: &str,
        inspect_stderr: impl FnOnce(&str) -> M,
    ) -> Result<(Ran, M), Error> {
        let mut command = Command::new("sh");
        command
            .arg(format!("./{path}/{SCRIPT}"))
            .current_dir(&self.root);
        Allow::names(VARS).apply_from(&mut command, self.vars.iter().cloned());
        let outcome = Run::new(command, DEADLINE)
            .stdout(Cap::truncate(OUTPUT_CAP))
            .stderr(Cap::truncate(OUTPUT_CAP))
            .run()
            .map_err(|err| Error::Unavailable {
                detail: detail(&err),
            })?;
        let ended = match outcome.end {
            End::Exited(status) => status.code().map_or(Ended::Signaled, Ended::Exited),
            End::TimedOut | End::OutputLimit => Ended::TimedOut,
            End::Interrupted(_) => Ended::Interrupted,
        };
        let markers = {
            let full_stderr = String::from_utf8_lossy(&outcome.stderr.bytes);
            inspect_stderr(&full_stderr)
        };
        let stdout_bytes = outcome.stdout.bytes.len();
        let stderr_bytes = outcome.stderr.bytes.len();
        let mut truncated = outcome.stdout.truncated
            || outcome.stderr.truncated
            || stdout_bytes.saturating_add(stderr_bytes) > OUTPUT_CAP;
        let stderr_budget = if stdout_bytes.saturating_add(stderr_bytes) <= OUTPUT_CAP {
            stderr_bytes
        } else {
            stderr_bytes.min(STDERR_DISPLAY_RESERVE.max(OUTPUT_CAP.saturating_sub(stdout_bytes)))
        };
        let stderr_keep = floor_utf8_cut(&outcome.stderr.bytes, stderr_budget);
        let mut stdout_keep = floor_utf8_cut(
            &outcome.stdout.bytes,
            stdout_bytes.min(OUTPUT_CAP.saturating_sub(stderr_keep)),
        );
        if stdout_keep > 0
            && stderr_keep > 0
            && stdout_keep.saturating_add(stderr_keep).saturating_add(1) > OUTPUT_CAP
            && outcome
                .stdout
                .bytes
                .get(..stdout_keep)
                .is_some_and(|slice| !slice.ends_with(b"\n"))
        {
            stdout_keep = floor_utf8_cut(&outcome.stdout.bytes, stdout_keep.saturating_sub(1));
        }
        truncated |= stdout_keep < stdout_bytes || stderr_keep < stderr_bytes;
        let stdout_slice = outcome
            .stdout
            .bytes
            .get(..stdout_keep)
            .unwrap_or(&outcome.stdout.bytes);
        let mut lines: Vec<String> = String::from_utf8_lossy(stdout_slice)
            .lines()
            .map(ToOwned::to_owned)
            .collect();
        let stdout_len = lines.len();
        let stderr_slice = outcome
            .stderr
            .bytes
            .get(..stderr_keep)
            .unwrap_or(&outcome.stderr.bytes);
        lines.extend(
            String::from_utf8_lossy(stderr_slice)
                .lines()
                .map(ToOwned::to_owned),
        );
        Ok((
            Ran {
                ended,
                lines,
                stdout_len,
                truncated,
                incomplete: !outcome.stdout.complete || !outcome.stderr.complete,
                unswept: !outcome.swept,
            },
            markers,
        ))
    }
}

/// Why a check could not be run at all.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// `sh` could not be started.
    #[error("sh could not be started: {detail}")]
    Unavailable {
        /// Why the supervisor could not start it.
        detail: String,
    },
}

impl Error {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unavailable { .. } => "check_cannot_run",
        }
    }

    /// How this failure is classified: a check that cannot run exits 2.
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Unavailable { .. } => Kind::Usage,
        }
    }
}

/// The script module's one translator into the workspace's error type
/// (STD-02 R12).
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        Self::new(err.kind(), err.code(), err)
    }
}

/// Step back past a partial trailing UTF-8 sequence at `limit` so trimming
/// does not split a multibyte character into a 3-byte replacement character.
fn floor_utf8_cut(bytes: &[u8], limit: usize) -> usize {
    let mut cut = limit.min(bytes.len());
    if cut == bytes.len() {
        return cut;
    }
    let mut back = 0usize;
    while cut > 0
        && back < 3
        && bytes
            .get(cut)
            .copied()
            .is_some_and(|byte| (byte & 0b1100_0000) == 0b1000_0000)
    {
        cut -= 1;
        back += 1;
    }
    cut
}

/// The supervisor's failure as one line.
fn detail(err: &cw_supervise::Error) -> String {
    match err {
        cw_supervise::Error::Spawn { source, .. } => source.to_string(),
        cw_supervise::Error::Unsupported => err.to_string(),
    }
}

#[cfg(test)]
mod tests;
