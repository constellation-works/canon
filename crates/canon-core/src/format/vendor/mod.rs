//! What `canon sync` writes under an adopter's `path`, as pure functions.
//!
//! The vendored copy of a canon commit (design §5.2): a byte copy of each
//! adopted standard and of `instructions/`, the generated `README.md`,
//! `canon.lock`, `check.sh` ([`check`]) and `SHA256SUMS`, and the managed
//! block in the instruction file ([`block`]); [`integrity`] judges a copy
//! as its `check.sh` does, and [`distance`] measures a pin against the
//! canon. [`report`] says what a sync
//! changed for its reader: the changelog entries between the pins, the
//! check scripts added or changed, the deviations whose rule changed.
//! Nothing here reads a file or runs anything; the same inputs give the
//! same bytes.

pub mod block;

pub mod check;

pub mod distance;

pub mod integrity;

pub mod lock;

pub mod readme;

pub mod report;

mod checksum;

use super::config::Adopt;
use super::{File, FileKind, Tree, frontmatter, standard_id};
use std::collections::BTreeMap;

/// The file `canon.lock` is written to, under `path`.
pub const LOCK: &str = "canon.lock";

/// The generated check script, under `path`.
pub const CHECK: &str = "check.sh";

/// The digests of every other vendored file, under `path`.
pub const SUMS: &str = "SHA256SUMS";

/// The generated README, under `path`.
pub const README: &str = "README.md";

/// The directory of a canon's agent instructions, at its `path` and under
/// an adopter's.
pub const INSTRUCTIONS: &str = "instructions";

/// The root files of the layout the umbrella vendored before format 1: its
/// task instructions, which format 1 keeps in `instructions/`.
pub const LEGACY_ROOT_FILES: [&str; 3] = ["task-implement.md", "task-review.md", "task-pilot.md"];

/// The canon commit a sync vendors from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source<'a> {
    /// The canon's URL, as the declaration names it.
    pub url: &'a str,
    /// The canon's name, from its `[canon]` table at the commit.
    pub name: &'a str,
    /// The full commit id.
    pub commit: &'a str,
    /// The files under the canon's `path` at the commit.
    pub tree: &'a Tree,
}

/// One adopted standard, as found in the canon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    /// `STD-nn`.
    pub id: String,
    /// Its directory, `STD-nn-<slug>`.
    pub directory: String,
}

/// One standard as vendored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standard {
    /// `STD-nn`.
    pub id: String,
    /// Its directory, `STD-nn-<slug>`.
    pub directory: String,
    /// Its version at the commit.
    pub version: u32,
    /// Its frontmatter title.
    pub title: String,
    /// The git tree id of its directory at the commit.
    pub tree: String,
}

/// What a sync writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vendored {
    /// The vendored standards, by id number.
    pub standards: Vec<Standard>,
    /// Every file under `path`, keyed relative to it.
    pub files: Tree,
    /// The managed block, ending in a newline.
    pub block: String,
}

/// Why the canon commit cannot be vendored as declared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A declared id was retired by the canon.
    Retired {
        /// The retired id.
        id: String,
        /// Its successor, when one is recorded.
        into: Option<String>,
    },
    /// A declared id has no directory in the canon.
    Unknown {
        /// The id.
        id: String,
        /// The ids the canon has.
        available: Vec<String>,
    },
    /// A declared id names more than one directory.
    Ambiguous {
        /// The id.
        id: String,
        /// The directories.
        directories: Vec<String>,
    },
    /// A standard in the canon is not one the format reads.
    Invalid(String),
}

impl Refusal {
    /// A stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Retired { .. } => "standard_retired",
            Self::Unknown { .. } => "standard_unknown",
            Self::Ambiguous { .. } => "standard_ambiguous",
            Self::Invalid(_) => "canon_invalid",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Retired { id, into } => match into {
                Some(successor) => format!("{id} is retired; its successor is {successor}"),
                None => format!("{id} is retired and has no successor"),
            },
            Self::Unknown { id, available } => {
                let shown = if available.is_empty() {
                    "none".to_owned()
                } else {
                    available.join(", ")
                };
                format!("{id} is not in the canon at this commit (it has: {shown})")
            }
            Self::Ambiguous { id, directories } => {
                format!("{id} names several directories: {}", directories.join(", "))
            }
            Self::Invalid(reason) => reason.clone(),
        }
    }
}

