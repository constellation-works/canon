//! `due`: read the declaration, the vendored copy, git's index and each
//! standard's ledger without a lock, decide where each bound file stands,
//! then order the due files by the history and fill the batch. It writes
//! nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::rule::{self, Standing};
use super::{Due, Error, File, Outcome, Owed, Refusal, Standard};
use crate::app::resolve::{Line, RuleSet, RuleSets};
use crate::composition::Ctx;
use crate::format::FileKind;
use crate::format::cite;
use crate::format::ledger::{self, Row};
use crate::format::lint::adopter;
use crate::git::Repository;
use crate::worktree::{Error as WorktreeError, Worktree};

/// What the caller asks: the standards, the bounds and the skips.
pub(super) struct Ask<'ask> {
    /// The standards, as given; none means every adopted one.
    pub(super) standards: &'ask [String],
    /// The most files.
    pub(super) limit: usize,
    /// The most lines.
    pub(super) lines: usize,
    /// Globs whose paths stay out of the batch.
    pub(super) skip: &'ask [String],
}

/// One standard as read: its bound files' rule sets and its ledger's rows.
struct Read {
    id: String,
    version: u32,
    sets: BTreeMap<String, RuleSet>,
    rows: BTreeMap<String, Row>,
}

/// Why a ledger file could not be read.
enum Unread {
    /// It cannot be parsed; the message names the line.
    Ledger(String),
    /// The working tree could not be read.
    Worktree(WorktreeError),
}

/// Count each standard's ledger at `root` and pick the batch `ask` bounds.
pub(super) fn due(ctx: &Ctx<'_>, root: PathBuf, ask: &Ask<'_>) -> Result<Outcome, Error> {
    let refused = |refusal| Error::Refused {
        root: root.clone(),
        refusal,
    };
    if ask.limit == 0 {
        return Err(refused(Refusal::Limit));
    }
    if ask.lines == 0 {
        return Err(refused(Refusal::Lines));
    }
    if ask.skip.iter().any(|pattern| pattern.trim().is_empty()) {
        return Err(refused(Refusal::Skip));
    }
    let mut wanted = BTreeSet::new();
    for given in ask.standards {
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
    let ids: Vec<String> = sets
        .adopted()
        .iter()
        .filter(|id| wanted.is_empty() || wanted.contains(*id))
        .cloned()
        .collect();
    let worktree = Worktree::new(root.clone());
    let repository = Repository::new(root.clone(), ctx.state().search_path().cloned());
    let tracked = repository.tracked()?;
    let files: Vec<&String> = tracked
        .iter()
        .filter(|(path, kind)| {
            matches!(kind, FileKind::Regular | FileKind::Executable) && !sets.is_vendored(path)
        })
        .map(|(path, _)| path)
        .collect();
    let mut read = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(problem) = sets.problem(&id) {
            return Err(refused(Refusal::Vendored {
                code: problem.code,
                message: problem.message.clone(),
            }));
        }
        let Some(version) = sets.version(&id) else {
            continue;
        };
        let rows = rows(&worktree, &id).map_err(|err| match err {
            Unread::Ledger(message) => refused(Refusal::Ledger(message)),
            Unread::Worktree(err) => Error::Worktree(err),
        })?;
        let bound = files
            .iter()
            .filter_map(|path| {
                let set = sets.of(path, &id)?;
                (!set.rules.is_empty()).then(|| ((*path).clone(), set))
            })
            .collect();
        read.push(Read {
            id,
            version,
            sets: bound,
            rows,
        });
    }
    let blobs = blobs(&worktree, &repository, &read)?;
    let mut standards = Vec::with_capacity(read.len());
    let mut owed: BTreeMap<String, Vec<Owed>> = BTreeMap::new();
    for one in &read {
        let mut standard = Standard {
            id: one.id.clone(),
            version: one.version,
            bound: one.sets.len(),
            clean: 0,
            open: 0,
            due: 0,
            rules: Vec::new(),
        };
        for (path, set) in &one.sets {
            match rule::standing(
                one.rows.get(path),
                blobs.get(path).map(String::as_str),
                Some(set),
            ) {
                Standing::Unbound => {}
                Standing::Clean => standard.clean += 1,
                Standing::Open => standard.open += 1,
                Standing::Due { reason, rules } => {
                    standard.due += 1;
                    owed.entry(path.clone()).or_default().push(Owed {
                        standard: one.id.clone(),
                        reason,
                        rules,
                    });
                }
            }
        }
        standards.push(standard);
    }
    owed.retain(|path, _| !rule::skipped(path, ask.skip));
    let shallow = repository.is_shallow()?;
    let changed = if shallow || owed.is_empty() {
        BTreeMap::new()
    } else {
        repository.last_changed()?
    };
    let days: BTreeMap<String, Option<String>> = owed
        .keys()
        .map(|path| {
            let day = if shallow {
                None
            } else {
                changed.get(path).and_then(|seconds| day(*seconds))
            };
            (path.clone(), day)
        })
        .collect();
    let ordered = rule::order(&days);
    let picked = rule::fill(&ordered, ask.limit, ask.lines, |path| {
        match worktree.read(path) {
            Ok(bytes) => Ok(Some(rule::line_count(&bytes))),
            Err(
                WorktreeError::NotFound { .. }
                | WorktreeError::NotRegular { .. }
                | WorktreeError::NotDirectory { .. }
                | WorktreeError::Link { .. }
                | WorktreeError::TooLarge { .. },
            ) => Ok(None),
            Err(err) => Err(err),
        }
    })?;
    let mut batch = Vec::with_capacity(picked.len());
    for (path, lines) in picked {
        let standards = owed.remove(&path).unwrap_or_default();
        let changed = days.get(&path).cloned().flatten();
        batch.push(File {
            path,
            lines,
            changed,
            standards,
        });
    }
    for (standard, one) in standards.iter_mut().zip(&read) {
        let mut rules: BTreeMap<u32, Line> = BTreeMap::new();
        for file in &batch {
            if !file.standards.iter().any(|owed| owed.standard == one.id) {
                continue;
            }
            if let Some(set) = one.sets.get(&file.path) {
                for line in &set.lines {
                    rules.entry(line.number).or_insert_with(|| line.clone());
                }
            }
        }
        standard.rules = rules.into_values().collect();
    }
    Ok(Outcome::Due(Due {
        root,
        shallow,
        limit: ask.limit,
        lines: ask.lines,
        standards,
        batch,
    }))
}

