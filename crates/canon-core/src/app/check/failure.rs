//! What a failed run of `check.sh` says about itself: the one reading of its
//! first failure and of how it ended, shared by the ordinary outcome's
//! [`Outcome::failure`](super::Outcome::failure) and `report.rs`. Each mode
//! adds its own fallback; none is chosen here.

use super::ScriptFailure;
use crate::script::{DEADLINE, Ended};

/// How an ordinary `check` reads a script that `ended` after printing
/// `lines`: exit 1 is a failure with the first one printed, if any, and any
/// ending but exit 0 or 1 is a script that could not run.
pub(super) fn ordinary(ended: Ended, lines: &[String]) -> Option<ScriptFailure> {
    match ended {
        Ended::Exited(0) => None,
        Ended::Exited(1) => Some(ScriptFailure::Failed {
            detail: first_failure(lines),
        }),
        Ended::Exited(_) | Ended::Signaled | Ended::TimedOut | Ended::Interrupted => {
            Some(ScriptFailure::CannotRun { why: ending(ended) })
        }
    }
}

/// The first failure the script printed, without its prefix, or its first
/// line that is not blank; `None` when it printed neither.
pub(super) fn first_failure(lines: &[String]) -> Option<String> {
    lines
        .iter()
        .find_map(|line| line.split_once("FAIL: ").map(|(_, rest)| rest.to_owned()))
        .or_else(|| first_line(lines).map(ToOwned::to_owned))
}

/// The first line that is not blank.
pub(super) fn first_line(lines: &[String]) -> Option<&str> {
    lines
        .iter()
        .map(String::as_str)
        .find(|line| !line.trim().is_empty())
}

/// How the script ended, in words.
pub(super) fn ending(ended: Ended) -> String {
    match ended {
        Ended::Exited(code) => format!("exit {code}"),
        Ended::Signaled => "ended by a signal".to_owned(),
        Ended::TimedOut => format!("ran past {} s and was stopped", DEADLINE.as_secs()),
        Ended::Interrupted => "interrupted".to_owned(),
    }
}
