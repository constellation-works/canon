//! `reindex`: read a format 2 canon, render each selected standard's
//! `INDEX.md` from its parts and `rules.toml`, lint what the canon would
//! then hold, and write the files that differ.

use super::{Error, Outcome, Standard, Status};
use crate::app::amend::{Canon, Write, open_canon_for};
use crate::composition::Ctx;
use crate::format::lint::{self, Severity};
use crate::format::{FileKind, cite, config, index, listing, part};
use std::path::PathBuf;

/// Rewrite the `INDEX.md` of `only` (`STD-nn`, any case, `std-2` read as
/// `STD-02`), or of every standard when `None`, in
/// the canon whose root is `dir`. A format 1 canon has no generated index,
/// so nothing is written for it. A canon whose files would then fail the
/// lint with an error it did not have is refused before a byte is written;
/// an index a newer generator number wrote is left alone, and one an older
/// number wrote is rewritten.
pub(super) fn write(ctx: &Ctx<'_>, dir: PathBuf, only: Option<&str>) -> Result<Outcome, Error> {
    let canon = open_canon_for(ctx, dir.clone(), None)?;
    let (directories, _) = canon.directories();
    let chosen: Vec<(String, String)> = match only {
        Some(text) => {
            let id = cite::standard_id(text).unwrap_or_else(|| text.to_owned());
            let directory = directories.get(&id).ok_or_else(|| {
                refused(
                    "unknown_standard",
                    format!("{text}: no such standard in {}", canon.path),
                )
            })?;
            vec![(id, directory.clone())]
        }
        None => directories.into_iter().collect(),
    };
    let mut standards = Vec::new();
    if canon.declaration.format < config::LATEST {
        // A format 1 canon has no generated index: each standard is
        // reported as having none, and nothing is written.
        for (id, directory) in chosen {
            standards.push(Standard {
                id,
                directory,
                status: Status::None,
            });
        }
        return Ok(Outcome::Reindexed {
            dir,
            standards,
            files: Vec::new(),
        });
    }
    let mut tree = canon.tree.clone();
    let mut files: Vec<Write> = Vec::new();
    for (id, directory) in chosen {
        let (status, fresh) = render(&canon, &id, &directory)?;
        if status == Status::Written {
            let name = format!("{directory}/{}", listing::FILE);
            let held = canon.tree.files.get(&name).map(|file| file.bytes.clone());
            tree = tree.with(&name, fresh.as_bytes());
            files.push((name, held, fresh.into_bytes()));
        }
        standards.push(Standard {
            id,
            directory,
            status,
        });
    }
    if !files.is_empty() {
        check_lint(&canon, &tree, &standards)?;
        canon.write(&files)?;
    }
    Ok(Outcome::Reindexed {
        dir,
        standards,
        files: files.iter().map(|(name, _, _)| canon.at(name)).collect(),
    })
}

/// What the standard's `INDEX.md` needs, and the text a fresh generation
/// gives.
fn render(canon: &Canon, id: &str, directory: &str) -> Result<(Status, String), Error> {
    let parts = part::parts(&canon.tree, directory, &format!("{id}.md"));
    let facts = canon
        .tree
        .text(&format!("{directory}/{}", index::FILE))
        .ok_or_else(|| {
            refused(
                "index_invalid",
                format!("{id}: rules.toml is missing, so the index cannot be generated"),
            )
        })?;
    let facts = index::parse_facts(&facts)
        .map_err(|reason| refused("index_invalid", format!("{id}: rules.toml: {reason}")))?;
    let fresh = listing::render(id, &parts, &facts);
    let name = format!("{directory}/{}", listing::FILE);
    let status = match canon.tree.files.get(&name) {
        None => {
            // A directory at the index path leaves no entry in the snapshot,
            // whose keys are files: without this check the missing entry
            // reads as a missing index and the later write fails with the
            // underlying `path_not_regular` instead of the documented
            // refusal.
            if canon.worktree.is_dir(&canon.at(&name))? {
                return Err(refused(
                    "layout_invalid",
                    format!("{id}: {} is not a regular file", listing::FILE),
                ));
            }
            Status::Written
        }
        Some(file) if file.kind == FileKind::Other => {
            return Err(refused(
                "layout_invalid",
                format!("{id}: {} is not a regular file", listing::FILE),
            ));
        }
        Some(file) => {
            let current = String::from_utf8_lossy(&file.bytes);
            match listing::generator(&current) {
                Some(number) if number > listing::GENERATOR => Status::Left,
                _ if current == fresh => Status::Current,
                _ => Status::Written,
            }
        }
    };
    Ok((status, fresh))
}

/// Refuse when the canon with the new indexes has an error in a standard
/// looked at that the canon as it is does not have.
fn check_lint(
    canon: &Canon,
    after: &crate::format::Tree,
    looked: &[Standard],
) -> Result<(), Error> {
    let held = lint::canon(&canon.config, &canon.tree).problems;
    let first = lint::canon(&canon.config, after)
        .problems
        .into_iter()
        .filter(|problem| problem.severity == Severity::Error)
        .filter(|problem| {
            looked
                .iter()
                .any(|standard| standard.id == problem.standard)
        })
        .find(|problem| !held.contains(problem));
    match first {
        None => Ok(()),
        Some(problem) => Err(refused(
            "canon_invalid",
            format!(
                "the reindexed {} would fail the canon lint, so nothing was written: {}",
                problem.standard, problem.message
            ),
        )),
    }
}

/// A refusal with `code`.
fn refused(code: &'static str, message: String) -> Error {
    Error::Refused { code, message }
}
