//! `upkeep`: read the canon at one commit from git objects, as `status`
//! does, so the pass and the count since the last one describe one commit;
//! then select each candidate kind whose sources are all present. A kind
//! with a source absent is not computed, never reported empty. Nothing is
//! written and nothing is run.

use super::rule::{self, Worded};
use super::{Candidate, CandidateKind, Error, Pass, RuleRef, Selection, Source};
use crate::app::status::read::{declaration, lint_at, upkeep};
use crate::composition::Ctx;
use crate::format::Tree;
use crate::format::index::{self, State};
use crate::format::rule::bullets;
use crate::format::standard_id;
use crate::git::{Error as GitError, Repository};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One live rule of the canon, with its index facts.
struct Live {
    /// The rule as a candidate names it.
    reference: RuleRef,
    /// Its bullet's text.
    text: String,
}

/// The pass over the canon at `rev` (default `HEAD`) in the repository at
/// `dir`, with the adopters' clones in `clones`.
pub(super) fn pass(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    rev: Option<&str>,
    clones: Option<&Path>,
) -> Result<Pass, Error> {
    let repository = Repository::new(dir.clone(), ctx.state().search_path().cloned());
    let commit = repository.commit(rev.unwrap_or("HEAD"))?;
    let Some((text, canon)) = declaration(&repository, &commit)? else {
        return Err(Error::NoCanon { dir, commit });
    };
    let report = lint_at(&repository, &commit, &text, &canon.path)?;
    let since = upkeep(&repository, &commit, &canon, &report)?;
    let tree = match repository.tree(&commit, &canon.path) {
        Ok(tree) => tree,
        Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => Tree::default(),
        Err(other) => return Err(other.into()),
    };
    let live = live(&tree);
    let mut absent = vec![Source::Inbox];
    if clones.is_none() {
        absent.push(Source::Adopters);
    }
    let kinds = CandidateKind::ALL
        .into_iter()
        .map(|kind| select(kind, &live, &absent))
        .collect();
    Ok(Pass {
        dir,
        commit,
        since: since.since,
        changes: since.changes,
        kinds,
    })
}

/// The candidates of `kind` among `live`, with the sources in `absent`
/// missing. Every kind but overlapping reads signals, and signals read the
/// inbox, which is not built yet, so only overlapping is computed: by
/// wording, which reads the canon alone. Its co-citation half reads the
/// adopters' commit messages and is left out.
fn select(kind: CandidateKind, live: &[Live], absent: &[Source]) -> Selection {
    if kind != CandidateKind::Overlapping {
        return Selection {
            kind,
            computed: false,
            missing: absent.to_vec(),
            candidates: Vec::new(),
        };
    }
    let worded: Vec<Worded> = live
        .iter()
        .map(|rule| Worded {
            standard: rule.reference.standard.clone(),
            number: rule.reference.number,
            text: rule.text.clone(),
        })
        .collect();
    let find = |(standard, number): &(String, u32)| {
        live.iter()
            .find(|rule| rule.reference.standard == *standard && rule.reference.number == *number)
            .map(|rule| rule.reference.clone())
    };
    let candidates = rule::overlapping(&worded)
        .into_iter()
        .filter_map(|pair| {
            Some(Candidate::Pair {
                first: find(&pair.first)?,
                second: find(&pair.second)?,
                shared: pair.shared,
                union: pair.union,
            })
        })
        .collect();
    Selection {
        kind,
        computed: true,
        missing: vec![Source::Adopters],
        candidates,
    }
}

/// Every live rule in `tree`, the standards directory, in id then bullet
/// order: a bullet not retired, with a `live` entry in its standard's
/// `rules.toml`. A rule without an entry, or in a file that does not
/// parse, is left out, as `lint` reports it.
fn live(tree: &Tree) -> Vec<Live> {
    let mut directories: BTreeMap<String, String> = BTreeMap::new();
    for path in tree.files.keys() {
        if let Some((directory, _)) = path.split_once('/')
            && let Some(id) = standard_id(directory)
        {
            directories
                .entry(id)
                .or_insert_with(|| directory.to_owned());
        }
    }
    let mut found = Vec::new();
    for (id, directory) in directories {
        let text = tree
            .text(&format!("{directory}/{id}.md"))
            .unwrap_or_default();
        let facts = tree
            .text(&format!("{directory}/rules.toml"))
            .and_then(|text| index::parse(&text).ok())
            .unwrap_or_default();
        for bullet in bullets(&text) {
            let Some(entry) = facts.get(&bullet.number) else {
                continue;
            };
            if bullet.retired || entry.state != State::Live {
                continue;
            }
            found.push(Live {
                reference: RuleRef {
                    standard: id.clone(),
                    number: bullet.number,
                    check: entry.check,
                    origin: entry.origin,
                },
                text: bullet.text,
            });
        }
    }
    found
}