/// The directory of each id in `ids` among the canon's standards, in id
/// order.
///
/// # Errors
///
/// [`Refusal::Unknown`] or [`Refusal::Ambiguous`] for the first id that
/// names no directory, or more than one.
pub fn select(tree: &Tree, ids: &[String]) -> Result<Vec<Selected>, Refusal> {
    let mut by_id: BTreeMap<(u32, String), Vec<String>> = BTreeMap::new();
    for path in tree.files.keys() {
        let Some((directory, _)) = path.split_once('/') else {
            continue;
        };
        if let Some(id) = standard_id(directory) {
            let dirs = by_id.entry((number(&id), id)).or_default();
            if !dirs.iter().any(|known| known == directory) {
                dirs.push(directory.to_owned());
            }
        }
    }
    let mut wanted: Vec<&String> = ids.iter().collect();
    wanted.sort_by_key(|id| (number(id), (*id).clone()));
    wanted.dedup();
    let mut selected = Vec::with_capacity(wanted.len());
    for id in wanted {
        let Some(directories) = by_id.get(&(number(id), id.clone())) else {
            return Err(Refusal::Unknown {
                id: id.clone(),
                available: by_id.keys().map(|(_, known)| known.clone()).collect(),
            });
        };
        let [directory] = directories.as_slice() else {
            return Err(Refusal::Ambiguous {
                id: id.clone(),
                directories: directories.clone(),
            });
        };
        selected.push(Selected {
            id: id.clone(),
            directory: directory.clone(),
        });
    }
    Ok(selected)
}

/// Everything a sync writes for `selected` from `source`, with `trees`
/// giving each selected directory's git tree id, for the declaration
/// `adopt` and the tool `tool` (`canon <version>`).
///
/// # Errors
///
/// [`Refusal::Invalid`] when a selected standard holds a link or a
/// submodule, has no rules file, or its version or title is not one the
/// format reads.
pub fn vendor(
    source: &Source<'_>,
    selected: &[Selected],
    trees: &BTreeMap<String, String>,
    adopt: &Adopt,
    tool: &str,
) -> Result<Vendored, Refusal> {
    let mut files = Tree::default();
    let mut standards = Vec::with_capacity(selected.len());
    for chosen in selected {
        let standard = copy(source.tree, chosen, &mut files)?;
        let tree = trees.get(&chosen.directory).cloned().unwrap_or_default();
        standards.push(Standard { tree, ..standard });
    }
    let prefix = format!("{INSTRUCTIONS}/");
    for (path, file) in &source.tree.files {
        if path.starts_with(&prefix) && file.kind != FileKind::Other {
            files.files.insert(path.clone(), file.clone());
        }
    }
    let readme = readme::text(source, &standards, adopt);
    let lock = lock::Lock::new(source, &standards, tool).text();
    let block = block::text(source.name, &standards, adopt)?;
    let script = check::script(&adopt.path, &adopt.instruction_file, &block);
    files
        .files
        .insert(README.to_owned(), regular(readme.into_bytes()));
    files
        .files
        .insert(LOCK.to_owned(), regular(lock.into_bytes()));
    files.files.insert(
        CHECK.to_owned(),
        File {
            kind: FileKind::Executable,
            bytes: script.into_bytes(),
        },
    );
    let sums = checksum::text(&files);
    files
        .files
        .insert(SUMS.to_owned(), regular(sums.into_bytes()));
    Ok(Vendored {
        standards,
        files,
        block,
    })
}

/// Copy one standard's directory into `files` and read its version and
/// title.
fn copy(tree: &Tree, chosen: &Selected, files: &mut Tree) -> Result<Standard, Refusal> {
    let prefix = format!("{}/", chosen.directory);
    for (path, file) in &tree.files {
        if !path.starts_with(&prefix) {
            continue;
        }
        if file.kind == FileKind::Other {
            return Err(Refusal::Invalid(format!(
                "{path} in the canon is a link or a submodule; a standard holds regular files"
            )));
        }
        files.files.insert(path.clone(), file.clone());
    }
    let rules = format!("{}/{}.md", chosen.directory, chosen.id);
    let text = tree.text(&rules).ok_or_else(|| {
        Refusal::Invalid(format!(
            "{} in the canon has no {}.md",
            chosen.directory, chosen.id
        ))
    })?;
    let fields = frontmatter::fields(&text);
    let version = fields
        .get("version")
        .and_then(|raw| frontmatter::positive(raw))
        .ok_or_else(|| {
            Refusal::Invalid(format!(
                "{rules} in the canon has no positive integer version"
            ))
        })?;
    let title = fields
        .get("title")
        .filter(|title| !title.is_empty())
        .cloned()
        .ok_or_else(|| Refusal::Invalid(format!("{rules} in the canon has no title")))?;
    Ok(Standard {
        id: chosen.id.clone(),
        directory: chosen.directory.clone(),
        version,
        title,
        tree: String::new(),
    })
}

/// A regular file holding `bytes`.
fn regular(bytes: Vec<u8>) -> File {
    File {
        kind: FileKind::Regular,
        bytes,
    }
}

/// The number of an id `STD-nn`, for ordering; `u32::MAX` when it has none.
fn number(id: &str) -> u32 {
    id.get(4..)
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
