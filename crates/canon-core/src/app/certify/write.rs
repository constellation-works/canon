//! `certify`: stamp what it reads, read the declaration, the vendored copy,
//! the index, each file and the ledger without the lock, check every file,
//! then take the worktree lock only to compare the stamps and write the
//! ledger whole or not at all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::rule;
use super::{Certified, Error, Outcome, Refusal};
use crate::app::fetch::declared;
use crate::app::resolve::{RuleSet, RuleSets};
use crate::composition::Ctx;
use crate::format::ledger::{self, Row};
use crate::format::lint::adopter;
use crate::format::{FileKind, cite, config};
use crate::git::Repository;
use crate::worktree::{Error as WorktreeError, Mode, Stamp, Worktree};

/// What the caller claims: the standard, the files, the rules left open
/// and who read them.
pub(super) struct Claim<'claim> {
    /// The standard, as given.
    pub(super) standard: &'claim str,
    /// The files, as given.
    pub(super) paths: &'claim [String],
    /// The rules found broken and left, as given.
    pub(super) open: &'claim [String],
    /// The reader's label.
    pub(super) reader: &'claim str,
}

/// One file checked and ready for its row.
struct Read {
    path: String,
    blob: String,
    set: RuleSet,
    /// The file's stamp from before it was read.
    seen: Stamp,
}

/// Write a row for each file `claim` names into the ledger of its standard
/// at `root`, replacing a row for the same path and dropping the rows of
/// paths in the vendored directory or no longer tracked or bound. Every
/// file is checked before anything is written. The reads and the `git`
/// calls run without the worktree lock (STD-03@3 §R1): what they read is
/// stamped first, and the lock `sync` takes is held only to compare the
/// stamps again and write, so a change in between is refused as
/// `concurrent_edit`, and the ledger is replaced only while it still holds
/// what was read (§R6).
pub(super) fn certify(ctx: &Ctx<'_>, root: PathBuf, claim: &Claim<'_>) -> Result<Outcome, Error> {
    let refused = |refusal| Error::Refused {
        root: root.clone(),
        refusal,
    };
    if !rule::reader_valid(claim.reader) {
        return Err(refused(Refusal::Reader));
    }
    let open = rule::open_rules(claim.open).map_err(|given| refused(Refusal::Rule(given)))?;
    let standard = cite::standard_id(claim.standard)
        .ok_or_else(|| refused(Refusal::StandardInvalid(claim.standard.to_owned())))?;
    if claim.paths.is_empty() {
        return Err(refused(Refusal::NoPaths));
    }
    let worktree = Worktree::new(root.clone());
    let paths = claim
        .paths
        .iter()
        .map(|given| {
            let relative = if Path::new(given).is_absolute() {
                worktree.relative(Path::new(given))
            } else {
                Some(given.clone())
            };
            relative
                .as_deref()
                .and_then(rule::row_path)
                .ok_or_else(|| refused(Refusal::PathInvalid(given.clone())))
        })
        .collect::<Result<BTreeSet<String>, Error>>()?;
    // The declaration is stamped before it is read, and the vendored
    // directory it names before that is read, so a write after either
    // stamp shows when they are compared again under the lock. A
    // declaration that cannot be read is left for the load to refuse.
    let declaration = worktree.stamp(&[config::FILE])?;
    let vendored_at = match declared(&worktree)? {
        Ok(declared) => Some(declared.adopt.path),
        Err(_) => None,
    };
    let vendored = match &vendored_at {
        Some(path) => worktree.stamp(&[path.as_str()])?,
        None => Stamp::default(),
    };
    let sets = RuleSets::load(&root)?;
    if !sets.adopted().contains(&standard) {
        return Err(refused(Refusal::NotAdopted(standard)));
    }
    if let Some(problem) = sets.problem(&standard) {
        return Err(refused(Refusal::Vendored {
            code: problem.code,
            message: problem.message.clone(),
        }));
    }
    let repository = Repository::new(root.clone(), ctx.state().search_path().cloned());
    let tracked = repository.tracked()?;
    let mut read = Vec::with_capacity(paths.len());
    for path in paths {
        let set = check(&sets, &tracked, &standard, &path).map_err(&refused)?;
        if let Some(rule) = open.iter().find(|rule| !set.rules.contains(rule)) {
            return Err(refused(Refusal::NotInRuleSet {
                path,
                standard,
                rule: *rule,
                rules: set.rules,
            }));
        }
        let seen = worktree.stamp(&[path.as_str()])?;
        let blob = repository.blob_id(worktree.read(&path)?)?;
        read.push(Read {
            path,
            blob,
            set,
            seen,
        });
    }
    let file = format!("{}/{standard}{}", ledger::DIRECTORY, ledger::EXTENSION);
    let ledger_seen = worktree.stamp(&[file.as_str()])?;
    let earlier = match worktree.read(&file) {
        Ok(bytes) => Some(bytes),
        Err(WorktreeError::NotFound { .. }) => None,
        Err(err) => return Err(err.into()),
    };
    let rows = match &earlier {
        None => Vec::new(),
        Some(bytes) => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| refused(Refusal::Ledger(format!("{file} is not valid UTF-8"))))?;
            if let Some(problem) = adopter::ledger(&file, &standard, text).into_iter().next() {
                return Err(refused(Refusal::Ledger(problem.message)));
            }
            ledger::parse(&standard, text).0
        }
    };
    let outcome = rule::outcome(&open);
    let date = ctx.now().date().to_string();
    let version = read.first().map_or(0, |first| first.set.version);
    let written: Vec<Row> = read
        .iter()
        .map(|one| Row {
            line: 0,
            path: one.path.clone(),
            blob: one.blob.clone(),
            version: one.set.version.to_string(),
            outcome: outcome.clone(),
            date: date.clone(),
            reader: claim.reader.to_owned(),
        })
        .collect();
    let (rows, dropped) = rule::merge(rows, written, |path| {
        !sets.is_vendored(path)
            && matches!(
                tracked.get(path),
                Some(FileKind::Regular | FileKind::Executable)
            )
            && sets.of(path, &standard).is_some()
    });
    let text = ledger::render(&standard, &rows);
    // Held until this function returns, and only for the comparison and
    // the write: every read and every `git` call is behind us.
    let _hold = worktree.hold_root().map_err(|err| {
        if let WorktreeError::Busy { holder, .. } = &err {
            refused(Refusal::Busy { holder: *holder })
        } else {
            Error::Worktree(err)
        }
    })?;
    unchanged_read(&worktree, &declaration, config::FILE)?;
    if let Some(path) = &vendored_at {
        unchanged_read(&worktree, &vendored, path)?;
    }
    for one in &read {
        unchanged_read(&worktree, &one.seen, &one.path)?;
    }
    if earlier.is_some() {
        unchanged_read(&worktree, &ledger_seen, &file)?;
    } else {
        unchanged(&worktree, &ledger_seen)?;
    }
    store(&worktree, &file, earlier.as_deref(), text.as_bytes())?;
    Ok(Outcome::Certified {
        root,
        standard,
        file,
        version,
        result: outcome.field(),
        date,
        reader: claim.reader.to_owned(),
        rows: read
            .into_iter()
            .map(|one| Certified {
                path: one.path,
                blob: one.blob,
            })
            .collect(),
        dropped,
    })
}

