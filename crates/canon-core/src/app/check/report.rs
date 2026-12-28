//! `check --by-rule`: stamp and read the repository's `canon.baseline`, run the
//! generated `check.sh` as `check` runs it, read the finding lines it printed,
//! refuse with `concurrent_edit` when the file differs from its stamp after the
//! scripts run, and count them per rule. It writes nothing. A file absent at
//! both the stamp and the comparison is not seen, even if it existed between.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::run::execute;
use super::{ByRule, Error, FINDINGS, Finding, Outcome, Refusal, rule};
use crate::app::resolve::RuleSets;
use crate::composition::Ctx;
use crate::format::baseline::{self, Entry};
use crate::format::cite;
use crate::script::{DEADLINE, Ended};
use crate::worktree::{Error as WorktreeError, Stamp, Worktree};

/// What one run of `check.sh` printed, read as findings.
pub(crate) struct Scanned {
    /// The vendored directory, relative to the root.
    pub(crate) path: String,
    /// Every finding line, by standard, rule, path, line and message.
    pub(crate) findings: Vec<Finding>,
    /// The output was cut or its tail may be missing, so the findings may
    /// be fewer than the scripts printed.
    pub(crate) output_cut: bool,
    /// Something a script started may have outlived it.
    pub(crate) unswept: bool,
}

/// Count the findings of the adopter at `root`, for `standards` or, when
/// none is named, for every adopted one.
pub(super) fn by_rule(
    ctx: &Ctx<'_>,
    root: PathBuf,
    standards: &[String],
) -> Result<Outcome, Error> {
    let refused = |refusal| Error::Refused {
        root: root.clone(),
        refusal,
    };
    let mut wanted = BTreeSet::new();
    for given in standards {
        let id = cite::standard_id(given)
            .ok_or_else(|| refused(Refusal::StandardInvalid(given.clone())))?;
        wanted.insert(id);
    }
    let sets = RuleSets::load(&root)?;
    for id in &wanted {
        if !sets.adopted().contains(id) {
            return Err(refused(Refusal::NotAdopted(id.clone())));
        }
    }
    // The baseline is stamped and read before the scripts run, and the stamp
    // compared after them. The totals are those of the file as read before the
    // scripts ran (none when it was stamped absent). The comparison refuses a
    // file created, changed or removed since its stamp; a file absent at the
    // stamp and at the comparison is not seen, even if the scripts compared one
    // that existed in between. A failed read is returned after the comparison,
    // and the scan's own refusal comes before both. The stamp covers the
    // baseline entry alone, so a directory there is refused by the script as
    // not a regular file, not by a read beneath it here.
    let worktree = Worktree::new(root.clone());
    let seen = worktree.stamp_entry(baseline::FILE)?;
    let read = entries(&worktree, &seen);
    let scanned = scan(ctx, &root)?;
    if let Some(path) = worktree.changed_since(&seen)? {
        return Err(WorktreeError::Changed { path }.into());
    }
    let scripted: Vec<(String, Vec<u32>)> = sets
        .adopted()
        .iter()
        .map(|id| (id.clone(), sets.scripted(id)))
        .collect();
    let rules = rule::tally(&scanned.findings, &scripted, &read?, &wanted);
    let (findings, total, cut) = rule::bounded(scanned.findings, &wanted, FINDINGS);
    Ok(Outcome::ByRule(ByRule {
        root,
        path: scanned.path,
        rules,
        findings,
        total,
        cut,
        output_cut: scanned.output_cut,
        unswept: scanned.unswept,
    }))
}

/// Run the generated `check.sh` of the adopter at `root` as `check` runs it
/// and read the finding lines it printed, sorted; `baseline` shares it.
///
/// # Errors
///
/// [`Error::Refused`] when `check` refuses the run or when the scripts did
/// not run to a count: a `canon check: cannot run` line, an exit other than
/// 0 or 1, or an exit 1 with no finding and a `canon check: FAIL:` line.
pub(crate) fn scan(ctx: &Ctx<'_>, root: &Path) -> Result<Scanned, Error> {
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let executed = execute(ctx, root)?;
    let (path, ran) = (executed.path, executed.ran);
    let found = rule::findings(&ran.lines);
    // check.sh exits 1 when a script found something even if another could
    // not run, so its own line is read before the exit code.
    if let Some(stuck) = rule::cannot_run(&ran.lines) {
        return Err(refused(Refusal::CannotRun { path, why: stuck }));
    }
    match ran.ended {
        Ended::Exited(0) => {}
        Ended::Exited(1) if !found.is_empty() => {}
        Ended::Exited(1) if rule::refused_run(&ran.lines) => {
            return Err(refused(Refusal::Failed {
                path,
                detail: first_failure(&ran.lines),
            }));
        }
        Ended::Exited(_) | Ended::Signaled | Ended::TimedOut | Ended::Interrupted => {
            return Err(refused(Refusal::CannotRun {
                path,
                why: why(ran.ended, &ran.lines),
            }));
        }
    }
    Ok(Scanned {
        path,
        findings: found,
        output_cut: ran.truncated || ran.incomplete,
        unswept: ran.unswept,
    })
}

/// The entries of the `canon.baseline` beside `canon.toml`; none when `seen`
/// stamped no file, even if one has appeared since. A faulty line gives no
/// entry: the script's own comparison refuses a baseline it cannot read.
fn entries(worktree: &Worktree, seen: &Stamp) -> Result<Vec<Entry>, WorktreeError> {
    if seen.is_absent(baseline::FILE) {
        return Ok(Vec::new());
    }
    match worktree.read(baseline::FILE) {
        Ok(bytes) => Ok(baseline::parse(&String::from_utf8_lossy(&bytes)).0),
        Err(WorktreeError::NotFound { .. }) => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

/// The first failure the script printed, without its prefix, or its first
/// line.
fn first_failure(lines: &[String]) -> String {
    lines
        .iter()
        .find_map(|line| line.split_once("FAIL: ").map(|(_, rest)| rest.to_owned()))
        .or_else(|| first_line(lines))
        .unwrap_or_else(|| "it printed nothing".to_owned())
}

/// The first line that is not blank.
fn first_line(lines: &[String]) -> Option<String> {
    lines.iter().find(|line| !line.trim().is_empty()).cloned()
}

/// How a script that did not exit 0 or 1 ended, with the first line it
/// printed.
fn why(ended: Ended, lines: &[String]) -> String {
    let how = match ended {
        Ended::Exited(code) => format!("exit {code}"),
        Ended::Signaled => "ended by a signal".to_owned(),
        Ended::TimedOut => format!("ran past {} s and was stopped", DEADLINE.as_secs()),
        Ended::Interrupted => "interrupted".to_owned(),
    };
    match first_line(lines) {
        Some(line) => format!("{how}: {line}"),
        None => how,
    }
}
