//! `sync`: read the declaration, stamp what a sync writes, read the canon
//! at one commit from git objects, compute every file in memory and ask the
//! source for the commit, all without the worktree lock; then, under it,
//! refuse if the stamp changed, and write: the vendored files that changed,
//! the removal of what sync owns and no longer vendors, and the managed
//! block. Unchanged files are left alone, so a second run changes nothing.
//! A preview takes the lock shared, refuses on the same comparison, and
//! stops there.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::{Effect, Error, Outcome, Pinned, Refusal, Retirement};
use crate::app::fetch;
use crate::app::fetch::declared;
use crate::composition::{Ctx, State};
use crate::format::adopt::code::CONFIG_INVALID;
use crate::format::lint::adopter;
use crate::format::vendor::lock::Lock;
use crate::format::vendor::lock::Pin;
use crate::format::vendor::{
    self, INSTRUCTIONS, LEGACY_ROOT_FILES, SUMS, Selected, Source, Vendored, block, incoming,
    report,
};
use crate::format::vocabulary::FILE;
use crate::format::{FileKind, Tree, adopt, config, lint, principle, standard_id, vocabulary};
use crate::git::mirror::{DEFAULT_REV, Mirror};
use crate::git::{Error as GitError, Repository, mirror};
use crate::worktree::{Error as WorktreeError, Mode, Stamp, Worktree};

#[cfg(test)]
thread_local! {
    static AFTER_OBSERVATION: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn install_after_observation(probe: impl FnOnce() + 'static) {
    AFTER_OBSERVATION.with(|slot| slot.set(Some(Box::new(probe))));
}

/// The tool that writes a lock.
const TOOL: &str = concat!("canon ", env!("CARGO_PKG_VERSION"));

/// The canon commit read, with its name and files.
struct Read {
    commit: String,
    canon: config::Canon,
    removed_ids: Vec<String>,
    tree: Tree,
    selected: Vec<Selected>,
    trees: BTreeMap<String, String>,
}

/// A canon commit's `[canon]` table and files.
pub(crate) struct Head {
    /// The full commit id.
    pub(crate) commit: String,
    /// The declaration, including the forwarding records of retired standards.
    pub(crate) canon: config::Canon,
    /// The files under that directory.
    pub(crate) tree: Tree,
}

impl Head {
    /// Read the recorded commit without fetching. An absent object or an
    /// older canon without parts cannot establish inapplicable drift.
    pub(crate) fn pinned(repository: &Repository, lock: &Lock) -> Option<Self> {
        let commit = &lock.canon.commit;
        if lock.format != 2
            || !matches!(commit.len(), 40 | 64)
            || !commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        let pinned = head(repository, commit).ok()?;
        (pinned.canon.format == 2).then_some(pinned)
    }

    /// Confirm the locked tree belongs to this commit before comparing obligations.
    pub(crate) fn same_binding(
        &self,
        repository: &Repository,
        pin: &Pin,
        current: &Tree,
        adopt: &config::Adopt,
        names: &[String],
    ) -> bool {
        let Ok(selected) = vendor::select(&self.tree, std::slice::from_ref(&pin.id)) else {
            return false;
        };
        let Some(standard) = selected.first() else {
            return false;
        };
        let path = format!("{}/{}", self.canon.path, standard.directory);
        repository
            .standard_tree_id(&self.commit, &path, 2)
            .is_ok_and(|tree| tree == pin.tree)
            && vendor::distance::unchanged(&self.tree, current, &pin.id, adopt, names)
    }
}

/// Where a canon is read from.
pub(crate) enum Located {
    /// A repository, and the revision to read there.
    Found(Repository, String),
    /// The canon has no mirror yet.
    NotFetched,
    /// No data directory holds mirrors.
    NoDataDir,
}

/// Why reading the canon failed.
pub(crate) enum Failure {
    /// The canon at the commit is not one a sync reads.
    Refused(Refusal),
    /// Reading it from git failed.
    Git(GitError),
}

impl From<GitError> for Failure {
    fn from(err: GitError) -> Self {
        Self::Git(err)
    }
}

/// Why a commit is not known to be on its source.
enum Published {
    /// The source was read and does not have it.
    No,
    /// The source was read, but the shallow clone holding the commit cannot
    /// show that any of its branches or tags reaches it.
    Shallow,
    /// The source could not be read, with why.
    Unknown(String),
}

/// What a sync writes, computed before it holds the lock.
struct Writes<'sync> {
    /// The vendored directory, relative to the root.
    path: &'sync str,
    /// Its files before.
    old: &'sync Tree,
    /// Its files after.
    vendored: &'sync Vendored,
    /// Each path under it to remove, and whether it is a directory.
    stale: &'sync [(String, bool)],
    /// Each path under it to write, in order.
    differing: &'sync [String],
    /// The instruction file, links followed.
    instruction: &'sync str,
    /// Its text before; `None` when it is absent.
    current: Option<&'sync str>,
    /// Its text after.
    spliced: &'sync str,
    /// The bytes of `canon.toml` as read.
    declared: &'sync [u8],
    /// `canon.toml` without the retired standards, when it lists any.
    updated_config: Option<&'sync str>,
}