/// Refuse with [`WorktreeError::Changed`] when any captured entry has changed.
fn unchanged(worktree: &Worktree, seen: &Stamp) -> Result<(), Error> {
    if let Some(path) = worktree.changed_since(seen)? {
        return Err(WorktreeError::Changed { path }.into());
    }
    Ok(())
}

/// Refuse with [`WorktreeError::Changed`] when any captured entry has changed,
/// or when `path` was absent at `seen` despite having been read.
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

/// The rule set of `path` for `standard`, or why it gets no row: it is in
/// the vendored directory, the index does not track it as a regular file,
/// or the standard does not bind it.
fn check(
    sets: &RuleSets,
    tracked: &BTreeMap<String, FileKind>,
    standard: &str,
    path: &str,
) -> Result<RuleSet, Refusal> {
    if sets.is_vendored(path) {
        return Err(Refusal::PathVendored {
            path: path.to_owned(),
            vendored: sets.vendored_path().to_owned(),
        });
    }
    match tracked.get(path) {
        None => return Err(Refusal::NotTracked(path.to_owned())),
        Some(FileKind::Other) => return Err(Refusal::NotRegular(path.to_owned())),
        Some(FileKind::Regular | FileKind::Executable) => {}
    }
    sets.of(path, standard).ok_or_else(|| Refusal::NotBound {
        path: path.to_owned(),
        standard: standard.to_owned(),
    })
}

/// Write `text` as the ledger `file`: unchanged bytes are left alone, an
/// earlier file is replaced only while it still holds `earlier`, and a new
/// one is created with its directory, which is removed again if the file
/// cannot be.
fn store(
    worktree: &Worktree,
    file: &str,
    earlier: Option<&[u8]>,
    text: &[u8],
) -> Result<(), Error> {
    match earlier {
        Some(bytes) if bytes == text => Ok(()),
        Some(bytes) => Ok(worktree.replace_unchanged(file, bytes, text)?),
        None => {
            let created = worktree.create_dir(ledger::DIRECTORY)?;
            let written = worktree.create(file, text, Mode::Plain).map_err(|err| {
                if let WorktreeError::Exists { path } = err {
                    WorktreeError::Changed { path }
                } else {
                    err
                }
            });
            if written.is_err()
                && let Some(directory) = created
            {
                let _ignored = worktree.prune_dir(&directory);
            }
            Ok(written?)
        }
    }
}
