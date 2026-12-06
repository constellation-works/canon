//! `health`: read the canon at one commit from git objects, as `status`
//! does, so every reading describes one commit; the history of its
//! `rules.toml` files for the rule changes; each adopter's `[adopt]` at its
//! clone's ref for its gates; and the canon's inbox items from the store.
//! A reading whose source is missing at run time is unavailable with its
//! reason. Nothing is written and nothing is run.

use super::rule::{self, Change};
use super::{Adopter, Error, Health, Reading, Unread, Upkeep};
use crate::app::inbox::{self, Filter};
use crate::app::status::read::{Located, UPKEEP, declaration, lint_at, locate, upkeep};
use crate::composition::Ctx;
use crate::format::foresight::{self, FILE as FORESIGHT};
use crate::format::index::{self, Index};
use crate::format::{Tree, config, rule as releases, standard_id};
use crate::git::{Error as GitError, Repository};
use canon_store::contract::Item;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use time::Date;

/// Every reading of the canon at `rev` (default `HEAD`) in the repository
/// at `dir`, with the adopters' clones in `clones`.
pub(super) fn read(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    rev: Option<&str>,
    clones: Option<&Path>,
) -> Result<Health, Error> {
    let search_path = ctx.state().search_path().cloned();
    let repository = Repository::new(dir.clone(), search_path.clone());
    let commit = repository.commit(rev.unwrap_or("HEAD"))?;
    let Some((text, canon)) = declaration(&repository, &commit)? else {
        return Err(Error::NoCanon { dir, commit });
    };
    let report = lint_at(&repository, &commit, &text, &canon.path)?;
    let due = upkeep(&repository, &commit, &canon, &report)?;
    let tree = match repository.tree(&commit, &canon.path) {
        Ok(tree) => tree,
        Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => Tree::default(),
        Err(other) => return Err(other.into()),
    };
    let facts = indexes(&tree);
    let now = ctx.now();
    let adopters = match clones {
        Some(clones) => Reading::Available(adopters(&canon.adopter, clones, &search_path, &facts)),
        None => Reading::Unavailable("no_clones"),
    };
    let (inbox_bad, items) = match items(ctx, &canon.name, &dir) {
        Ok((bad, items)) => (Some(bad), Reading::Available(items)),
        Err(reason) => (None, Reading::Unavailable(reason)),
    };
    let corrections = map(&items, |items| rule::corrections(items, now));
    let dated = dated(&tree);
    let by_rule = map(&items, |items| rule::by_rule(items, &dated));
    let changes = match history(&repository, &commit, &canon.path) {
        Ok(changed) => Reading::Available(rule::changes(&facts, &changed, now.date())),
        Err(reason) => Reading::Unavailable(reason),
    };
    let last = match tree.text(UPKEEP) {
        None => Reading::Unavailable("no_pass"),
        Some(text) => rule::last_pass(&text).map_or(
            Reading::Unavailable("upkeep_line_invalid"),
            Reading::Available,
        ),
    };
    let foresight = match tree.text(FORESIGHT) {
        None => Reading::Unavailable("no_foresight"),
        Some(text) => match foresight::parse(&text) {
            Ok(answers) => {
                let listed: Vec<String> = foresight::question::questions()
                    .into_iter()
                    .map(|question| question.id)
                    .collect();
                Reading::Available(rule::foresight(&listed, &answers))
            }
            Err(_) => Reading::Unavailable("foresight_invalid"),
        },
    };
    Ok(Health {
        dir,
        commit,
        rules: rule::counts(&facts, &canon.budget),
        checks: rule::checks(&facts),
        adopters,
        origins: rule::origins(&facts),
        inbox_bad,
        corrections,
        by_rule,
        changes,
        upkeep: Upkeep { due, last },
        foresight,
    })
}

/// `reading`'s value mapped by `with`, or its reason.
fn map<T, U>(reading: &Reading<T>, with: impl FnOnce(&T) -> U) -> Reading<U> {
    match reading {
        Reading::Available(value) => Reading::Available(with(value)),
        Reading::Unavailable(reason) => Reading::Unavailable(reason),
    }
}

