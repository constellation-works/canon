//! `audit`: check the standards asked for against the declaration, run the
//! generated `check.sh` as `check` runs it, read the finding lines it
//! printed and the repository's baseline, and count them per rule. It
//! writes nothing.

use super::{Audit, Error, FINDINGS, Outcome, Refusal, rule};
use crate::app::check::execute;
use crate::app::resolve::RuleSets;
use crate::composition::Ctx;
use crate::format::baseline::{self, Entry};
use crate::format::cite;
use crate::script::{DEADLINE, Ended};
use crate::worktree::{Error as WorktreeError, Worktree};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Count the findings of the adopter at `root`, for `standards` or, when
/// none is named, for every adopted one.
pub(super) fn audit(ctx: &Ctx<'_>, root: PathBuf, standards: &[String]) -> Result<Outcome, Error> {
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
    let executed = execute(ctx, &root)?;
    let (path, ran) = (executed.path, executed.ran);
    let found = rule::findings(&ran.lines);
    // check.sh exits 1 when a script found something even if another could
    // not run, so its own line is read before the exit code.
    if let Some(stuck) = rule::cannot_run(&ran.lines) {
        return Err(refused(Refusal::CannotRun { why: stuck, path }));
    }
    match ran.ended {
        Ended::Exited(0) => {}
        Ended::Exited(1) if !found.is_empty() => {}
        Ended::Exited(1) if rule::refused_run(&ran.lines) => {
            return Err(refused(Refusal::Failed {
                detail: first_failure(&ran.lines),
                path,
            }));
        }
        Ended::Exited(_) | Ended::Signaled | Ended::TimedOut | Ended::Interrupted => {
            return Err(refused(Refusal::CannotRun {
                why: why(ran.ended, &ran.lines),
                path,
            }));
        }
    }
    let scripted: Vec<(String, Vec<u32>)> = sets
        .adopted()
        .iter()
        .map(|id| (id.clone(), sets.scripted(id)))
        .collect();
    let rules = rule::tally(&found, &scripted, &entries(&root)?, &wanted);
    let (findings, total, cut) = rule::bounded(found, &wanted, FINDINGS);
    Ok(Outcome::Audited(Audit {
        root,
        path,
        rules,
        findings,
        total,
        cut,
        output_cut: ran.truncated || ran.incomplete,
        unswept: ran.unswept,
    }))
}

/// The entries of the `canon.baseline` beside `canon.toml`; none when there
/// is no file. A faulty line gives no entry: the script's own comparison
/// has already refused a baseline it cannot read.
fn entries(root: &std::path::Path) -> Result<Vec<Entry>, WorktreeError> {
    let worktree = Worktree::new(root.to_path_buf());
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
