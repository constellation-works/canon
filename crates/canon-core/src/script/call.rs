//! A fixed-argv JSON call to a configured program: an inbox backend or
//! scribe. The program gets one request on stdin and answers with one JSON
//! document on stdout. It runs under the kit's supervisor in its own process
//! group, with no shell, a deadline, capped output and only the allowed
//! variables of the captured environment (STD-03, STD-05).

use canon_store::Store;
use cw_supervise::env::Allow;
use cw_supervise::{Cap, Captured, End, Run};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::process::Command;
use std::time::Duration;

use crate::redact::Redactor;

/// The variables every call gets, beside the ones its caller allows: the
/// program is found on `PATH`, and `HOME` holds its own configuration.
pub(crate) const CALL_VARS: [&str; 2] = ["PATH", "HOME"];

/// The most bytes of a call's stdout kept. A longer answer is refused: a
/// cut JSON document is not an answer.
pub(crate) const ANSWER_CAP: usize = 16 << 20;

/// The most bytes of a call's stderr kept by the supervisor (64 KiB).
const STDERR_CAP: usize = 64 << 10;

/// The most characters of redacted stderr shown inline in an error message
/// before shortening for display.
const ONWARD_CHAR_CAP: usize = 256;

/// The most characters of a persistence failure reason included inline.
const SAVE_REASON_CHAR_CAP: usize = 256;

/// Which configured program produced a captured diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiagnosticSource {
    /// A configured `[inbox]` command backend.
    InboxBackend,
    /// A configured local Scribe CLI invocation.
    Scribe,
}

impl DiagnosticSource {
    /// Every configured program source that can persist truncated stderr, for
    /// the redaction inventory test (STD-05 R13).
    #[cfg(test)]
    pub(crate) const ALL: [Self; 2] = [Self::InboxBackend, Self::Scribe];

    /// Stable lowercase filename and header tag for this source.
    pub(crate) const fn tag(self) -> &'static str {
        match self {
            Self::InboxBackend => "inbox-backend",
            Self::Scribe => "scribe",
        }
    }
}

/// How a call's truncated stderr is redacted, and where it is persisted
/// (STD-03 R15; STD-05 R8, R13–R14).
#[derive(Clone, Debug)]
pub(crate) struct Diagnostics {
    source: DiagnosticSource,
    /// `None` for a command that only reads, which saves nothing
    /// (STD-01 R31).
    store: Option<Store>,
    redactor: Redactor,
}

impl Diagnostics {
    /// Redact diagnostics with `redactor` and store truncated captures in
    /// `store` under `source`.
    #[must_use]
    pub(crate) fn new(source: DiagnosticSource, store: Store, redactor: Redactor) -> Self {
        Self {
            source,
            store: Some(store),
            redactor,
        }
    }

    /// Redact diagnostics with `redactor` and save none, for a command that
    /// only reads and so writes nothing, on failure too (STD-01 R31).
    #[must_use]
    pub(crate) fn unsaved(source: DiagnosticSource, redactor: Redactor) -> Self {
        Self {
            source,
            store: None,
            redactor,
        }
    }
}

