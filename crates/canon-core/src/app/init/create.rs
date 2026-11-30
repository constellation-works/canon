//! `init`: validate the declaration and every target in memory, then write
//! the template and `canon.toml`, the declaration last.

use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::config;
use crate::worktree::{Error as WorktreeError, Mode, Worktree};
use std::path::PathBuf;

/// The file a canon's root holds its declaration in.
const CONFIG: &str = "canon.toml";

/// The standards directory when none is named: the format's default.
const DEFAULT_PATH: &str = "docs/standards";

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
    /// The outermost directory of the standards path that was created.
    created: Option<String>,
    /// The staging directory, until it is renamed.
    staged: Option<String>,
    /// The template directory, once it is in place.
    template: Option<String>,
}

impl Undo<'_> {
    /// Remove what was created, innermost first. A removal that fails
    /// leaves the rest; the caller reports the failure that started it.
    fn run(&mut self) {
        for dir in [
            self.staged.take(),
            self.template.take(),
            self.created.take(),
        ]
        .into_iter()
        .flatten()
        {
            self.worktree.remove_dir(&dir).ok();
        }
        if self.root {
            self.worktree.remove_root().ok();
        }
    }
}

/// Start a canon named `name` in `root`, with its standards under `path`.
/// Nothing is written unless the name and path are ones the format accepts,
/// the root is a directory or missing, and no target exists. The template is
/// staged whole and renamed into place, then `canon.toml` is written; a
/// failure on the way removes what this run created (STD-03 R4, R5).
pub(super) fn create(
    _ctx: &Ctx<'_>,
    root: PathBuf,
    name: &str,
    path: Option<String>,
) -> Result<Outcome, Error> {
    if !config::valid_name(name) {
        return Err(Error::Invalid(config::name_rule(name)));
    }
    let path = path.unwrap_or_else(|| DEFAULT_PATH.to_owned());
    if !config::beneath(&path) || path.contains(['"', '\\']) {
        return Err(Error::Invalid(format!(
            "--path {path:?} must name a directory beneath the root"
        )));
    }
    let declaration = format!("[canon]\nformat = 1\nname = \"{name}\"\npath = \"{path}\"\n");
    let parsed =
        config::parse(&declaration).map_err(|refusal| Error::Invalid(refusal.message()))?;
    let same = parsed
        .canon
        .is_some_and(|canon| canon.name == name && canon.path == path);
    if !same {
        return Err(Error::Invalid(config::name_rule(name)));
    }
    let template = format!("{path}/_template");
    let mut files: Vec<String> = TEMPLATE
        .iter()
        .map(|(file, _)| format!("{template}/{file}"))
        .collect();
    files.push(CONFIG.to_owned());
    let worktree = Worktree::new(root.clone());
    let made_root = worktree.make_root()?;
    let mut undo = Undo {
        worktree: &worktree,
        root: made_root,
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
        return Err(err.into());
    }
    Ok(Outcome::Created { root, path, files })
}

/// Stage the template under `path`, rename it to `template`, then write the
/// declaration, recording each step in `undo`.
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
    worktree.write(CONFIG, declaration.as_bytes(), Mode::Plain)
}
