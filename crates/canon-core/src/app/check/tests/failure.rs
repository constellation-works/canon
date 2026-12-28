//! The words an ordinary check gives a script stopped at its deadline or by
//! an interrupt; `crates/canon/tests/check.rs` covers the other endings.
//! STD-04 R23: the binary reaches the deadline only after ten minutes of waiting.

use std::path::PathBuf;

use crate::app::check::{Outcome, ScriptFailure};
use crate::script::Ended;

#[test]
fn a_stopped_script_cannot_run_and_its_output_is_not_added() {
    for (ended, expected) in [
        (Ended::TimedOut, "ran past 600 s and was stopped"),
        (Ended::Interrupted, "interrupted"),
    ] {
        let outcome = Outcome::Checked {
            root: PathBuf::from("."),
            path: "docs/standards".to_owned(),
            ended,
            lines: vec!["canon check: FAIL: printed before it stopped".to_owned()],
            truncated: false,
            incomplete: false,
            unswept: false,
            canon: None,
            standards: Vec::new(),
            unreachable: None,
            base: None,
            declaration: Vec::new(),
        };
        assert_eq!(
            outcome.failure(),
            Some(ScriptFailure::CannotRun {
                why: expected.to_owned()
            })
        );
    }
}