/// Vendor what `canon.toml` at `root` declares, at `to` or the default
/// commit, from the local clone `canon` or the mirror, or with
/// [`Effect::Preview`] only say what that would write. The commit is
/// confirmed at the canon's URL, or in the directory of mirrors `mirrors`.
pub(super) fn vendor(
    ctx: &Ctx<'_>,
    root: &Path,
    to: Option<&str>,
    canon: Option<&Path>,
    mirrors: Option<&Path>,
    effect: Effect,
) -> Result<Outcome, Error> {
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let worktree = Worktree::new(root.to_path_buf());
    // An absent declaration is refused on this observation, without a
    // second read that could see a file created after it.
    let exists = worktree.exists(config::FILE)?;
    #[cfg(test)]
    if let Some(probe) = AFTER_OBSERVATION.with(std::cell::Cell::take) {
        probe();
    }
    if !exists {
        return Err(refused(Refusal::Declaration(fetch::Refusal::NotDeclared)));
    }
    // Everything up to the lock runs without it (STD-03 R1): the sealed git
    // reads of the canon and the publication probe are slow work. What a
    // write depends on is read from the adopter after this stamp is taken,
    // and the stamp is compared again under the lock, so a write lands only
    // on the generation it was computed from (STD-03 R6, compare-and-set).
    let declared =
        declared(&worktree)?.map_err(|refusal| refused(Refusal::Declaration(refusal)))?;
    let adopt = &declared.adopt;
    let observed = generation(&worktree, adopt)?;
    let (repository, rev) = match locate(ctx.state(), &adopt.canon, canon, to)? {
        Located::Found(repository, rev) => (repository, rev),
        Located::NotFetched => {
            return Err(refused(Refusal::NotFetched {
                url: adopt.canon.clone(),
            }));
        }
        Located::NoDataDir => {
            return Err(refused(Refusal::Declaration(fetch::Refusal::NoDataDir)));
        }
    };
    let old = match worktree.tree(&adopt.path) {
        Ok(tree) => tree,
        Err(WorktreeError::NotFound { .. }) => Tree::default(),
        Err(err) => return Err(err.into()),
    };
    let before = report::pins(&old).map_err(|found| refused(Refusal::LockFormat(found)))?;
    let read =
        read(&repository, &rev, &adopt.standards, &before).map_err(|failure| match failure {
            Failure::Refused(refusal) => refused(refusal),
            Failure::Git(err) => Error::Git(err),
        })?;
    let source = Source {
        url: &adopt.canon,
        name: &read.canon.name,
        commit: &read.commit,
        tree: &read.tree,
    };
    let mut names = Vec::new();
    let structure = if read.canon.format == 2 {
        let vocabulary = read
            .tree
            .text(FILE)
            .ok_or_else(|| refused(Refusal::Canon("vocabulary.toml is missing".into())))?;
        let (vocabulary, problems) = vocabulary::parse(&vocabulary);
        if let Some(message) = problems.first() {
            return Err(refused(Refusal::Canon(message.clone())));
        }
        if let Some(problem) = adopter::profile_keys(adopt, &vocabulary).first() {
            return Err(refused(Refusal::Declaration(fetch::Refusal::Declaration {
                code: problem.code,
                message: problem.message.clone(),
            })));
        }
        if adopt.profile.is_some() {
            names = worktree.file_names()?;
        }
        Some(vendor::Structure {
            canon: &read.canon,
            binding: adopt.canonical_parts(&vocabulary),
            profile: adopter::profile_in_effect(adopt, &vocabulary, &names),
        })
    } else {
        None
    };
    let updated_config = if read.removed_ids.is_empty() {
        None
    } else {
        let source = std::str::from_utf8(&declared.bytes)
            .map_err(|_| refused(Refusal::Canon("invalid declaration encoding".into())))?;
        Some(
            adopt::remove_retired(source, &adopt.standards, &read.removed_ids)
                .map_err(|reason| refused(Refusal::Canon(reason.message())))?,
        )
    };
    let vendored = vendor::generate(
        &source,
        &read.selected,
        &read.trees,
        adopt,
        TOOL,
        structure.as_ref(),
    )
    .map_err(|refusal| refused(Refusal::Vendor(refusal)))?;
    let instruction = worktree.follow(&adopt.instruction_file)?;
    if let Some(overlap) = instruction_overlap(
        &adopt.instruction_file,
        &instruction,
        &adopt.path,
        &vendored,
    ) {
        let message = if adopt.instruction_file == instruction {
            format!(
                "canon.toml: [adopt] instruction_file {:?} overlaps vendored file {:?}; set instruction_file outside [adopt] path {:?}",
                adopt.instruction_file, overlap, adopt.path
            )
        } else {
            format!(
                "canon.toml: [adopt] instruction_file {:?} (resolves to {:?}) overlaps vendored file {:?}; set instruction_file outside [adopt] path {:?}",
                adopt.instruction_file, instruction, overlap, adopt.path
            )
        };
        return Err(refused(Refusal::Declaration(fetch::Refusal::Declaration {
            code: CONFIG_INVALID,
            message,
        })));
    }
    let current = match worktree.read(&instruction) {
        Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| {
            refused(Refusal::Block {
                file: instruction.clone(),
            })
        })?),
        Err(WorktreeError::NotFound { .. }) => None,
        Err(err) => return Err(err.into()),
    };
    let spliced = block::splice(current.as_deref(), &vendored.block).map_err(|_| {
        refused(Refusal::Block {
            file: instruction.clone(),
        })
    })?;
    let changelog = report::changelog(&before, &vendored.standards, &vendored.files);
    let scripts = report::scripts(&old, &vendored.files);
    let deviations = report::deviations(&adopt.deviation, &vendored.standards, &vendored.files);
    let rules = incoming::incoming(&old, &before, &vendored, adopt, structure.as_ref(), &names);
    let retirements = retirements(&read, &before);
    if let Some(path) = linked(&old, &vendored) {
        return Err(refused(Refusal::Link {
            path: format!("{}/{path}", adopt.path),
        }));
    }
    let shadowing = shadowing(&old, &vendored);
    let mut on_disk = BTreeSet::new();
    for rel in vendored.files.files.keys() {
        let below_a_file = shadowing
            .iter()
            .any(|file| rel.starts_with(&format!("{file}/")));
        if !below_a_file && worktree.is_dir(&format!("{}/{rel}", adopt.path))? {
            on_disk.insert(rel.clone());
        }
    }
    let stale = stale(&old, &vendored, &read.selected, &shadowing, &on_disk);
    let differing = differing(&old, &vendored);
    // The last check before the lock: a lock never pins a commit its
    // declared source does not have, such as one made in a local clone and
    // never pushed. The source is asked with the operator's credentials,
    // over the network, and a source that cannot be asked refuses too. A
    // caller without a network names the mirrors a fetch filled instead.
    let fetched = match mirrors {
        Some(mirrors) => {
            Some(confirmed(ctx.state(), &adopt.canon, &read.commit, mirrors)?.map_err(refused)?)
        }
        None => None,
    };
    let asked = if fetched.is_some() {
        Ok(())
    } else {
        published(ctx.state(), &repository, &adopt.canon, &read.commit)
    };
    asked.map_err(|err| match err {
        Published::No => refused(Refusal::Unpublished {
            url: adopt.canon.clone(),
            commit: read.commit.clone(),
        }),
        Published::Shallow => refused(Refusal::Shallow {
            url: adopt.canon.clone(),
            commit: read.commit.clone(),
        }),
        Published::Unknown(reason) => refused(Refusal::SourceUnreadable {
            url: adopt.canon.clone(),
            reason,
        }),
    })?;

    // Held until this function returns: the comparison and every write
    // happen under it, so a second sync of the same repository never sees
    // or replaces half of this one's, and a check never stamps half of it. A
    // preview writes nothing, so it takes the readers' lock (STD-01 R31),
    // which a writer's still refuses.
    let hold = match effect {
        Effect::Write => worktree.hold_root(),
        Effect::Preview => worktree.hold_root_shared(),
    };
    let _hold = hold.map_err(|err| {
        if let WorktreeError::Busy { holder, .. } = &err {
            refused(Refusal::Busy { holder: *holder })
        } else {
            Error::Worktree(err)
        }
    })?;
    // Written only while canon.toml still holds what was read, and nothing
    // a sync writes changed since the stamp, so a concurrent edit or another
    // sync's write is refused, never vendored past.
    if worktree.read(config::FILE)? != declared.bytes {
        return Err(WorktreeError::Changed {
            path: config::FILE.to_owned(),
        }
        .into());
    }
    if let Some(path) = generation(&worktree, adopt)?.changed_since(&observed) {
        return Err(WorktreeError::Changed { path }.into());
    }
    match effect {
        Effect::Write => write(
            &worktree,
            &Writes {
                path: &adopt.path,
                old: &old,
                vendored: &vendored,
                stale: &stale,
                differing: &differing,
                instruction: &instruction,
                current: current.as_deref(),
                spliced: &spliced,
                declared: &declared.bytes,
                updated_config: updated_config.as_deref(),
            },
        )?,
        Effect::Preview => {}
    }
    let full = |path: &String| format!("{}/{path}", adopt.path);
    let removed = stale.iter().map(|(path, _)| full(path)).collect();
    let written = differing.iter().map(full).collect();
    let standards = vendored
        .standards
        .iter()
        .map(|standard| Pinned {
            id: standard.id.clone(),
            version: standard.version,
            from: before.get(&standard.id).copied(),
        })
        .collect();
    Ok(Outcome::Synced {
        effect,
        root: root.to_path_buf(),
        url: adopt.canon.clone(),
        name: read.canon.name,
        retirements,
        commit: read.commit,
        fetched,
        path: adopt.path.clone(),
        instruction_file: instruction,
        standards,
        removed,
        written,
        changelog,
        scripts,
        deviations,
        rules,
    })
}

