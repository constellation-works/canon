//! `init`: validate the declaration and every target in memory, then write
//! the template and `canon.toml`, the declaration last.

use super::{Error, Outcome};
use crate::composition::Ctx;
use crate::format::config;
use crate::worktree::{Mode, Worktree};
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

/// Start a canon named `name` in `root`, with its standards under `path`.
/// Nothing is written unless the declaration parses back to what was asked
/// and no target exists.
pub(super) fn create(
    _ctx: &Ctx<'_>,
    root: PathBuf,
    name: &str,
    path: Option<String>,
) -> Result<Outcome, Error> {
    let path = path.unwrap_or_else(|| DEFAULT_PATH.to_owned());
    if !config::beneath(&path) || path.contains(['"', '\\', '\n']) {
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
        return Err(Error::Invalid(format!("{name:?} is not a canon name")));
    }
    let template = format!("{path}/_template");
    let mut files: Vec<(String, &str)> = TEMPLATE
        .iter()
        .map(|(file, text)| (format!("{template}/{file}"), *text))
        .collect();
    files.push((CONFIG.to_owned(), declaration.as_str()));
    let worktree = Worktree::new(root.clone());
    for target in std::iter::once(&template).chain(files.iter().map(|(file, _)| file)) {
        if worktree.exists(target)? {
            return Err(Error::Exists {
                root,
                path: target.clone(),
            });
        }
    }
    worktree.create_dir(&template)?;
    for (file, text) in &files {
        worktree.write(file, text.as_bytes(), Mode::Plain)?;
    }
    Ok(Outcome::Created {
        root,
        path,
        files: files.into_iter().map(|(file, _)| file).collect(),
    })
}
