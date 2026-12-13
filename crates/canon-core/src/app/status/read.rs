//! `status`: read the canon at one commit from git objects, lint it, take
//! each standard's tree id and the changes since the last upkeep pass, then
//! read each declared adopter's clone at its ref, from git objects too, so
//! a run in that checkout neither changes the reading nor is changed by
//! it. An optional report writes the resulting snapshot; nothing is run.

use super::rule::{self, Recorded};
use super::{Adopter, Error, Outcome, Reading, Standard, Unread, Upkeep, Vendored};
use crate::app::lint::{answers, missing};
use crate::composition::Ctx;
use crate::format::Tree;
use crate::format::baseline;
use crate::format::config::{self, Adopt, Canon, Refusal};
use crate::format::lint::{self, Report};
use crate::format::vendor::integrity::{self, Integrity, State};
use crate::format::vendor::lock::{Lock, PrinciplesPin, Unreadable};
use crate::format::vendor::{CHECK, LOCK, block, report};
use crate::git::{Error as GitError, Repository};
use crate::worktree::Worktree;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The file whose last change marks the last upkeep pass, under the
/// canon's `path`.
pub(crate) const UPKEEP: &str = "UPKEEP.md";

/// The code of an adopter whose name is not one plain path segment.
const NAME_INVALID: &str = "adopter_name_invalid";

/// Where an adopter's clone is, the ref read, and what reading it found.
pub(crate) struct Located {
    /// `<clones>/<name>`; `None` without `--clones` or for a name that is
    /// not one plain segment.
    pub(crate) clone: Option<PathBuf>,
    /// `origin/<branch>`, or `origin/HEAD` with no branch.
    pub(crate) reference: String,
    /// The commit at the ref, once found.
    pub(crate) commit: Option<String>,
    /// When the clone last fetched the ref, in seconds since the Unix
    /// epoch: its newest reflog entry; `None` when unknown. `status` and
    /// `upkeep` fetch nothing, so the commit is as of this time.
    pub(crate) fetched: Option<i64>,
    /// The clone and its `[adopt]` at the commit, or why it is unread.
    pub(crate) found: Result<(Repository, Adopt), Unread>,
}

struct Comparison<'a> {
    repository: &'a Repository,
    /// The canon's tree under its `path`, whose scripts an adopter's are
    /// compared with.
    tree: &'a Tree,
    current: Option<&'a Tree>,
    view: Option<lint::View>,
    principles: Option<PrinciplesPin>,
    /// The canon's principles, which an adopter's citation of a retired one
    /// is resolved against.
    principle_set: Option<crate::format::principle::Principles>,
    today: String,
    closed_tasks: std::collections::BTreeSet<String>,
}