/// Each declared standard the canon of `read` retired, against the pins
/// `before`, with where each of its rules went.
fn retirements(read: &Read, before: &BTreeMap<String, u32>) -> Vec<Retirement> {
    if read.removed_ids.is_empty() {
        return Vec::new();
    }
    let view = lint::view(&read.canon, &read.tree);
    let went = |citation: &String, successors: &[String]| {
        let mut ends = successors.to_vec();
        ends.extend(view.relocated.get(citation).into_iter().flatten().cloned());
        if ends.is_empty() {
            "deleted".to_owned()
        } else {
            ends.join(", ")
        }
    };
    read.removed_ids
        .iter()
        .map(|id| {
            let forwarded_id = read
                .canon
                .retired_for(id, before.get(id).copied())
                .and_then(|entry| entry.until)
                .map_or_else(|| id.clone(), |until| format!("{id}@{until}"));
            let rules = view
                .forward
                .iter()
                .filter(|(citation, _)| {
                    citation
                        .split_once(" §")
                        .is_some_and(|(standard, _)| standard == forwarded_id)
                })
                .map(|(citation, successors)| (citation.clone(), went(citation, successors)))
                .collect();
            Retirement {
                id: id.clone(),
                rules,
            }
        })
        .collect()
}

/// The stamp of what a sync writes in the adopter at `worktree`:
/// `canon.toml`, the vendored directory, and the instruction file both as
/// declared and as its links resolve. The declared path, and every link on
/// the chain and its target, is stamped whether or not the chain can be
/// followed to its end, and so is each component of a target's path that is
/// absent. An absent path has no stamp entry; when a file or link appears
/// there between two stamps, its new entry changes the stamp instead of
/// leaving it equal. The sync that writes an unfollowable instruction file
/// refuses it on its own.
///
/// # Errors
///
/// [`WorktreeError`] when the vendored directory, or the directory the
/// instruction file lives in, crosses a link, or an entry cannot be read.
pub(crate) fn generation(
    worktree: &Worktree,
    adopt: &config::Adopt,
) -> Result<Stamp, WorktreeError> {
    let (_, trail) = worktree.follow_trail(&adopt.instruction_file);
    let mut paths = vec![
        config::FILE,
        adopt.path.as_str(),
        adopt.instruction_file.as_str(),
    ];
    paths.extend(
        trail
            .iter()
            .map(String::as_str)
            .filter(|path| *path != adopt.instruction_file),
    );
    worktree.stamp(&paths)
}

