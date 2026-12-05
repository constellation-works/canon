//! `upkeep close`: append the line that closes a pass to `UPKEEP.md` in the
//! working tree, under amend's lock. The line counts what changed between
//! the last pass, the last commit that changed `UPKEEP.md`, and the working
//! tree, so it can go in the same commit as the pass's amends. Closing
//! again before that commit replaces the uncommitted line, so a pass gets
//! one line; any other uncommitted change to the file is refused.

use super::{Closed, Counts, Error, refused, rule};
use crate::app::amend::canon;
use crate::app::status::read::UPKEEP;
use crate::app::status::rule::changes;
use crate::composition::Ctx;
use crate::format::Tree;
use crate::format::index::{self, Index};
use crate::format::standard_id;
use crate::format::vendor::report;
use crate::git::{Error as GitError, Repository};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Close the pass of the canon in `dir`.
pub(super) fn close(ctx: &Ctx<'_>, dir: PathBuf) -> Result<Closed, Error> {
    let canon = canon::open(ctx, dir.clone())?;
    let repository = Repository::new(dir.clone(), ctx.state().search_path().cloned());
    if repository.is_shallow()? {
        return Err(refused(
            "shallow_clone",
            format!(
                "{}: a shallow clone's history stops at its graft, so the last pass cannot be found; fetch the whole history, then close",
                dir.display()
            ),
        ));
    }
    let head = repository.commit("HEAD")?;
    let committed = match repository.tree(&head, &canon.path) {
        Ok(tree) => tree.text(UPKEEP),
        Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => None,
        Err(other) => return Err(other.into()),
    };
    let before = canon.tree.text(UPKEEP);
    let Some(base) = rule::reclosed(committed.as_deref(), before.as_deref()) else {
        return Err(refused(
            "upkeep_uncommitted",
            format!(
                "{}: {} has changes other than one closing line since HEAD; commit or undo them, then close",
                dir.display(),
                canon.at(UPKEEP)
            ),
        ));
    };
    let since = repository.last_change(&head, &format!("{}/{UPKEEP}", canon.path))?;
    let then = match &since {
        None => Tree::default(),
        Some(pass) => match repository.tree(pass, &canon.path) {
            Ok(tree) => tree,
            Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => Tree::default(),
            Err(other) => return Err(other.into()),
        },
    };
    let counts = Counts {
        changes: changes(&report::pins(&canon.tree), &report::pins(&then)),
        ..rule::counted(&indexes(&then), &indexes(&canon.tree))
    };
    let date = ctx.now().date().to_string();
    let line = rule::line(&date, &counts);
    let after = match &base {
        None => format!("{}\n\n{line}\n", rule::HEADING),
        Some(text) if text.is_empty() || text.ends_with('\n') => format!("{text}{line}\n"),
        Some(text) => format!("{text}\n{line}\n"),
    };
    canon.write(&[(
        UPKEEP.to_owned(),
        before.map(String::into_bytes),
        after.into_bytes(),
    )])?;
    Ok(Closed {
        dir,
        file: canon.at(UPKEEP),
        line,
        counts,
    })
}

/// Each standard's parsed `rules.toml` in `tree`, by `STD-nn`; a file that
/// does not parse counts as none, as `lint` reports it.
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