/// Read the canon at `rev` (default `HEAD`) in the repository at `dir`,
/// and each adopter it declares from its clone in `clones`.
pub(super) fn read(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    rev: Option<&str>,
    clones: Option<&Path>,
    closed_tasks: std::collections::BTreeSet<String>,
    destination: Option<&Path>,
) -> Result<Outcome, Error> {
    let search_path = ctx.state().search_path().cloned();
    let repository = Repository::new(dir.clone(), search_path.clone());
    let commit = repository.commit(rev.unwrap_or("HEAD"))?;
    let Some((text, canon)) = declaration(&repository, &commit, config::LATEST)? else {
        return Err(Error::NoCanon { dir, commit });
    };
    let (report, tree) = lint_tree(&repository, &commit, &text, &canon.path)?;
    let mut standards = Vec::with_capacity(report.standards.len());
    for standard in &report.standards {
        let path = format!("{}/{}", canon.path, standard.directory);
        standards.push(Standard {
            id: standard.id.clone(),
            version: standard.version,
            tree: repository.standard_tree_id(&commit, &path, canon.format)?,
        });
    }
    let current = (canon.format == 2).then_some(&tree);
    let principle_set = current
        .and_then(|tree| tree.text(crate::format::principle::FILE))
        .map(|text| crate::format::principle::parse(&text).0);
    let active_version = principle_set
        .as_ref()
        .filter(|item| item.status.as_deref() == Some("active"))
        .and_then(|item| item.version);
    let principles = match active_version {
        Some(version) => Some(PrinciplesPin {
            version,
            tree: repository.tree_id(&commit, &format!("{}/principles", canon.path))?,
        }),
        None => None,
    };
    let comparison = Comparison {
        repository: &repository,
        tree: &tree,
        current,
        view: current.map(|tree| lint::view(&canon, tree)),
        principles,
        principle_set,
        today: ctx.now().date().to_string(),
        closed_tasks,
    };
    let upkeep = upkeep(&repository, &commit, &canon, &report)?;
    let mut adopters = Vec::with_capacity(canon.adopter.len());
    for declared in &canon.adopter {
        adopters.push(adopter(
            clones,
            search_path.clone(),
            declared,
            &standards,
            &comparison,
        ));
    }
    // Fail open: the inbox is a side channel of a reading of git objects,
    // so a store that cannot be read is reported by its code, and the rest
    // of the reading stands (STD-02 R31).
    let inbox = crate::app::inbox::unresolved(ctx.state(), &canon.name).map_err(|err| err.code());
    if let Some(destination) = destination {
        super::report::write(
            destination,
            &dir,
            &canon,
            (&tree, &report),
            &standards,
            &adopters,
            &commit,
        )?;
    }
    Ok(Outcome::Read {
        dir,
        commit,
        report,
        standards,
        adopters,
        upkeep,
        inbox,
    })
}

/// The text of `canon.toml` at `commit` and its `[canon]` table; `None`
/// when there is no file or no table.
pub(crate) fn declaration(
    repository: &Repository,
    commit: &str,
    newest: u32,
) -> Result<Option<(String, Canon)>, Error> {
    let bytes = match repository.read(commit, config::FILE) {
        Ok(bytes) => bytes,
        Err(GitError::NotFound { .. }) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| Error::Refused(Refusal::Invalid("is not valid UTF-8".to_owned()), newest))?;
    let parsed =
        config::parse_up_to(&text, newest).map_err(|refusal| Error::Refused(refusal, newest))?;
    Ok(parsed.canon.map(|canon| (text, canon)))
}

/// The lint of the canon declared by `text` at `commit`, as `canon lint
/// --rev` reports it.
pub(crate) fn lint_at(
    repository: &Repository,
    commit: &str,
    text: &str,
    path: &str,
) -> Result<Report, Error> {
    lint_tree(repository, commit, text, path).map(|(report, _)| report)
}

fn lint_tree(
    repository: &Repository,
    commit: &str,
    text: &str,
    path: &str,
) -> Result<(Report, Tree), Error> {
    match repository.tree(commit, path) {
        Ok(tree) => {
            let mut report = lint::canon(text, &tree);
            report.problems.extend(answers(text, &tree));
            Ok((report, tree))
        }
        // A name inside the directory that is not plain is that file's
        // error, not a missing directory.
        Err(GitError::OutsideRoot { path: bad }) if bad != path => {
            Err(GitError::OutsideRoot { path: bad }.into())
        }
        Err(
            GitError::OutsideRoot { .. }
            | GitError::NotFound { .. }
            | GitError::NotDirectory { .. },
        ) => {
            let tree = Tree::default();
            let mut report = lint::canon(text, &tree);
            report.problems.push(missing(path));
            Ok((report, tree))
        }
        Err(err) => Err(err.into()),
    }
}

