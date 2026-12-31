//! `check --by-rule`: stamp `canon.toml` before reading the declaration,
//! stamp the vendor generation before reading the rule list, stamp and read
//! the repository's `canon.baseline`, run the generated `check.sh` as `check`
//! runs it, read the finding lines it printed on stdout, and count them per rule, so
//! rows, `--standard` selection, baseline totals and findings all describe one
//! generation. It writes nothing. A baseline file absent at both the stamp
//! and the comparison is not seen, even if it existed between.
//!
//! A declaration the first read refuses returns before any scan runs. The
//! declaration stamp is compared after the scan returns but before its
//! refusal is propagated, so a changed declaration refuses with
//! `concurrent_edit` even when the scan did not run to a count. The vendor
//! generation stamp is compared inside the scan and the baseline stamp after
//! a scan that ran to a count.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::failure::{ending, first_failure, first_line};
use super::run::execute;
use super::{ByRule, Error, FINDINGS, Finding, Outcome, Refusal, rule};
use crate::app::fetch::declared;
use crate::app::resolve::RuleSets;
use crate::app::sync::generation;
use crate::composition::Ctx;
use crate::format::baseline::{self, Entry};
use crate::format::{cite, config};
use crate::script::Ended;
use crate::worktree::{Error as WorktreeError, Stamp, Worktree};

/// What one run of `check.sh` printed on stdout, read as findings.
pub(crate) struct Scanned {
    /// The vendored directory, relative to the root.
    pub(crate) path: String,
    /// Every finding line on stdout, by standard, rule, path, line and message.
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
    // Stamp the declaration before reading it, then stamp the vendor
    // generation before reading the rule list and baseline. Compare both
    // after the scan so a declaration or generation switch cannot pair
    // the earlier list with later findings. Stamps hold no worktree lock.
    // The declaration is stamped as an entry alone: a directory there is
    // refused as not a regular file by the read below, so nothing beneath
    // it is listed, and an unreadable descendant cannot mask that refusal.
    let worktree = Worktree::new(root.clone());
    let declaration_stamp = worktree.stamp_entry(config::FILE)?;
    let declared =
        declared(&worktree)?.map_err(|refusal| refused(Refusal::Declaration(refusal)))?;
    // Expose the declaration-to-generation window to the test probe.
    #[cfg(test)]
    let _ = worktree.stamp_entry(config::FILE)?;
    let before = generation(&worktree, &declared.adopt)?;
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
    let seen = worktree.stamp_entry(baseline::FILE)?;
    let read = entries(&worktree, &seen);
    let scanned = scan(ctx, &root, Some(&before));
    if declaration_stamp.is_absent(config::FILE) {
        return Err(WorktreeError::Changed {
            path: config::FILE.to_owned(),
        }
        .into());
    }
    if let Some(path) = worktree.changed_since(&declaration_stamp)? {
        return Err(WorktreeError::Changed { path }.into());
    }
    let scanned = scanned?;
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
/// and read the finding lines it printed on stdout, sorted; `baseline` shares it.
/// Lines on stderr are diagnostics, never findings, while still carrying the
/// cannot-run and refused-run markers read from the combined lines.
///
/// When `earlier` is a stamp the caller took before reading anything the
/// result depends on (the rule list, the baseline, or the vendored copy),
/// refuse with `concurrent_edit` when it no longer matches after the
/// scripts run, so no result pairs one vendor generation's reads with
/// another's findings. `execute` already refuses a switch after its own
/// later stamp; this covers the window before it. No lock is held while
/// the caller's reads or the scripts run.
///
/// # Errors
///
/// [`Error::Refused`] when `check` refuses the run or when the scripts did
/// not run to a count: a `canon check: cannot run` line, an exit other than
/// 0 or 1, or an exit 1 with no finding and a `canon check: FAIL:` line.
pub(crate) fn scan(ctx: &Ctx<'_>, root: &Path, earlier: Option<&Stamp>) -> Result<Scanned, Error> {
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let executed = execute(ctx, root)?;
    if let Some(earlier) = earlier {
        let worktree = Worktree::new(root.to_path_buf());
        if let Some(path) = worktree.changed_since(earlier)? {
            return Err(WorktreeError::Changed { path }.into());
        }
    }
    let (path, ran, diagnostics) = (executed.path, executed.ran, executed.diagnostics);
    let found = rule::findings(ran.stdout_lines());
    // check.sh exits 1 when a script found something even if another could
    // not run, so its own line is read before the exit code, across all of
    // captured stderr before display trimming as well as retained lines.
    if let Some(stuck) = diagnostics
        .cannot_run
        .or_else(|| rule::cannot_run(&ran.lines))
    {
        return Err(refused(Refusal::CannotRun { path, why: stuck }));
    }
    match ran.ended {
        Ended::Exited(0) => {}
        Ended::Exited(1) if !found.is_empty() => {}
        Ended::Exited(1) if diagnostics.refused_run || rule::refused_run(&ran.lines) => {
            return Err(refused(Refusal::Failed {
                path,
                detail: diagnostics
                    .fail_detail
                    .or_else(|| first_failure(&ran.lines))
                    .unwrap_or_else(|| "it printed nothing".to_owned()),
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

/// How a script that gave no count ended, with the first line it printed.
fn why(ended: Ended, lines: &[String]) -> String {
    let how = ending(ended);
    match first_line(lines) {
        Some(line) => format!("{how}: {line}"),
        None => how,
    }
}