/// One program, its fixed arguments, its deadline, the variables it gets, and
/// how its truncated stderr diagnostics are redacted and stored.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    program: String,
    args: Vec<OsString>,
    deadline: Duration,
    vars: Vec<(OsString, OsString)>,
    diagnostics: Diagnostics,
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
        diagnostics: Diagnostics,
    ) -> Option<Self> {
        let mut argv = argv.into_iter();
        let program = argv.next()?;
        Some(Self {
            program,
            args: argv.map(OsString::from).collect(),
            deadline,
            vars,
            diagnostics,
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
                let outcome_label = match status.code() {
                    Some(code) => format!("exited with status {code}"),
                    None => String::from("exited with a signal"),
                };
                let stderr = format_stderr(
                    &outcome.stderr,
                    self.program(),
                    &outcome_label,
                    &self.diagnostics,
                );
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
        /// The bounded diagnostic from its stderr, marked when truncated with
        /// its recovery location or why none was saved.
        stderr: String,
    },
    /// A signal ended it, so it may have done its work before the reply was lost.
    #[error("exited with a signal{}", tail(stderr))]
    Signaled {
        /// The bounded diagnostic from its stderr, marked when truncated with
        /// its recovery location or why none was saved.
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

/// How captured stderr was cut or left incomplete.
#[derive(Clone, Copy)]
struct Truncation {
    onward_shortened: bool,
    capture_overflow: bool,
    capture_incomplete: bool,
}

impl Truncation {
    fn any(self) -> bool {
        self.onward_shortened || self.capture_overflow || self.capture_incomplete
    }

    /// Describe why the inline diagnostic is not the complete stderr output,
    /// distinguishing supervisor capture overflow from onward shortening.
    fn omission_label(self) -> &'static str {
        match (
            self.capture_overflow,
            self.capture_incomplete,
            self.onward_shortened,
        ) {
            (false, false, true) => "stderr shortened for display",
            (true, false, true) => {
                "stderr exceeded 64 KiB capture cap and was shortened for display"
            }
            (true, false, false) => "stderr exceeded 64 KiB capture cap",
            (false, true, true) => "stderr capture incomplete and shortened for display",
            (false, true, false) => "stderr capture incomplete",
            (true, true, true) => {
                "stderr exceeded 64 KiB capture cap, capture incomplete, and shortened for display"
            }
            (true, true, false) => "stderr exceeded 64 KiB capture cap and capture incomplete",
            (false, false, false) => "",
        }
    }
}

/// `": <stderr>"`, or nothing for an empty one.
fn tail(stderr: &str) -> String {
    if stderr.is_empty() {
        String::new()
    } else {
        format!(": {stderr}")
    }
}

/// Redact `captured` stderr, shorten it for onward errors when needed, and,
/// on any truncation or incomplete capture, persist the full redacted capture
/// to private durable storage, or say that none was saved because the command
/// only reads (STD-01 R31; STD-03 R15; STD-05 R8, R13–R14).
fn format_stderr(
    captured: &Captured,
    program: &str,
    outcome_label: &str,
    diagnostics: &Diagnostics,
) -> String {
    let decoded = String::from_utf8_lossy(&captured.bytes);
    let redacted = diagnostics.redactor.text(&decoded);
    let mut non_empty = redacted
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = non_empty.next();
    let has_more_lines = non_empty.next().is_some();
    let (preview, line_shortened) = match first {
        None => (String::new(), false),
        Some(line) => bounded_line(line, ONWARD_CHAR_CAP),
    };
    let flags = Truncation {
        onward_shortened: has_more_lines || line_shortened,
        capture_overflow: captured.truncated,
        capture_incomplete: !captured.complete,
    };
    if !flags.any() {
        return preview;
    }

    let recovery = match &diagnostics.store {
        Some(store) => persist(
            captured,
            program,
            outcome_label,
            diagnostics,
            store,
            flags,
            &redacted,
        ),
        None => String::from("the rest was not saved because this command only reads"),
    };
    let marker = format!("[{}; {recovery}]", flags.omission_label());
    if preview.is_empty() {
        marker
    } else {
        format!("{preview} {marker}")
    }
}

/// Save the redacted capture in `store`, and say where it went or why it
/// could not be saved.
fn persist(
    captured: &Captured,
    program: &str,
    outcome_label: &str,
    diagnostics: &Diagnostics,
    store: &Store,
    flags: Truncation,
    redacted: &str,
) -> String {
    let document = build_durable_document(
        diagnostics,
        program,
        outcome_label,
        captured.bytes.len(),
        flags,
        redacted,
    );
    let saved = store.save_diagnostic(diagnostics.source.tag(), document.as_bytes());
    match saved {
        Ok(saved) if saved.cleanup.is_empty() => saved_notice(&saved.path, flags),
        Ok(saved) => {
            let problems = diagnostics.redactor.text(&saved.cleanup.join("; "));
            let problems = single_line_bounded(&problems, SAVE_REASON_CHAR_CAP);
            format!(
                "{}; retention: {problems}",
                saved_notice(&saved.path, flags)
            )
        }
        Err(err) => {
            let redacted_reason = diagnostics.redactor.text(&err.to_string());
            let reason = single_line_bounded(&redacted_reason, SAVE_REASON_CHAR_CAP);
            unsaved_notice(&reason, flags)
        }
    }
}

/// Shorten `line` to at most `max_chars` characters; a cut line ends in `…`,
/// which counts toward the limit.
fn bounded_line(line: &str, max_chars: usize) -> (String, bool) {
    if line.chars().nth(max_chars).is_none() {
        return (line.to_owned(), false);
    }
    let head: String = line.chars().take(max_chars.saturating_sub(1)).collect();
    (format!("{head}…"), true)
}

/// Collapse whitespace/newlines into spaces and bound to `max_chars`.
fn single_line_bounded(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    bounded_line(&collapsed, max_chars).0
}

/// Build the durable diagnostic file payload with explicit capture metadata
/// followed by the entire redacted captured stderr.
fn build_durable_document(
    diagnostics: &Diagnostics,
    program: &str,
    outcome_label: &str,
    captured_bytes: usize,
    flags: Truncation,
    redacted_stderr: &str,
) -> String {
    let safe_program = diagnostics.redactor.text(program);
    let mut doc = String::with_capacity(redacted_stderr.len() + 256);
    let _infallible = writeln!(doc, "source: {}", diagnostics.source.tag());
    let _infallible = writeln!(doc, "program: {safe_program}");
    let _infallible = writeln!(doc, "outcome: {outcome_label}");
    let _infallible = writeln!(doc, "captured_bytes: {captured_bytes}");
    let _infallible = writeln!(doc, "capture_cap_bytes: {STDERR_CAP}");
    let _infallible = writeln!(doc, "capture_overflow: {}", flags.capture_overflow);
    let _infallible = writeln!(doc, "capture_complete: {}", !flags.capture_incomplete);
    if flags.capture_overflow {
        let _infallible = writeln!(
            doc,
            "note: stderr exceeded the {STDERR_CAP}-byte capture cap; bytes beyond the cap were discarded and are not saved here"
        );
    }
    if flags.capture_incomplete {
        let _infallible = writeln!(
            doc,
            "note: stderr capture ended before EOF; later output was not captured"
        );
    }
    doc.push('\n');
    doc.push_str(redacted_stderr);
    doc
}

/// Describe where the captured stderr was saved without implying bytes beyond
/// the capture cap were retained.
fn saved_notice(path: &std::path::Path, flags: Truncation) -> String {
    match (flags.capture_overflow, flags.capture_incomplete) {
        (true, true) => format!(
            "captured prefix (up to 64 KiB) saved to {}; bytes beyond cap or after EOF timeout were not captured",
            path.display()
        ),
        (true, false) => format!(
            "captured 64 KiB prefix saved to {}; bytes beyond cap were discarded",
            path.display()
        ),
        (false, true) => format!(
            "partial captured stderr saved to {}; later output was not captured",
            path.display()
        ),
        (false, false) => format!("full captured stderr saved to {}", path.display()),
    }
}

/// Describe that saving the captured stderr failed without claiming a saved copy.
fn unsaved_notice(reason: &str, flags: Truncation) -> String {
    match (flags.capture_overflow, flags.capture_incomplete) {
        (true, true) => format!(
            "failed to save captured prefix ({reason}); bytes beyond cap or after EOF timeout were not captured"
        ),
        (true, false) => format!(
            "failed to save captured 64 KiB prefix ({reason}); bytes beyond cap were discarded"
        ),
        (false, true) => format!(
            "failed to save partial captured stderr ({reason}); later output was not captured"
        ),
        (false, false) => format!("failed to save captured stderr ({reason})"),
    }
}

/// The supervisor's failure as one line.
fn detail(err: &cw_supervise::Error) -> String {
    match err {
        cw_supervise::Error::Spawn { source, .. } => source.to_string(),
        cw_supervise::Error::Unsupported => err.to_string(),
    }
}
