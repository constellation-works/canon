//! `exemplars.md`: one pointer line per example, `- Rn — <pointer>`,
//! replacing a `None yet.` placeholder.

use super::{continued, splice, trim_back};

/// Add the pointer `exemplar` for rule `number` at the end of the file,
/// in place of a closing `None yet.` or `None.`.
pub(in crate::app::amend) fn write(lines: &mut Vec<String>, number: u32, exemplar: &str) {
    let at = trim_back(lines, lines.len());
    let new = continued(&format!("- R{number} — {exemplar}"));
    let placeholder = at > 0
        && lines
            .get(at - 1)
            .is_some_and(|line| matches!(line.trim(), "None yet." | "None."));
    if placeholder {
        splice(lines, at - 1..at, new);
    } else {
        splice(lines, at..at, new);
    }
}