/// The rows of the ledger file of `standard`, by path; none when the file is
/// absent.
fn rows(worktree: &Worktree, standard: &str) -> Result<BTreeMap<String, Row>, Unread> {
    let file = format!("{}/{standard}{}", ledger::DIRECTORY, ledger::EXTENSION);
    let bytes = match worktree.read(&file) {
        Ok(bytes) => bytes,
        Err(WorktreeError::NotFound { .. }) => return Ok(BTreeMap::new()),
        Err(err) => return Err(Unread::Worktree(err)),
    };
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| Unread::Ledger(format!("{file} is not valid UTF-8")))?;
    if let Some(problem) = adopter::ledger(&file, standard, text).into_iter().next() {
        return Err(Unread::Ledger(problem.message));
    }
    Ok(ledger::parse(standard, text)
        .0
        .into_iter()
        .map(|row| (row.path.clone(), row))
        .collect())
}

/// The blob id in the working tree of each bound file some standard has a
/// row for, hashed in one `git` run; a file that is not a regular file
/// there has none, so its row does not hold.
fn blobs(
    worktree: &Worktree,
    repository: &Repository,
    read: &[Read],
) -> Result<BTreeMap<String, String>, Error> {
    let mut paths = BTreeSet::new();
    for one in read {
        for path in one.rows.keys() {
            if one.sets.contains_key(path) {
                paths.insert(path.clone());
            }
        }
    }
    let mut present = Vec::with_capacity(paths.len());
    for path in paths {
        if worktree.is_file(&path)? {
            present.push(path);
        }
    }
    let ids = repository.blob_ids(&present)?;
    Ok(present.into_iter().zip(ids).collect())
}

/// The UTC day of `seconds` since the Unix epoch, `YYYY-MM-DD`.
fn day(seconds: i64) -> Option<String> {
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()
        .map(|moment| moment.date().to_string())
}