/// Confirm `commit`, which `repository` holds, is on the source `url`. A
/// shallow `repository` that cannot show it is undecided, never `No`.
fn published(
    state: &State,
    repository: &Repository,
    url: &str,
    commit: &str,
) -> Result<(), Published> {
    match mirror::published(repository, url, commit, state.fetch_vars().to_vec()) {
        Ok(Some(true)) => Ok(()),
        Ok(Some(false)) => Err(Published::No),
        Ok(None) => Err(Published::Shallow),
        Err(err) => Err(Published::Unknown(err.to_string())),
    }
}

/// When the mirror of `url` under `mirrors` was last fetched, once it shows
/// that `commit` was on the source then; the refusal when it does not.
fn confirmed(
    state: &State,
    url: &str,
    commit: &str,
    mirrors: &Path,
) -> Result<Result<String, Refusal>, GitError> {
    let mirror = Mirror::new(url, mirrors.to_path_buf(), Vec::new())?;
    let (url, commit) = (url.to_owned(), commit.to_owned());
    let Some(found) = mirror.confirm(&commit, state.search_path().cloned())? else {
        return Ok(Err(Refusal::MirrorMissing {
            url,
            mirrors: mirrors.display().to_string(),
        }));
    };
    Ok(match found.on_source {
        Some(true) => Ok(found.fetched),
        Some(false) => Err(Refusal::CommitNotFetched {
            url,
            commit,
            fetched: found.fetched,
        }),
        None => Err(Refusal::MirrorShallow {
            url,
            commit,
            mirror: mirror.path().display().to_string(),
        }),
    })
}

