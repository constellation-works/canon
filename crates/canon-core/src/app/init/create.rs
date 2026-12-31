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

/// Roll back an uncommitted init using only entries this run created.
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
    /// The declaration was successfully published.
    committed: bool,
}

impl Undo<'_> {
    /// Remove unchanged files and prune empty owned directories from the
    /// inside out. Keep entries whose ownership or contents cannot be
    /// verified. The caller reports the failure that started the rollback.
    fn run(&mut self) {
        if self.worktree.root_private().ok().flatten().is_none()
            || self
                .root
                .as_ref()
                .is_some_and(|dir| !self.worktree.owns_dir(dir))
        {
            return;
        }
        if let Some(dir) = &self.template
            && self.worktree.owns_dir(dir)
        {
            for (name, file) in &self.files {
                self.worktree
                    .remove_created(&format!("{}/{name}", dir.path), file)
                    .ok();
            }
            self.worktree.prune_created_dir(dir);
        }
        for dir in self.created.iter().rev() {
            self.worktree.prune_created_dir(dir);
        }
        if let Some(dir) = &self.root {
            self.worktree.prune_created_dir(dir);
        }
    }
}

impl Drop for Undo<'_> {
    fn drop(&mut self) {
        if !self.committed {
            self.run();
        }
    }
}

/// Start a canon named `name` in `root`, with its standards under `path`.
/// Nothing is written unless the name and path are ones the format accepts,
/// the root is a directory or missing, and no target exists. The template is
/// staged whole and renamed into place, then `canon.toml` is published
/// without replacing anything, so a declaration another writer placed after
/// the check is kept byte-for-byte and reported as a conflict; a failure on
/// the way rolls back unchanged files and empty directories this run created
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
        committed: false,
    };
    for target in std::iter::once(&template).chain(files.iter()) {
        let exists = if target == &template {
            worktree.exists_unlinked(target)
        } else {
            worktree.exists(target)
        };
        if exists? {
            return Err(Error::Exists {
                root,
                path: target.clone(),
            });
        }
    }
    write(&mut undo, &path, &template, &declaration).map_err(|err| {
        if let WorktreeError::Exists { path } = err {
            Error::Exists {
                root: root.clone(),
                path,
            }
        } else {
            err.into()
        }
    })?;
    undo.committed = true;
    Ok(Outcome::Created { root, path, files })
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
