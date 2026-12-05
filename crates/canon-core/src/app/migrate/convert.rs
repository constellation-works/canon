//! `migrate`: read the standards, build every `rules.toml` and the
//! declaration in memory, lint the result, and only then write: the indexes
//! first, `canon.toml` last.

use super::{Error, Outcome, Standard, rule};
use crate::composition::Ctx;
use crate::format::config;
use crate::format::lint::{self, Severity};
use crate::worktree::{Error as WorktreeError, Mode, Worktree};
use std::path::PathBuf;

/// The file a canon's root holds its declaration in.
const CONFIG: &str = "canon.toml";

/// The standards directory when none is named: the format's default.
const DEFAULT_PATH: &str = "docs/standards";

/// The facts index each standard gains.
const INDEX: &str = "rules.toml";

/// Migrate the canon in `root`, named `name`, with its standards under
/// `path`. Nothing is written when the name or path is refused, a target is
/// already there, no standard is found, or the migrated canon would not
/// pass `lint`; a failure while writing removes what this run wrote when
/// cleanup succeeds, and reports cleanup failures alongside the write
/// failure, including a linked file that could not be removed (STD-03 R4,
/// R5).
pub(super) fn convert(
    _ctx: &Ctx<'_>,
    root: PathBuf,
    name: &str,
    path: Option<String>,
) -> Result<Outcome, Error> {
    let path = path.unwrap_or_else(|| DEFAULT_PATH.to_owned());
    let declaration = config::declaration(name, &path).map_err(Error::Invalid)?;
    let worktree = Worktree::new(root.clone());
    if worktree.exists(CONFIG)? {
        return Err(Error::Exists {
            root,
            path: CONFIG.to_owned(),
        });
    }
    let tree = match worktree.tree(&path) {
        Ok(tree) => tree,
        Err(WorktreeError::NotFound { .. }) => return Err(Error::NoStandards { root, path }),
        Err(other) => return Err(other.into()),
    };
    let migrated = rule::standards(&tree);
    if migrated.is_empty() {
        return Err(Error::NoStandards { root, path });
    }
    let mut after = tree.clone();
    for standard in &migrated {
        let at = format!("{}/{INDEX}", standard.directory);
        if tree.files.contains_key(&at) {
            return Err(Error::Exists {
                root,
                path: format!("{path}/{at}"),
            });
        }
        after = after.with(&at, standard.index.as_bytes());
    }
    let report = lint::canon(&declaration, &after);
    if report.failed() {
        let errors = report
            .problems
            .iter()
            .filter(|problem| problem.severity == Severity::Error)
            .count();
        return Err(Error::Unclean {
            root,
            errors,
            report,
        });
    }
    let mut written: Vec<String> = Vec::new();
    let result = write(&worktree, &path, &migrated, &declaration, &mut written);
    if let Err(write_error) = result {
        let (write_error, undo_cleanup, undo_remaining) = write_error.into_create_undo();
        let mut cleanup_errors = Vec::new();
        let mut remaining = Vec::new();
        for file in written.iter().rev() {
            if let Err(error) = worktree.remove_file(file) {
                remaining.push(file.clone());
                cleanup_errors.push(error);
            }
        }
        cleanup_errors.extend(undo_cleanup);
        remaining.extend(undo_remaining);
        if cleanup_errors.is_empty() {
            return Err(write_error.into());
        }
        return Err(Error::Rollback {
            write: write_error,
            cleanup: cleanup_errors,
            remaining,
        });
    }
    let standards = migrated
        .into_iter()
        .map(|standard| Standard {
            id: standard.id,
            directory: standard.directory,
            counts: standard.counts,
        })
        .collect();
    Ok(Outcome::Migrated {
        root,
        path,
        standards,
        files: written,
    })
}

/// Create each standard's index, then the declaration, recording each file
/// in `written`. A file that appeared since the read is refused, never
/// replaced, and so never removed by the undo. A file this call linked and
/// could not remove is not recorded here; that failure is reported on the
/// error.
fn write(
    worktree: &Worktree,
    path: &str,
    migrated: &[rule::Migrated],
    declaration: &str,
    written: &mut Vec<String>,
) -> Result<(), WorktreeError> {
    let targets = migrated
        .iter()
        .map(|standard| {
            (
                format!("{path}/{}/{INDEX}", standard.directory),
                standard.index.as_str(),
            )
        })
        .chain(std::iter::once((CONFIG.to_owned(), declaration)));
    for (target, text) in targets {
        worktree.create(&target, text.as_bytes(), Mode::Plain)?;
        written.push(target);
    }
    Ok(())
}
