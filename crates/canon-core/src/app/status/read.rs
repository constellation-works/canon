//! `status`: read the canon at one commit from git objects, lint it, take
//! each standard's tree id and the changes since the last upkeep pass, then
//! read each declared adopter's clone at its ref, from git objects too, so
//! a run in that checkout neither changes the reading nor is changed by
//! it. Nothing is written and nothing is run.

use super::rule::{self, Recorded};
use super::{Adopter, Error, Outcome, Reading, Standard, Unread, Upkeep, Vendored};
use crate::app::fetch::CONFIG;
use crate::app::lint::missing;
use crate::composition::Ctx;
use crate::format::Tree;
use crate::format::config::{self, Adopt, Canon, Refusal};
use crate::format::lint::{self, Report};
use crate::format::vendor::lock::Lock;
use crate::format::vendor::{LOCK, block, integrity, report};
use crate::git::{Error as GitError, Repository};
use crate::worktree::Worktree;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The file whose last change marks the last upkeep pass, under the
/// canon's `path`.
const UPKEEP: &str = "UPKEEP.md";

/// Read the canon at `rev` (default `HEAD`) in the repository at `dir`,
/// and each adopter it declares from its clone in `clones`.
pub(super) fn read(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    rev: Option<&str>,
    clones: Option<&Path>,
) -> Result<Outcome, Error> {
    let search_path = ctx.state().search_path().cloned();
    let repository = Repository::new(dir.clone(), search_path.clone());
    let commit = repository.commit(rev.unwrap_or("HEAD"))?;
    let Some((text, canon)) = declaration(&repository, &commit)? else {
        return Err(Error::NoCanon { dir, commit });
    };
    let report = lint_at(&repository, &commit, &text, &canon.path)?;
    let mut standards = Vec::with_capacity(report.standards.len());
    for standard in &report.standards {
        let path = format!("{}/{}", canon.path, standard.directory);
        standards.push(Standard {
            id: standard.id.clone(),
            version: standard.version,
            tree: repository.tree_id(&commit, &path)?,
        });
    }
    let upkeep = upkeep(&repository, &commit, &canon, &report)?;
    let mut adopters = Vec::with_capacity(canon.adopter.len());
    for declared in &canon.adopter {
        adopters.push(adopter(clones, search_path.clone(), declared, &standards)?);
    }
    Ok(Outcome::Read {
        dir,
        commit,
        report,
        standards,
        adopters,
        upkeep,
    })
}

/// The text of `canon.toml` at `commit` and its `[canon]` table; `None`
/// when there is no file or no table.
fn declaration(repository: &Repository, commit: &str) -> Result<Option<(String, Canon)>, Error> {
    let bytes = match repository.read(commit, CONFIG) {
        Ok(bytes) => bytes,
        Err(GitError::NotFound { .. }) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| Error::Refused(Refusal::Invalid("is not valid UTF-8".to_owned())))?;
    let parsed = config::parse(&text).map_err(Error::Refused)?;
    Ok(parsed.canon.map(|canon| (text, canon)))
}

/// The lint of the canon declared by `text` at `commit`, as `canon lint
/// --rev` reports it.
fn lint_at(repository: &Repository, commit: &str, text: &str, path: &str) -> Result<Report, Error> {
    match repository.tree(commit, path) {
        Ok(tree) => Ok(lint::canon(text, &tree)),
        // A name inside the directory that is not plain is that file's
        // error, not a missing directory.
        Err(GitError::OutsideRoot { path: bad }) if bad != path => {
            Err(GitError::OutsideRoot { path: bad }.into())
        }
        Err(
            GitError::OutsideRoot { .. }
            | GitError::NotFound { .. }
            | GitError::NotDirectory { .. },
        ) => {
            let mut report = lint::canon(text, &Tree::default());
            report.problems.push(missing(path));
            Ok(report)
        }
        Err(err) => Err(err.into()),
    }
}

/// The changes since the last commit at or before `commit` that changed
/// `UPKEEP.md`, counted against the versions at that commit (design §8.2).
fn upkeep(
    repository: &Repository,
    commit: &str,
    canon: &Canon,
    report: &Report,
) -> Result<Upkeep, Error> {
    let since = repository.last_change(commit, &format!("{}/{UPKEEP}", canon.path))?;
    let now: BTreeMap<String, u32> = report
        .standards
        .iter()
        .filter_map(|standard| Some((standard.id.clone(), standard.version?)))
        .collect();
    let then = match &since {
        None => BTreeMap::new(),
        Some(pass) => versions_at(repository, pass, &canon.path)?,
    };
    Ok(Upkeep {
        every: canon.upkeep.map(|upkeep| upkeep.every),
        changes: rule::changes(&now, &then),
        since,
    })
}