/// Read the canon at `rev`: its commit, its `[canon]` table, the files
/// under its path, and the directory and tree id of each of `ids`.
fn read(
    repository: &Repository,
    rev: &str,
    ids: &[String],
    pins: &BTreeMap<String, u32>,
) -> Result<Read, Failure> {
    let Head {
        commit,
        canon,
        tree,
    } = head(repository, rev)?;
    for problem in lint::retired_keys(&canon, &tree) {
        tracing::warn!("the canon at {commit}: {}", problem.message);
    }
    let (removed_ids, retained): (Vec<_>, Vec<_>) = ids.iter().cloned().partition(|id| {
        canon.format == 2 && canon.retired_for(id, pins.get(id).copied()).is_some()
    });
    let selected = vendor::select(&tree, &retained).map_err(|refusal| {
        let refusal = match refusal {
            vendor::Refusal::Unknown { ref id, .. } => canon
                .retired
                .iter()
                .find(|entry| entry.id == *id && entry.until.is_none())
                .map_or(refusal.clone(), |entry| vendor::Refusal::Retired {
                    id: entry.id.clone(),
                    into: entry.into.clone(),
                }),
            other @ (vendor::Refusal::Retired { .. }
            | vendor::Refusal::Ambiguous { .. }
            | vendor::Refusal::Invalid(_)) => other,
        };
        Failure::Refused(Refusal::Vendor(refusal))
    })?;
    let mut trees = BTreeMap::new();
    for chosen in &selected {
        let directory = format!("{}/{}", canon.path, chosen.directory);
        trees.insert(
            chosen.directory.clone(),
            repository.standard_tree_id(&commit, &directory, canon.format)?,
        );
    }
    if canon.format == 2 && tree.text(principle::FILE).is_some() {
        trees.insert(
            "principles".into(),
            repository.tree_id(&commit, &format!("{}/principles", canon.path))?,
        );
    }
    Ok(Read {
        commit,
        canon,
        removed_ids,
        tree,
        selected,
        trees,
    })
}

