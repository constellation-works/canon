//! `baseline`: stamp the declaration, the baseline and the vendored copy,
//! read them, run the scripts as `check --by-rule` runs them without a lock,
//! then take the worktree lock only to compare the stamps and write the file
//! whole, or remove it when no entry is left. A path read after it was
//! stamped absent is refused even when it is absent again at the comparison,
//! and a declaration the scripts' own read finds gone is refused as a
//! concurrent edit too.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{Error, Outcome, Refusal, rule};
use crate::app::check::{Error as CheckError, Refusal as CheckRefusal, scan};
use crate::app::fetch::{Refusal as Declaration, declared};
use crate::composition::Ctx;
use crate::format::baseline::{self, Entry, Fault};
use crate::format::config;
use crate::format::vendor::LOCK;
use crate::format::vendor::lock::Lock;
use crate::worktree::{Error as WorktreeError, Mode, Stamp, Worktree};

/// Rewrite the `canon.baseline` of the adopter at `root` from a fresh run of
/// its scripts, recording the current counts of `admit` when it is given.
/// The scripts run without the worktree lock (STD-03@3 §R1): what was read
/// is stamped first, and the lock `sync` takes is held only to compare the
/// stamps again and write, so a change in between is refused as
/// `concurrent_edit`, and the file is replaced only while it still holds
/// what was read (§R6).
pub(super) fn baseline(
    ctx: &Ctx<'_>,
    root: PathBuf,
    admit: Option<&str>,
) -> Result<Outcome, Error> {
    let refused = |refusal| Error::Refused {
        root: root.clone(),
        refusal,
    };
    let admitted = match admit {
        Some(given) => Some(
            rule::admitted(given).ok_or_else(|| refused(Refusal::RuleInvalid(given.to_owned())))?,
        ),
        None => None,
    };
    let worktree = Worktree::new(root.clone());
    // The declaration and the baseline are stamped before they are read, and
    // the vendored directory before the scripts run, so a write after any
    // stamp shows when they are compared again under the lock.
    let declaration_stamp = worktree.stamp_entry(config::FILE)?;
    let baseline_stamp = worktree.stamp_entry(baseline::FILE)?;
    let declared =
        declared(&worktree)?.map_err(|refusal| refused(Refusal::Declaration(refusal)))?;
    let vendored = worktree.stamp(&[declared.adopt.path.as_str()])?;
    if let Some(rule) = &admitted {
        let until = reissued_until(&worktree, &declared.adopt.path)?;
        if !rule::deviated(&declared.adopt, rule, &until) {
            return Err(refused(Refusal::NoDeviation(rule.clone())));
        }
    }
    let earlier = match worktree.read(baseline::FILE) {
        Ok(bytes) => Some(bytes),
        Err(WorktreeError::NotFound { .. }) => None,
        Err(err) => return Err(err.into()),
    };
    let entries = match &earlier {
        None => Vec::new(),
        Some(bytes) => read(bytes).map_err(|why| refused(Refusal::BaselineInvalid(why)))?,
    };
    let scanned = scan(ctx, &root, Some(&vendored)).map_err(scan_failure)?;
    if scanned.output_cut {
        return Err(refused(Refusal::OutputCut { path: scanned.path }));
    }
    let rewritten = rule::rewrite(
        &entries,
        &rule::counts(&scanned.findings),
        admitted.as_deref(),
    );
    let entries = rule::entries(&rewritten.lines);
    // Verify each rendered entry against the reader before taking the lock or
    // writing: distinct finding paths must never collapse to the same entry.
    for entry in &entries {
        let rendered = baseline::render(std::slice::from_ref(entry));
        let (parsed, faults) = baseline::parse(&rendered);
        if !faults.is_empty()
            || parsed.len() != 1
            || parsed[0].rule != entry.rule
            || parsed[0].count != entry.count
            || parsed[0].path != entry.path
        {
            return Err(refused(Refusal::PathUnrepresentable(entry.path.clone())));
        }
    }
    let text = baseline::render(&entries);
    // Held until this function returns, and only for the comparison and
    // the write: the scripts have run.
    let _hold = worktree.hold_root().map_err(|err| {
        if let WorktreeError::Busy { holder, .. } = &err {
            refused(Refusal::Busy { holder: *holder })
        } else {
            Error::Worktree(err)
        }
    })?;
    unchanged_read(&worktree, &declaration_stamp, config::FILE)?;
    if earlier.is_some() {
        unchanged_read(&worktree, &baseline_stamp, baseline::FILE)?;
    } else {
        unchanged(&worktree, &baseline_stamp)?;
    }
    unchanged_read(&worktree, &vendored, &declared.adopt.path)?;
    let changed = store(&worktree, earlier.as_deref(), text.as_bytes())?;
    Ok(Outcome::Written {
        root,
        file: baseline::FILE.to_owned(),
        admitted,
        entries: rewritten.lines,
        removed: rewritten.removed,
        changed,
        unswept: scanned.unswept,
    })
}