/// Each standard's version at `commit`, under the `path` its declaration
/// then named, or `current` when it named none the format reads.
fn versions_at(
    repository: &Repository,
    commit: &str,
    current: &str,
) -> Result<BTreeMap<String, u32>, Error> {
    let path = match declaration(repository, commit) {
        Ok(Some((_, canon))) => canon.path,
        Ok(None) | Err(Error::Refused(_)) => current.to_owned(),
        Err(err) => return Err(err),
    };
    match repository.tree(commit, &path) {
        Ok(tree) => Ok(report::pins(&tree)),
        Err(
            GitError::OutsideRoot { .. }
            | GitError::NotFound { .. }
            | GitError::NotDirectory { .. },
        ) => Ok(BTreeMap::new()),
        Err(err) => Err(err.into()),
    }
}

/// Read the adopter `declared` from its clone `<clones>/<name>`, at
/// `origin/<branch>` or, with no branch, `origin/HEAD`.
fn adopter(
    clones: Option<&Path>,
    search_path: Option<OsString>,
    declared: &config::Adopter,
    standards: &[Standard],
) -> Result<Adopter, Error> {
    let reference = declared.branch.as_ref().map_or_else(
        || "origin/HEAD".to_owned(),
        |branch| format!("origin/{branch}"),
    );
    // A name that is not one plain segment names no clone in `clones`.
    let plain = config::beneath(&declared.name) && !declared.name.contains('/');
    let clone = clones
        .filter(|_| plain)
        .map(|clones| clones.join(&declared.name));
    let entry = |commit: Option<String>, reading: Reading| Adopter {
        name: declared.name.clone(),
        clone: clone.clone(),
        reference: reference.clone(),
        commit,
        reading,
    };
    if clones.is_none() {
        return Ok(entry(None, Reading::Unread(Unread::NoClones)));
    }
    let Some(clone) = clone.clone() else {
        return Ok(entry(None, Reading::Unread(Unread::NotCloned)));
    };
    if !Worktree::new(clone.clone()).holds_git() {
        return Ok(entry(None, Reading::Unread(Unread::NotCloned)));
    }
    let repository = Repository::new(clone, search_path);
    let commit = match repository.commit(&reference) {
        Ok(commit) => commit,
        Err(GitError::RevUnknown { .. } | GitError::RevInvalid { .. }) => {
            return Ok(entry(None, Reading::Unread(Unread::RefUnavailable)));
        }
        Err(err) => return Err(err.into()),
    };
    let Some(adopt) = adopt_at(&repository, &commit)? else {
        return Ok(entry(Some(commit), Reading::Unread(Unread::NotAdopting)));
    };
    let vendored = vendored(&repository, &commit, &adopt, standards)?;
    Ok(entry(Some(commit), Reading::Read(vendored)))
}

/// The `[adopt]` table of `canon.toml` at `commit`; `None` when there is no
/// file, or no table the format reads.
fn adopt_at(repository: &Repository, commit: &str) -> Result<Option<Adopt>, Error> {
    let bytes = match repository.read(commit, CONFIG) {
        Ok(bytes) => bytes,
        Err(GitError::NotFound { .. } | GitError::NotRegular { .. }) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    Ok(String::from_utf8(bytes)
        .ok()
        .and_then(|text| config::parse(&text).ok())
        .and_then(|parsed| parsed.adopt))
}

/// The vendored copy `adopt` declares, at `commit`, against the canon's
/// `standards`.
fn vendored(
    repository: &Repository,
    commit: &str,
    adopt: &Adopt,
    standards: &[Standard],
) -> Result<Vendored, Error> {
    let files = match repository.tree(commit, &adopt.path) {
        Ok(files) => files,
        Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => Tree::default(),
        Err(err) => return Err(err.into()),
    };
    let block = match repository.read_followed(commit, &adopt.instruction_file) {
        Ok(bytes) => String::from_utf8(bytes).is_ok_and(|text| block::present_any(&text)),
        Err(
            GitError::NotFound { .. } | GitError::NotRegular { .. } | GitError::OutsideRoot { .. },
        ) => false,
        Err(err) => return Err(err.into()),
    };
    let integrity = integrity::check(&files, &adopt.path, &adopt.instruction_file, block);
    let (lock, recorded) = recorded(&files);
    Ok(Vendored {
        lock,
        pins: rule::pins(recorded, standards),
        integrity,
        block,
    })
}

/// The pins `files` records, and whether they come from a `canon.lock`.
fn recorded(files: &Tree) -> (bool, Vec<Recorded>) {
    if let Some(lock) = files.text(LOCK).and_then(|text| Lock::parse(&text).ok()) {
        let pins = lock
            .standard
            .into_iter()
            .map(|pin| Recorded {
                id: pin.id,
                version: pin.version,
                tree: Some(pin.tree).filter(|tree| !tree.is_empty()),
            })
            .collect();
        return (true, pins);
    }
    let pins = report::pins(files)
        .into_iter()
        .map(|(id, version)| Recorded {
            id,
            version,
            tree: None,
        })
        .collect();
    (false, pins)
}