/// The changes since the last commit at or before `commit` that changed
/// `UPKEEP.md`, counted against the versions at that commit (design §8.2).
/// A commit that deletes `UPKEEP.md` changes it, so it counts as a pass. In
/// a shallow clone the walk stops at the graft, so the count is unknown.
pub(crate) fn upkeep(
    repository: &Repository,
    commit: &str,
    canon: &Canon,
    report: &Report,
) -> Result<Upkeep, Error> {
    let every = canon.upkeep.map(|upkeep| upkeep.every);
    if repository.is_shallow()? {
        return Ok(Upkeep {
            every,
            changes: None,
            since: None,
            unknown: Some("shallow_clone"),
        });
    }
    let since = repository.last_change(commit, &format!("{}/{UPKEEP}", canon.path))?;
    let now: BTreeMap<String, u32> = report
        .standards
        .iter()
        .filter_map(|standard| Some((standard.id.clone(), standard.version?)))
        .collect();
    let then = match &since {
        None => BTreeMap::new(),
        Some(pass) => versions_at(repository, pass, &canon.path)?,
    };
    Ok(Upkeep {
        every,
        changes: Some(rule::changes(&now, &then)),
        since,
        unknown: None,
    })
}

/// Each standard's version at `commit`, under the `path` its declaration
/// then named, or `current` when it named none the format reads.
fn versions_at(
    repository: &Repository,
    commit: &str,
    current: &str,
) -> Result<BTreeMap<String, u32>, Error> {
    let path = match declaration(repository, commit, config::LATEST) {
        Ok(Some((_, canon))) => canon.path,
        Ok(None) | Err(Error::Refused(..)) => current.to_owned(),
        Err(err) => return Err(err),
    };
    match repository.tree(commit, &path) {
        Ok(tree) => Ok(report::versions(&tree)),
        Err(
            GitError::OutsideRoot { .. }
            | GitError::NotFound { .. }
            | GitError::NotDirectory { .. },
        ) => Ok(BTreeMap::new()),
        Err(err) => Err(err.into()),
    }
}

/// Find the adopter `declared` in its clone `<clones>/<name>`, at
/// `origin/<branch>` or, with no branch, `origin/HEAD`, and read its
/// `[adopt]` there. Shared by `status` and `upkeep`.
pub(crate) fn locate(
    clones: Option<&Path>,
    search_path: Option<OsString>,
    declared: &config::Adopter,
    newest: u32,
) -> Located {
    let reference = declared.branch.as_ref().map_or_else(
        || "origin/HEAD".to_owned(),
        |branch| format!("origin/{branch}"),
    );
    // A name that is not one plain segment, on any platform, names no clone.
    let plain = config::beneath(&declared.name) && !declared.name.contains(['/', '\\', ':']);
    let clone = clones
        .filter(|_| plain)
        .map(|clones| clones.join(&declared.name));
    let located = |commit: Option<String>, found: Result<(Repository, Adopt), Unread>| Located {
        clone: clone.clone(),
        reference: reference.clone(),
        commit,
        fetched: None,
        found,
    };
    if clones.is_none() {
        return located(None, Err(Unread::NoClones));
    }
    let Some(path) = clone.clone() else {
        return located(None, Err(Unread::Unreadable { code: NAME_INVALID }));
    };
    if !Worktree::new(path.clone()).holds_git() {
        return located(None, Err(Unread::NotCloned));
    }
    let repository = Repository::new(path, search_path);
    let commit = match repository.commit(&reference) {
        Ok(commit) => commit,
        Err(GitError::RevUnknown { .. } | GitError::RevInvalid { .. }) => {
            return located(None, Err(Unread::RefUnavailable));
        }
        Err(err) => return located(None, Err(err.into())),
    };
    // An audit, not a gate: a time the clone cannot give is unknown.
    let fetched = repository.fetched(&reference, &commit).ok().flatten();
    let found = match adopt_at(&repository, &commit, newest) {
        Ok(Ok(Some(adopt))) => Ok((repository, adopt)),
        Ok(Ok(None)) => Err(Unread::NotAdopting),
        Ok(Err(unread)) => Err(unread),
        Err(err) => Err(err.into()),
    };
    Located {
        fetched,
        ..located(Some(commit), found)
    }
}