/// `[renumbering].until` from the vendored format 2 `canon.lock`, or empty
/// when that lock is missing, not a regular file, over the read cap, not
/// format 2, or not a lock this tool reads. A lock that cannot be read for
/// another reason is that error.
fn reissued_until(worktree: &Worktree, path: &str) -> Result<BTreeMap<String, u32>, Error> {
    let lock = format!("{}/{}", path.trim_end_matches('/'), LOCK);
    let text = match worktree.read(&lock) {
        Ok(bytes) => String::from_utf8(bytes).ok(),
        Err(
            WorktreeError::NotFound { .. }
            | WorktreeError::NotRegular { .. }
            | WorktreeError::Link { .. }
            | WorktreeError::OutsideRoot { .. }
            | WorktreeError::NotDirectory { .. }
            | WorktreeError::NameInvalid { .. }
            | WorktreeError::TooLarge { .. },
        ) => None,
        Err(err) => return Err(err.into()),
    };
    Ok(text
        .as_deref()
        .map(Lock::reissued_until)
        .unwrap_or_default())
}

/// The scan's failure as `baseline` reports it. The scan reads the declaration
/// again, after `baseline` read it. When that read finds it missing or
/// without an `[adopt]` table, the declaration changed during the run, so the
/// refusal is [`WorktreeError::Changed`] (`concurrent_edit`), not
/// `adopt_not_declared`. Any other failure is passed through unchanged.
fn scan_failure(err: CheckError) -> Error {
    if let CheckError::Refused {
        refusal: CheckRefusal::Declaration(Declaration::NotDeclared),
        ..
    } = &err
    {
        return WorktreeError::Changed {
            path: config::FILE.to_owned(),
        }
        .into();
    }
    err.into()
}

/// The entries of the baseline's `bytes`, or what is wrong with its first
/// faulty line.
fn read(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let file = baseline::FILE;
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{file} is not valid UTF-8"))?;
    let (entries, faults) = baseline::parse(text);
    match faults.into_iter().next() {
        None => Ok(entries),
        Some(Fault::Malformed { line, why }) => Err(format!("{file}: line {line}: {why}")),
        Some(Fault::Duplicate {
            line,
            first,
            rule,
            path,
        }) => Err(format!(
            "{file}: line {line}: {rule} for {path} repeats line {first}"
        )),
    }
}

/// Refuse with [`WorktreeError::Changed`] when any captured entry has changed,
/// or when `path` was absent at `seen` despite having been read: it appeared
/// before the read and was removed again before the comparison.
fn unchanged_read(worktree: &Worktree, seen: &Stamp, path: &str) -> Result<(), Error> {
    unchanged(worktree, seen)?;
    if seen.is_absent(path) {
        return Err(WorktreeError::Changed {
            path: path.to_owned(),
        }
        .into());
    }
    Ok(())
}

/// Refuse with [`WorktreeError::Changed`] when any captured entry has changed.
fn unchanged(worktree: &Worktree, seen: &Stamp) -> Result<(), Error> {
    if let Some(path) = worktree.changed_since(seen)? {
        return Err(WorktreeError::Changed { path }.into());
    }
    Ok(())
}

/// Write `text` as the baseline, and say whether the file changed: an
/// earlier file, an empty one included, is removed when `text` is empty and
/// otherwise replaced unless its bytes match, only while it still holds
/// `earlier`, and a new one is created only where none has appeared.
fn store(worktree: &Worktree, earlier: Option<&[u8]>, text: &[u8]) -> Result<bool, Error> {
    let file = baseline::FILE;
    match earlier {
        Some(bytes) if text.is_empty() => {
            worktree.remove_unchanged(file, bytes)?;
            Ok(true)
        }
        Some(bytes) if bytes == text => Ok(false),
        Some(bytes) => {
            worktree.replace_unchanged(file, bytes, text)?;
            Ok(true)
        }
        None if text.is_empty() => Ok(false),
        None => {
            worktree.create(file, text, Mode::Plain).map_err(|err| {
                if let WorktreeError::Exists { path } = err {
                    WorktreeError::Changed { path }
                } else {
                    err
                }
            })?;
            Ok(true)
        }
    }
}
