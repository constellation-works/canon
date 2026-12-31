//! `init`: validate the declaration and every target in memory, then write
//! the template and `canon.toml`, the declaration last.

use std::path::PathBuf;

use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::config;
use crate::worktree::{CreatedDir, CreatedFile, Error as WorktreeError, Mode, Worktree};

/// The template a new standard starts from, by file name.
const TEMPLATE: [(&str, &str); 5] = [
    ("STD-nn.md", include_str!("template/STD-nn.md")),
    ("why.md", include_str!("template/why.md")),
    ("checks.md", include_str!("template/checks.md")),
    ("exemplars.md", include_str!("template/exemplars.md")),
    ("CHANGELOG.md", include_str!("template/CHANGELOG.md")),
];

/// What an init created before it committed, so a failure can undo it.
struct Undo<'tree> {
    /// The working tree.
    worktree: &'tree Worktree,
    /// The root, when this run created it.
    root: Option<CreatedDir>,
    /// The directories created for the standards path, in creation order.
    created: Vec<CreatedDir>,
    /// The template directory under its staging or published name.
    template: Option<CreatedDir>,
    /// The files successfully staged, relative to the template directory.
    files: Vec<(&'static str, CreatedFile<'static>)>,
}

impl Undo<'_> {
    /// Roll back after `write` failed, and return the error to report:
    /// `write` itself when nothing is in the way of a retry, otherwise
    /// [`Error::Rollback`] with each failure and each entry to review.
    ///
    /// Only unchanged files and empty directories this run created are
    /// removed, from the inside out. An entry another writer changed or
    /// replaced is kept, which is no failure of the rollback.
    fn run(&self, write: Error) -> Error {
        let mut cleanup = Vec::new();
        let mut remaining = Vec::new();
        match self.root_kept() {
            Ok(true) => {
                self.undo_template(&mut cleanup, &mut remaining);
                for dir in self.created.iter().rev().chain(&self.root) {
                    if let Err(err) = self.worktree.prune_created_dir(dir) {
                        cleanup.push(err);
                        remaining.push(shown(&dir.path));
                    }
                }
            }
            Ok(false) => {}
            Err(err) => {
                cleanup.push(err);
                remaining.push(shown(""));
            }
        }
        if cleanup.is_empty() && remaining.is_empty() {
            return write;
        }
        Error::Rollback {
            write: Box::new(write),
            cleanup,
            remaining,
        }
    }

    /// Whether the root is still the directory this run wrote beneath.
    fn root_kept(&self) -> Result<bool, WorktreeError> {
        match self.worktree.root_private() {
            Ok(None) | Err(WorktreeError::Link { .. } | WorktreeError::NotDirectory { .. }) => {
                return Ok(false);
            }
            Ok(Some(_)) => {}
            Err(err) => return Err(err),
        }
        match &self.root {
            Some(dir) => self.worktree.owns_dir(dir),
            None => Ok(true),
        }
    }

    /// Remove the template directory, under either of its names, noting it
    /// in `remaining` when anything is still there: a retry refuses a
    /// `_template` it finds.
    fn undo_template(&self, cleanup: &mut Vec<WorktreeError>, remaining: &mut Vec<String>) {
        let Some(dir) = &self.template else {
            return;
        };
        match self.worktree.owns_dir(dir) {
            Ok(true) => {
                for (name, file) in &self.files {
                    match self
                        .worktree
                        .remove_created(&format!("{}/{name}", dir.path), file)
                    {
                        Ok(())
                        | Err(
                            WorktreeError::Changed { .. }
                            | WorktreeError::Link { .. }
                            | WorktreeError::NotRegular { .. },
                        ) => {}
                        Err(err) => cleanup.push(err),
                    }
                }
                if let Err(err) = self.worktree.prune_created_dir(dir) {
                    cleanup.push(err);
                }
            }
            Ok(false) => {}
            Err(err) => cleanup.push(err),
        }
        // What cannot be looked at may remain too.
        if self.worktree.exists(&dir.path).unwrap_or(true) {
            remaining.push(dir.path.clone());
        }
    }
}

/// `path` as an error names it, `.` for the root.
fn shown(path: &str) -> String {
    if path.is_empty() { "." } else { path }.to_owned()
}

/// Start a canon named `name` in `root`, with its standards under `path`.
/// Nothing is written unless the name and path are ones the format accepts,
/// the root is a directory or missing, and no target exists. The template is
/// staged whole and renamed into place, then `canon.toml` is published
/// without replacing anything, so a declaration another writer placed after
/// the check is kept byte-for-byte and reported as a conflict; a failure on
/// the way, one after either rename or link included, rolls back unchanged
/// files and empty directories this run created and reports what it could not
/// (STD-03 R4, R5, R6).
pub(super) fn create(
    _ctx: &Ctx<'_>,
    root: PathBuf,
    name: &str,
    path: Option<String>,
) -> Result<Outcome, Error> {
    let path = path.unwrap_or_else(|| config::DEFAULT_DIRECTORY.to_owned());
    let declaration = config::declaration(name, &path).map_err(Error::Invalid)?;
    let template = format!("{path}/_template");
    let mut files: Vec<String> = TEMPLATE
        .iter()
        .map(|(file, _)| format!("{template}/{file}"))
        .collect();
    files.push(config::FILE.to_owned());
    let worktree = Worktree::new(root.clone());
    let mut undo = Undo {
        worktree: &worktree,
        root: worktree.make_root_recording()?,
        created: Vec::new(),
        template: None,
        files: Vec::new(),
    };
    let written = vacant(&worktree, &template, &files)
        .and_then(|()| write(&mut undo, &path, &template, &declaration));
    match written {
        Ok(()) => Ok(Outcome::Created { root, path, files }),
        Err(WorktreeError::Exists { path }) => Err(undo.run(Error::Exists { root, path })),
        Err(err) => Err(undo.run(err.into())),
    }
}

/// Refuse with [`WorktreeError::Exists`] when anything is at `template` or
/// at one of `files`.
fn vacant(worktree: &Worktree, template: &str, files: &[String]) -> Result<(), WorktreeError> {
    let taken = |path: &str| {
        Err(WorktreeError::Exists {
            path: path.to_owned(),
        })
    };
    if worktree.exists_unlinked(template)? {
        return taken(template);
    }
    for file in files {
        if worktree.exists(file)? {
            return taken(file);
        }
    }
    Ok(())
}

/// Stage the template under `path`, rename it to `template`, then publish
/// the declaration without replacing anything there, recording each step in
/// `undo`.
fn write(
    undo: &mut Undo<'_>,
    path: &str,
    template: &str,
    declaration: &str,
) -> Result<(), WorktreeError> {
    let worktree = undo.worktree;
    worktree.create_dir_recording(path, &mut undo.created)?;
    let staged = format!("{path}/.canon-init-{}.tmp", std::process::id());
    let dir = undo
        .template
        .insert(worktree.create_new_dir_recording(staged)?);
    for (file, text) in TEMPLATE {
        let created = worktree.create_recording(
            &format!("{}/{file}", dir.path),
            text.as_bytes(),
            Mode::Plain,
        )?;
        undo.files.push((file, created));
    }
    worktree.rename_created_dir(dir, template)?;
    worktree.create(config::FILE, declaration.as_bytes(), Mode::Plain)
}
