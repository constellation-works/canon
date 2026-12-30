//! `init`: validate the declaration and every target in memory, then write
//! the template and `canon.toml`, the declaration last.

use std::path::PathBuf;

use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::config;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

/// The template a new standard starts from, by file name.
const TEMPLATE: [(&str, &str); 5] = [
    ("STD-nn.md", include_str!("template/STD-nn.md")),
    ("why.md", include_str!("template/why.md")),
    ("checks.md", include_str!("template/checks.md")),
    ("exemplars.md", include_str!("template/exemplars.md")),
    ("CHANGELOG.md", include_str!("template/CHANGELOG.md")),
];

/// What this run created, so a failure can remove it.
struct Undo<'tree> {
    /// The working tree.
    worktree: &'tree Worktree,
    /// Whether the root itself was created.
    root: bool,
    /// The standards path, so the directories created for it can be pruned.
    standards: String,
    /// The outermost directory of the standards path that was created.
    created: Option<String>,
    /// The staging directory, until it is renamed.
    staged: Option<String>,
    /// The template directory, once it is in place.
    template: Option<String>,
}

impl Undo<'_> {
    /// Remove what was created, innermost first, and only that: the
    /// directories made for the standards path are pruned only while empty
    /// and the root only while empty, so a file a peer placed there during
    /// the run — a concurrent `canon.toml` above all — is kept. A removal
    /// that fails leaves the rest; the caller reports the failure that
    /// started it.
    fn run(&mut self) {
        for dir in [self.staged.take(), self.template.take()]
            .into_iter()
            .flatten()
        {
            self.worktree.remove_dir(&dir).ok();
        }
        if let Some(created) = self.created.take() {
            let mut current = self.standards.clone();
            loop {
                self.worktree.prune_dir(&current).ok();
                if current == created {
                    break;
                }
                match current.rsplit_once('/') {
                    Some((parent, _)) => current = parent.to_owned(),
                    None => break,
                }
            }
        }
        if self.root {
            self.worktree.remove_empty_root().ok();
        }
    }
}

/// Start a canon named `name` in `root`, with its standards under `path`.
/// Nothing is written unless the name and path are ones the format accepts,
/// the root is a directory or missing, and no target exists. The template is
/// staged whole and renamed into place, then `canon.toml` is published
/// without replacing anything, so a declaration another writer placed after
/// the check is kept byte-for-byte and reported as a conflict; a failure on
/// the way removes only what this run created (STD-03 R4, R5, R6).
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
    let made_root = worktree.make_root()?;
    let mut undo = Undo {
        worktree: &worktree,
        root: made_root,
        standards: path.clone(),
        created: None,
        staged: None,
        template: None,
    };
    for target in std::iter::once(&template).chain(files.iter()) {
        let exists = if target == &template {
            worktree.exists_unlinked(target)?
        } else {
            worktree.exists(target)?
        };
        if exists {
            undo.run();
            return Err(Error::Exists {
                root,
                path: target.clone(),
            });
        }
    }
    let written = write(&mut undo, &path, &template, &declaration);
    if let Err(err) = written {
        undo.run();
        return Err(if let WorktreeError::Exists { path } = err {
            Error::Exists { root, path }
        } else {
            err.into()
        });
    }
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
    undo.created = worktree.create_dir(path)?;
    let staged = format!("{path}/.canon-init-{}.tmp", std::process::id());
    worktree.create_dir(&staged)?;
    undo.staged = Some(staged.clone());
    for (file, text) in TEMPLATE {
        worktree.write(&format!("{staged}/{file}"), text.as_bytes(), Mode::Plain)?;
    }
    worktree.rename_dir(&staged, template)?;
    undo.staged = None;
    undo.template = Some(template.to_owned());
    worktree.create(config::FILE, declaration.as_bytes(), Mode::Plain)
}