/// Where the canon an adopter declares at `url` is read from, with `state`:
/// the local clone `canon` or the mirror, at the revision `to`; without one,
/// at the clone's `HEAD` or the mirror's `origin/HEAD`.
///
/// # Errors
///
/// [`GitError::UrlInvalid`] when no mirror can be made from `url`;
/// [`GitError`] when the mirror has no `to`.
pub(crate) fn locate(
    state: &State,
    url: &str,
    canon: Option<&Path>,
    to: Option<&str>,
) -> Result<Located, GitError> {
    let search_path = state.search_path().cloned();
    if let Some(dir) = canon {
        mirror::validate_publication(url)?;
        return Ok(Located::Found(
            Repository::new(dir.to_path_buf(), search_path),
            to.unwrap_or("HEAD").to_owned(),
        ));
    }
    let Some(canons) = state.canons().cloned() else {
        mirror::validate_url(url)?;
        return Ok(Located::NoDataDir);
    };
    let mirror = Mirror::new(url, canons, Vec::new())?;
    if !mirror.exists() {
        return Ok(Located::NotFetched);
    }
    let repository = mirror.repository(search_path)?;
    let rev = match to {
        Some(to) => mirror::commit(&repository, to)?,
        None => DEFAULT_REV.to_owned(),
    };
    Ok(Located::Found(repository, rev))
}

/// The canon at `rev`: its commit, its `[canon]` table's name and path,
/// and the files under the path.
pub(crate) fn head(repository: &Repository, rev: &str) -> Result<Head, Failure> {
    let commit = repository.commit(rev)?;
    let canon_invalid = |reason: String| Failure::Refused(Refusal::Canon(reason));
    let bytes = match repository.read(&commit, config::FILE) {
        Ok(bytes) => bytes,
        Err(GitError::NotFound { .. }) => {
            return Err(canon_invalid(format!(
                "commit {commit} has no {}",
                config::FILE
            )));
        }
        Err(err) => return Err(err.into()),
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| canon_invalid(format!("{} at {commit} is not valid UTF-8", config::FILE)))?;
    let parsed =
        config::read(&text).map_err(|refusal| Failure::Refused(Refusal::Format(refusal)))?;
    let canon = parsed.canon.ok_or_else(|| {
        canon_invalid(format!("{} at {commit} has no [canon] table", config::FILE))
    })?;
    let tree = match repository.tree(&commit, &canon.path) {
        Ok(tree) => tree,
        Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => {
            return Err(canon_invalid(format!(
                "commit {commit} has no {} directory",
                canon.path
            )));
        }
        Err(err) => return Err(err.into()),
    };
    Ok(Head {
        commit,
        canon,
        tree,
    })
}