/// Read the adopter `declared` from its clone, as [`locate`] finds it. One
/// adopter that cannot be read is an [`Unread`] reason, never the command's
/// failure.
fn adopter(
    clones: Option<&Path>,
    search_path: Option<OsString>,
    declared: &config::Adopter,
    standards: &[Standard],
    comparison: &Comparison<'_>,
) -> Adopter {
    let Located {
        clone,
        reference,
        commit,
        fetched,
        found,
    } = locate(clones, search_path, declared, config::LATEST);
    let reading = match (found, &commit) {
        (Err(why), _) => Reading::Unread(why),
        (Ok((repository, adopt)), Some(at)) => {
            match vendored(&repository, at, &adopt, standards, comparison) {
                Ok(vendored) => Reading::Read(vendored),
                Err(unread) => Reading::Unread(unread),
            }
        }
        (Ok(_), None) => Reading::Unread(Unread::RefUnavailable),
    };
    Adopter {
        name: declared.name.clone(),
        clone,
        reference,
        commit,
        fetched: fetched.and_then(rfc3339),
        reading,
    }
}

/// `seconds` since the Unix epoch as RFC 3339 UTC; `None` for a time that
/// is not a date.
fn rfc3339(seconds: i64) -> Option<String> {
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()?
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// The `[adopt]` table of `canon.toml` at `commit`; `None` when there is no
/// file, or no table the format reads. A file of a format this tool does
/// not read is [`Unread::FormatUnsupported`], not a file that declares
/// nothing.
fn adopt_at(
    repository: &Repository,
    commit: &str,
    newest: u32,
) -> Result<Result<Option<Adopt>, Unread>, GitError> {
    let bytes = match repository.read(commit, config::FILE) {
        Ok(bytes) => bytes,
        Err(GitError::NotFound { .. } | GitError::NotRegular { .. }) => return Ok(Ok(None)),
        Err(err) => return Err(err),
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(Ok(None));
    };
    Ok(match config::parse_up_to(&text, newest) {
        Ok(parsed) => Ok(parsed.adopt),
        Err(refusal @ (Refusal::FormatUnsupported(_) | Refusal::AdoptFormatUnsupported(_))) => {
            Err(Unread::FormatUnsupported {
                message: refusal.message_for(newest),
            })
        }
        Err(Refusal::Invalid(_)) => Ok(None),
    })
}

/// The vendored copy `adopt` declares, at `commit`, against the canon's
/// `standards`. A file in the copy that cannot be read (past the size cap,
/// or with a name that is not plain) makes the copy tampered at that path;
/// its lock and check script are then read on their own.
fn vendored(
    repository: &Repository,
    commit: &str,
    adopt: &Adopt,
    standards: &[Standard],
    comparison: &Comparison<'_>,
) -> Result<Vendored, Unread> {
    let (files, broken) = match repository.tree(commit, &adopt.path) {
        Ok(files) => (files, None),
        Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => (Tree::default(), None),
        Err(err) => match inside(&err, &adopt.path) {
            Some(path) => (own(repository, commit, &adopt.path)?, Some(path)),
            None => return Err(err.into()),
        },
    };
    let check = files.files.get(CHECK).map(|file| file.bytes.as_slice());
    let block = match repository.read_followed(commit, &adopt.instruction_file) {
        Ok(bytes) => block::held(&bytes, check),
        Err(
            GitError::NotFound { .. }
            | GitError::NotRegular { .. }
            | GitError::OutsideRoot { .. }
            | GitError::NameInvalid { .. }
            | GitError::TooLarge { .. },
        ) => false,
        Err(err) => return Err(err.into()),
    };
    let integrity = match broken {
        None => integrity::check(&files, &adopt.path, &adopt.instruction_file, block),
        Some(path) => {
            let mut paths = vec![path];
            if !block {
                paths.push(adopt.instruction_file.clone());
                paths.sort();
            }
            Integrity {
                state: State::Tampered,
                paths,
            }
        }
    };
    let (lock, recorded) = recorded(&files)?;
    let locked = lock.as_ref().map(|lock| lock.canon.commit.clone());
    // An audit, not a gate: a pin the canon cannot place is reported
    // unknown, never failed.
    let published = locked
        .as_deref()
        .and_then(|commit| comparison.repository.on_origin(commit).ok().flatten());
    let mut pins = rule::pins(recorded, standards);
    let mut findings = Vec::new();
    let principles_distance = comparison.principles.as_ref().map(|current| {
        if lock.as_ref().and_then(|lock| lock.principles.as_ref()) == Some(current) {
            "current"
        } else {
            "behind"
        }
    });
    if let (Some(current), Some(view)) = (comparison.current, &comparison.view) {
        let names = if adopt.profile.is_some() {
            repository.file_names(commit)?
        } else {
            Vec::new()
        };
        let vocabulary = current
            .text(crate::format::vocabulary::FILE)
            .map(|text| crate::format::vocabulary::parse(&text).0)
            .unwrap_or_default();
        let profile = lint::adopter::profile_in_effect(adopt, &vocabulary, &names);
        findings.extend(lint::adopter::undeclared(adopt, &vocabulary, &names));
        findings.extend(lint::adopter::against_canon(
            &adopt.canonical_parts(&vocabulary),
            view,
            &profile,
        ));
        findings.extend(lint::adopter::debts(
            adopt,
            &comparison.today,
            &comparison.closed_tasks,
        ));
        findings.extend(citations(
            repository,
            commit,
            &adopt.path,
            view,
            comparison.principle_set.as_ref(),
        )?);
        if let Some(lock) = &lock {
            let pinned = std::cell::OnceCell::new();
            for pin in &mut pins {
                use crate::format::vendor::distance::Distance;
                if pin.distance == Distance::Behind
                    && let Some(record) = lock.standard.iter().find(|record| record.id == pin.id)
                    && pinned
                        .get_or_init(|| crate::app::sync::Head::pinned(comparison.repository, lock))
                        .as_ref()
                        .is_some_and(|old| {
                            old.same_binding(comparison.repository, record, current, adopt, &names)
                        })
                {
                    pin.distance = Distance::Inapplicable;
                }
            }
        }
    }
    let known: BTreeSet<String> = standards
        .iter()
        .map(|standard| standard.id.clone())
        .filter(|id| pins.iter().any(|pin| pin.id == *id))
        .collect();
    let scripts = report::drift(&files, comparison.tree, &known);
    Ok(Vendored {
        adopt: Box::new(adopt.clone()),
        findings,
        principles_distance,
        lock: lock.is_some(),
        locked,
        published,
        pins,
        integrity,
        block,
        scripts,
        baseline: baseline_at(repository, commit),
    })
}

/// The `citation_forwarded` notes for the adopter's tracked text files at
/// `commit`: the tree at the ref, without the vendored copy under `path`
/// and without `canon.toml`, whose deviations have their own findings
/// (design §8.2). A file that cannot be read whole (past the size cap, or
/// with a name that is not plain) is skipped: it is no tamper of the copy.
fn citations(
    repository: &Repository,
    commit: &str,
    path: &str,
    view: &lint::View,
    principles: Option<&crate::format::principle::Principles>,
) -> Result<Vec<lint::Problem>, GitError> {
    let vendored = format!("{path}/");
    let mut notes = Vec::new();
    let candidates = repository.citing_paths(commit)?;
    if candidates.incomplete {
        notes.push(lint::Problem {
            standard: "adopt".to_owned(),
            code: "citation_scan_incomplete",
            severity: lint::Severity::Warning,
            message: "citation scan incomplete: tracked blobs are unavailable locally".to_owned(),
        });
    }
    for file in candidates.paths {
        if file.starts_with(&vendored) || file == config::FILE {
            continue;
        }
        let bytes = match repository.read(commit, &file) {
            Ok(bytes) => bytes,
            Err(
                GitError::NotFound { .. }
                | GitError::NotRegular { .. }
                | GitError::TooLarge { .. }
                | GitError::OutsideRoot { .. }
                | GitError::NameInvalid { .. },
            ) => continue,
            Err(err) => return Err(err),
        };
        if let Ok(text) = String::from_utf8(bytes) {
            notes.extend(lint::adopter::citations(&file, &text, view, principles));
        }
    }
    Ok(notes)
}

/// The total `canon.baseline` at `commit` records for each rule, from git
/// objects; none when the repository has no such file. A file that cannot
/// be read is the reader's error code, so it is never taken for none.
fn baseline_at(
    repository: &Repository,
    commit: &str,
) -> Result<Vec<baseline::Total>, &'static str> {
    match repository.read(commit, baseline::FILE) {
        Ok(bytes) => Ok(baseline::totals(
            &baseline::parse(&String::from_utf8_lossy(&bytes)).0,
        )),
        Err(GitError::NotFound { .. }) => Ok(Vec::new()),
        Err(err) => Err(err.code()),
    }
}

