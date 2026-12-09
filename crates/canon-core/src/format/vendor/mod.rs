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

/// Additional inputs for a format 2 generation.
pub(crate) struct Structure<'a> {
    pub(crate) canon: &'a super::config::Canon,
    pub(crate) binding: Adopt,
    pub(crate) profile: std::collections::BTreeSet<String>,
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
    generate(source, selected, trees, adopt, tool, None)
}

pub(crate) fn generate(
    source: &Source<'_>,
    selected: &[Selected],
    trees: &BTreeMap<String, String>,
    adopt: &Adopt,
    tool: &str,
    structure: Option<&Structure<'_>>,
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
    let mut readme = readme::text(source, &standards, adopt);
    let mut lock = lock::Lock::new(source, &standards, tool);
    let mut block = block::text(source.name, &standards, adopt)?;
    let mut scripts = std::collections::BTreeSet::new();
    if let Some(structure) = &structure {
        use super::{principle, vocabulary};
        let view = super::lint::view(structure.canon, source.tree);
        lock.format = 2;
        for (id, successors) in view.forward {
            let relocated = view.relocated.get(&id).cloned().unwrap_or_default();
            lock.forward.insert(
                id,
                lock::Forward {
                    successors,
                    relocated,
                },
            );
        }
        lock.renumbering = structure.canon.renumbering.as_ref().map(|renumbering| {
            let until = structure.canon.retired.iter();
            lock::Renumbered {
                date: renumbering.date.clone(),
                map: renumbering.map.clone(),
                until: until
                    .filter_map(|entry| Some((entry.id.clone(), entry.until?)))
                    .collect(),
            }
        });
        let principles = source
            .tree
            .text(principle::FILE)
            .map(|text| principle::parse(&text).0);
        if let Some(active) = principles.filter(|item| item.status.as_deref() == Some("active")) {
            lock.principles = Some(lock::PrinciplesPin {
                version: active
                    .version
                    .ok_or_else(|| Refusal::Invalid("principles have no version".into()))?,
                tree: trees.get(principle::DIRECTORY).cloned().unwrap_or_default(),
            });
        }
        for (path, file) in &source.tree.files {
            if path == vocabulary::FILE
                || (lock.principles.is_some() && path.starts_with("principles/"))
            {
                if file.kind == FileKind::Other {
                    return Err(Refusal::Invalid(format!("{path} is not a regular file")));
                }
                files.files.insert(path.clone(), file.clone());
            }
        }
        let profile = structure
            .profile
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let mut details = format!("Profile: [{profile}]\n");
        if let Some(pin) = &lock.principles {
            let up = block::up(&adopt.instruction_file);
            details.push_str(&format!(
                "Principles v{version}: [{file}]({up}{path}/{file})\n",
                version = pin.version,
                file = principle::FILE,
                path = adopt.path
            ));
        }
        block = block.replace(
            &format!("\n{}", block::END),
            &format!("\n{details}{}", block::END),
        );
        readme.push_str(&format!("\nProfile: [{profile}]\n"));
        if let Some(pin) = &lock.principles {
            readme.push_str(&format!(
                "Principles v{}: [principles.md]({})\n",
                pin.version,
                principle::FILE
            ));
        }
        for standard in &standards {
            let names = index_and_checks(
                source.tree,
                standard,
                &structure.binding,
                &structure.profile,
                &mut files,
                &mut scripts,
            )?;
            let dir = &standard.directory;
            let id = &standard.id;
            readme.push_str(&format!("- {id}: {names}\n"));
            let target = format!("{}/{dir}/{id}.md", adopt.path);
            block = block.replace(&format!("[{target}]"), &format!("[{id}.md]"));
        }
        for decline in &adopt.declined {
            let key = decline
                .subgroup
                .as_ref()
                .map_or_else(String::new, |key| format!("/{key}"));
            readme.push_str(&format!(
                "- Declined {}{key}: {}\n",
                decline.standard, decline.reason
            ));
        }
        readme.push_str(&format!(
            "\n{} deviations recorded in canon.toml.\n",
            adopt.deviation.len()
        ));
    }
    let lock = lock.text();
    let script = if let Some(structure) = structure {
        check::selected(adopt, &block, &lock, &scripts, &structure.profile)
    } else {
        check::script(&adopt.path, &adopt.instruction_file, &block, &lock)
    };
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

/// Generate the standard's full index and collect the portable checks of binding parts.
fn index_and_checks(
    tree: &Tree,
    standard: &Standard,
    adopt: &Adopt,
    profile: &std::collections::BTreeSet<String>,
    files: &mut Tree,
    scripts: &mut std::collections::BTreeSet<String>,
) -> Result<String, Refusal> {
    use super::{index, listing, part};
    let dir = &standard.directory;
    let id = &standard.id;
    let parts = part::parts(tree, dir, &format!("{id}.md"));
    let facts = tree
        .text(&format!("{dir}/rules.toml"))
        .ok_or_else(|| Refusal::Invalid(format!("{dir}/rules.toml is missing")))?;
    let facts = index::parse_facts(&facts).map_err(Refusal::Invalid)?;
    let listing = listing::render(id, &parts, &facts);
    files
        .files
        .insert(format!("{dir}/INDEX.md"), regular(listing.into_bytes()));
    let common_binds = parts
        .first()
        .is_some_and(|part| part::applies(part, id, adopt, profile));
    let applicable: Vec<_> = parts
        .iter()
        .filter(|part| common_binds && part::applies(part, id, adopt, profile))
        .collect();
    let names = applicable
        .iter()
        .map(|part| part.name())
        .collect::<Vec<_>>()
        .join(", ");
    for part in applicable {
        for rule in &part.rules {
            if let Some(entry) = facts.rules.get(&rule.number)
                && entry.state == index::State::Live
                && entry.check == index::Check::Portable
                && let Some(script) = &entry.script
            {
                let path = format!("{dir}/{script}");
                if !script
                    .strip_prefix("checks/")
                    .is_some_and(|name| !name.contains('/') && name.ends_with(".sh"))
                    || !super::config::beneath(script)
                    || !files.files.contains_key(&path)
                {
                    return Err(Refusal::Invalid(format!(
                        "{id} §R{} names an invalid script {script:?}",
                        rule.number
                    )));
                }
                scripts.insert(path);
            }
        }
    }
    Ok(names)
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