/// What sync owns in `old` and no longer vendors, relative to the
/// vendored directory, with whether each is a directory: a standard's
/// directory not adopted, a file gone from an adopted standard or from
/// `instructions/`, the layout the umbrella vendored before format 1
/// (single-file standards, root task instructions), each file in
/// `shadowing` (where a vendored directory now goes), and each path in
/// `on_disk` (a directory, found on disk, where a vendored file now goes,
/// empty or not). Anything else stays, and `check.sh` reports it.
fn stale(
    old: &Tree,
    vendored: &Vendored,
    selected: &[Selected],
    shadowing: &BTreeSet<String>,
    on_disk: &BTreeSet<String>,
) -> Vec<(String, bool)> {
    let previous = old
        .text(vendor::LOCK)
        .and_then(|text| vendor::lock::Lock::parse(&text).ok());
    let kept: BTreeSet<&str> = selected
        .iter()
        .map(|chosen| chosen.directory.as_str())
        .collect();
    let mut directories = BTreeSet::new();
    let mut files = Vec::new();
    for path in old.files.keys() {
        let Some((top, _)) = path.split_once('/') else {
            let legacy_standard = path.strip_suffix(".md").and_then(standard_id).is_some();
            if (path == "vocabulary.toml"
                && previous.as_ref().is_some_and(|lock| lock.format == 2)
                && !vendored.files.files.contains_key(path))
                || legacy_standard
                || LEGACY_ROOT_FILES.contains(&path.as_str())
            {
                files.push((path.clone(), false));
            }
            continue;
        };
        let owned = (top == "principles"
            && previous
                .as_ref()
                .is_some_and(|lock| lock.principles.is_some()))
            || top == INSTRUCTIONS
            || kept.contains(top);
        if standard_id(top).is_some() && !kept.contains(top) {
            directories.insert(top.to_owned());
        } else if owned && !vendored.files.files.contains_key(path) {
            files.push((path.clone(), false));
        }
    }
    directories.extend(on_disk.iter().cloned());
    for file in shadowing {
        if !files.iter().any(|(known, _)| known == file) {
            files.push((file.clone(), false));
        }
    }
    files.retain(|(path, _)| {
        !directories
            .iter()
            .any(|directory| path.starts_with(&format!("{directory}/")))
    });
    let mut stale: Vec<(String, bool)> = directories
        .into_iter()
        .map(|directory| (directory, true))
        .collect();
    stale.extend(files);
    stale
}

/// Each vendored file whose bytes or mode differ from `old`'s, with
/// `SHA256SUMS` last: what a sync writes, in order.
fn differing(old: &Tree, vendored: &Vendored) -> Vec<String> {
    let mut found: Vec<String> = vendored
        .files
        .files
        .iter()
        .filter(|(rel, file)| {
            old.files
                .get(*rel)
                .is_none_or(|before| before.bytes != file.bytes || before.kind != file.kind)
        })
        .map(|(rel, _)| rel.clone())
        .collect();
    found.sort_by_key(|rel| rel == SUMS);
    found
}

/// Write `writes` to the repository at `worktree`, whose lock the caller
/// holds.
fn write(worktree: &Worktree, writes: &Writes<'_>) -> Result<(), WorktreeError> {
    // Removed first, so a path that turned from a file into a directory,
    // or back, is free before the new files are written.
    for (path, directory) in writes.stale {
        let full = format!("{}/{path}", writes.path);
        if *directory {
            worktree.remove_dir(&full)?;
        } else {
            worktree.remove_file(&full)?;
        }
        prune(worktree, writes.path, &full)?;
    }
    write_files(worktree, writes)?;
    match writes.current {
        None => worktree
            .create(writes.instruction, writes.spliced.as_bytes(), Mode::Plain)
            .map_err(|err| {
                if let WorktreeError::Exists { path } = err {
                    WorktreeError::Changed { path }
                } else {
                    err
                }
            })?,
        Some(text) if text == writes.spliced => {}
        Some(text) => {
            worktree.replace_unchanged(
                writes.instruction,
                text.as_bytes(),
                writes.spliced.as_bytes(),
            )?;
        }
    }
    if let Some(updated) = writes.updated_config {
        worktree.replace_unchanged(config::FILE, writes.declared, updated.as_bytes())?;
    }
    Ok(())
}