/// The canon's inbox items in every state, with the count of rows that
/// could not be read; or why the inbox is unavailable: `inbox_unused`
/// when there is none (no command backend and no store database), else
/// the store's or the backend's code. It fails open: only the
/// inbox readings are lost.
fn items(ctx: &Ctx<'_>, canon: &str, dir: &Path) -> Result<(usize, Vec<Item>), &'static str> {
    if inbox::unused(ctx.state()).map_err(|err| err.code())? {
        return Err("inbox_unused");
    }
    let filter = Filter {
        canon: Some(canon.to_owned()),
        dir: dir.to_path_buf(),
        kind: None,
        state: None,
        all: true,
    };
    let listed = inbox::list(ctx, &filter).map_err(|err| err.code())?;
    Ok((listed.bad.len(), listed.items))
}

/// Each declared adopter's gates, read from its `[adopt]` at its clone's
/// ref, or why it was not read.
fn adopters(
    declared: &[config::Adopter],
    clones: &Path,
    search_path: &Option<OsString>,
    facts: &BTreeMap<String, Index>,
) -> Vec<Adopter> {
    declared
        .iter()
        .map(|adopter| {
            let Located { commit, found, .. } = locate(Some(clones), search_path.clone(), adopter);
            let gates = match (found, commit) {
                (Ok((_, adopt)), Some(_)) => Ok(rule::gates(facts, &adopt)),
                (Ok(_), None) => Err(Unread::RefUnavailable),
                (Err(why), _) => Err(why),
            };
            Adopter {
                name: adopter.name.clone(),
                gates,
            }
        })
        .collect()
}

/// Each standard's parsed `rules.toml` in `tree`, the standards directory,
/// by `STD-nn`; a file that does not parse counts as none, as `lint`
/// reports it.
fn indexes(tree: &Tree) -> BTreeMap<String, Index> {
    tree.files
        .keys()
        .filter_map(|path| {
            let (directory, file) = path.split_once('/')?;
            (file == "rules.toml").then_some(())?;
            let id = standard_id(directory)?;
            let parsed = index::parse(&tree.text(path)?).ok()?;
            Some((id, parsed))
        })
        .collect()
}

/// The date of each standard's version, from its `CHANGELOG.md` in
/// `tree`, by `(STD-nn, v)`; a version with no date is left out.
fn dated(tree: &Tree) -> BTreeMap<(String, u32), Date> {
    let mut found = BTreeMap::new();
    for path in tree.files.keys() {
        let Some((directory, "CHANGELOG.md")) = path.split_once('/') else {
            continue;
        };
        let (Some(id), Some(text)) = (standard_id(directory), tree.text(path)) else {
            continue;
        };
        for release in releases::releases(&text) {
            if let Some(date) = release.date.as_deref().and_then(rule::day) {
                found.insert((id.clone(), release.version), date);
            }
        }
    }
    found
}

/// The normative changes [`changed`] finds, or why the history cannot be
/// walked: `shallow_clone`, whose history stops at a graft, or git's own
/// code. It fails open: only the rule changes are lost.
fn history(
    repository: &Repository,
    commit: &str,
    path: &str,
) -> Result<BTreeMap<Change, String>, &'static str> {
    if repository.is_shallow().map_err(|err| err.code())? {
        return Err("shallow_clone");
    }
    changed(repository, commit, path).map_err(|err| err.code())
}

/// Every normative change the history of the standards directory `path`
/// up to `commit` recorded: each `(STD-nn, n, version)` a `rules.toml`
/// held as `changed`, with its date.
fn changed(
    repository: &Repository,
    commit: &str,
    path: &str,
) -> Result<BTreeMap<Change, String>, GitError> {
    let mut found = BTreeMap::new();
    for past in repository.commits(commit, path)? {
        let tree = match repository.tree(&past, path) {
            Ok(tree) => tree,
            Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => continue,
            Err(other) => return Err(other),
        };
        for (id, index) in indexes(&tree) {
            for (number, entry) in index {
                if let Some(change) = entry.changed {
                    found
                        .entry((id.clone(), number, change.version))
                        .or_insert(change.date);
                }
            }
        }
    }
    Ok(found)
}