/// The path, beneath the repository root, of the file in the copy at
/// `path` that `err` says cannot be read; `None` when the error is not
/// about one (the declared `path` itself is outside the repository, or
/// `git` failed).
fn inside(err: &GitError, path: &str) -> Option<String> {
    let found = match err {
        GitError::TooLarge { path: found } => found,
        GitError::OutsideRoot { path: found } if found != path => found,
        GitError::NameInvalid { name } => name,
        GitError::OutsideRoot { .. }
        | GitError::RevInvalid { .. }
        | GitError::RevUnknown { .. }
        | GitError::NotFound { .. }
        | GitError::NotDirectory { .. }
        | GitError::NotRegular { .. }
        | GitError::ObjectMissing { .. }
        | GitError::Unavailable { .. }
        | GitError::Failed { .. }
        | GitError::UrlInvalid { .. }
        | GitError::UrlUnsupported { .. }
        | GitError::MirrorMismatch { .. }
        | GitError::Unreadable { .. } => return None,
    };
    let prefix = format!("{path}/");
    Some(if found == path || found.starts_with(&prefix) {
        found.clone()
    } else {
        format!("{prefix}{found}")
    })
}

/// The copy's own `canon.lock` and `check.sh` at `commit`, read one by
/// one, for a copy whose whole tree cannot be read.
fn own(repository: &Repository, commit: &str, path: &str) -> Result<Tree, GitError> {
    let mut files = Tree::default();
    for name in [LOCK, CHECK] {
        match repository.read(commit, &format!("{path}/{name}")) {
            Ok(bytes) => files = files.with(name, &bytes),
            Err(
                GitError::NotFound { .. }
                | GitError::NotRegular { .. }
                | GitError::TooLarge { .. }
                | GitError::OutsideRoot { .. },
            ) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(files)
}

/// The pins `files` records, and whether they come from a `canon.lock`.
/// A lock's tree id is compared as written, so an empty one reads as
/// editorial at an equal version, as `check` reads it.
///
/// # Errors
///
/// [`Unread::FormatUnsupported`] when the lock is of a format this tool
/// does not read: it is not read as a missing one.
fn recorded(files: &Tree) -> Result<(Option<Lock>, Vec<Recorded>), Unread> {
    match files.text(LOCK).map(|text| Lock::parse(&text)) {
        Some(Ok(lock)) => {
            let pins = lock
                .standard
                .iter()
                .map(|pin| Recorded {
                    id: pin.id.clone(),
                    version: pin.version,
                    tree: Some(pin.tree.clone()),
                })
                .collect();
            return Ok((Some(lock), pins));
        }
        Some(Err(refusal @ Unreadable::FormatUnsupported(_))) => {
            return Err(Unread::FormatUnsupported {
                message: refusal.message(),
            });
        }
        Some(Err(Unreadable::Invalid(_))) | None => {}
    }
    let pins = report::versions(files)
        .into_iter()
        .map(|(id, version)| Recorded {
            id,
            version,
            tree: None,
        })
        .collect();
    Ok((None, pins))
}