/// Write each differing vendored file, creating its directories.
fn write_files(worktree: &Worktree, writes: &Writes<'_>) -> Result<(), WorktreeError> {
    let path = writes.path;
    worktree.create_dir(path)?;
    for rel in writes.differing {
        let Some(file) = writes.vendored.files.files.get(rel) else {
            continue;
        };
        let full = format!("{path}/{rel}");
        // A replaced file keeps its mode, so one whose mode changes is
        // removed first and written new.
        if writes
            .old
            .files
            .get(rel)
            .is_some_and(|before| before.kind != file.kind)
        {
            worktree.remove_file(&full)?;
        }
        if let Some((parent, _)) = full.rsplit_once('/') {
            worktree.create_dir(parent)?;
        }
        let mode = if file.kind == FileKind::Executable {
            Mode::Executable
        } else {
            Mode::Plain
        };
        worktree.write(&full, &file.bytes, mode)?;
    }
    Ok(())
}

/// The vendored file the instruction file overlaps, when it does: the
/// declared `instruction_file`, or the path it resolves to through links,
/// equal to a vendored path, or above or below one (a file where sync writes
/// a directory, or a directory where sync writes a file). Checked before
/// anything is written, so a self-conflicting declaration never vendors past
/// itself.
fn instruction_overlap(
    declared: &str,
    resolved: &str,
    path: &str,
    vendored: &Vendored,
) -> Option<String> {
    for rel in vendored.files.files.keys() {
        let full = format!("{path}/{rel}");
        for candidate in [declared, resolved] {
            if candidate == full
                || full.starts_with(&format!("{candidate}/"))
                || candidate.starts_with(&format!("{full}/"))
            {
                return Some(full);
            }
        }
    }
    None
}

/// The first entry of `old` that is a link or a special file
/// ([`FileKind::Other`]) where sync writes or removes: under `instructions/`
/// or a standard's directory, a generated or legacy root file, or above a
/// vendored file. Checked before anything is written, so sync never stops
/// part way on one.
fn linked<'a>(old: &'a Tree, vendored: &Vendored) -> Option<&'a str> {
    old.files
        .iter()
        .filter(|(_, file)| file.kind == FileKind::Other)
        .map(|(path, _)| path.as_str())
        .find(|path| {
            let top = path.split('/').next().unwrap_or(path);
            let prefix = format!("{path}/");
            (top == "principles"
                && old
                    .text(vendor::LOCK)
                    .and_then(|text| vendor::lock::Lock::parse(&text).ok())
                    .is_some_and(|lock| lock.principles.is_some()))
                || top == INSTRUCTIONS
                || standard_id(top).is_some()
                || path.strip_suffix(".md").and_then(standard_id).is_some()
                || LEGACY_ROOT_FILES.contains(path)
                || vendored.files.files.contains_key(*path)
                || vendored
                    .files
                    .files
                    .keys()
                    .any(|known| known.starts_with(&prefix))
        })
}

/// Each regular file in `old` where a vendored file needs a directory: an
/// ancestor of a vendored path, such as a stray file named `instructions`
/// or after a standard's directory.
fn shadowing(old: &Tree, vendored: &Vendored) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for rel in vendored.files.files.keys() {
        let mut ancestor = rel.as_str();
        while let Some((parent, _)) = ancestor.rsplit_once('/') {
            if old
                .files
                .get(parent)
                .is_some_and(|file| file.kind != FileKind::Other)
            {
                found.insert(parent.to_owned());
            }
            ancestor = parent;
        }
    }
    found
}

/// Remove each directory above `removed` that it left empty, up to the
/// vendored directory `path`, which stays.
fn prune(worktree: &Worktree, path: &str, removed: &str) -> Result<(), WorktreeError> {
    let mut current = removed;
    while let Some((parent, _)) = current.rsplit_once('/') {
        if parent == path || !parent.starts_with(&format!("{path}/")) {
            break;
        }
        if !worktree.prune_dir(parent)? {
            break;
        }
        current = parent;
    }
    Ok(())
}
