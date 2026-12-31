//! `check`: read the declaration, measure each pin in `canon.lock`
//! against the canon when it is reachable, then, under the worktree's
//! shared lock, recheck the pins and stamp the vendor generation, and run
//! `check.sh` without the lock; a generation stamped differently after the
//! run and the read of the record beside `canon.toml` is refused. The canon
//! is measured first, so a `--to` that names no commit is refused before
//! anything runs; it is read from git objects and never fetched.

use std::path::Path;

use super::{Canon, Error, Outcome, Refusal, Standard, base, rule};
use crate::app::fetch::{Declared, declared};
use crate::app::lint::adopter_problems;
use crate::app::sync::{Failure, Head, Located, Refusal as CanonRefusal, generation, head, locate};
use crate::composition::Ctx;
use crate::format::config::Adopt;
use crate::format::lint::adopter;
use crate::format::vendor::distance::{self, Distance, Found};
use crate::format::vendor::lock::{Lock, Unreadable};
use crate::format::vendor::{self, CHECK, LOCK, Refusal as VendorRefusal};
use crate::format::vocabulary::FILE;
use crate::format::{config, frontmatter, vocabulary};
use crate::git::{Error as GitError, Repository};
use crate::script::{Ran, Script};
use crate::worktree::{Error as WorktreeError, Stamp, Worktree};

/// Why the canon could not be measured against.
enum Unreachable {
    /// The canon refused, as a sync would.
    Refused(Refusal),
    /// `git` failed, or the URL names no mirror.
    Git(GitError),
}

impl Unreachable {
    /// One line for the notice of a check that still runs.
    fn message(&self) -> String {
        match self {
            Self::Refused(refusal) => format!("{}: {}", refusal.code(), refusal.message()),
            Self::Git(err) => format!("{}: {err}", err.code()),
        }
    }

    /// The failure as the command's own, for an explicit `--to` or `--canon`.
    fn into_error(self, root: &Path) -> Error {
        match self {
            Self::Refused(refusal) => Error::Refused {
                root: root.to_path_buf(),
                refusal,
            },
            Self::Git(err) => Error::Git(err),
        }
    }
}

impl From<Failure> for Unreachable {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Refused(refusal) => Self::Refused(Refusal::Canon(refusal)),
            Failure::Git(err) => Self::Git(err),
        }
    }
}

/// Diagnostic lines extracted from all captured stderr before display trimming.
pub(super) struct StderrDiagnostics {
    /// First `canon check: cannot run` reason on stderr, if any.
    pub(super) cannot_run: Option<String>,
    /// Whether stderr contained a `canon check: FAIL:` refusal line.
    pub(super) refused_run: bool,
    /// First `FAIL: ` detail on stderr, if any.
    pub(super) fail_detail: Option<String>,
}

/// What [`execute`] ran: the vendored directory and how its `check.sh` ended.
pub(super) struct Executed {
    /// The vendored directory, relative to the root.
    pub(super) path: String,
    /// How the script ended and what it printed.
    pub(super) ran: Ran,
    /// Diagnostic markers scanned from all captured stderr before trimming.
    pub(super) diagnostics: StderrDiagnostics,
}

/// What a check measures and compares against.
pub(super) struct Against<'given> {
    /// The canon commit to measure the pins against.
    pub(super) to: Option<&'given str>,
    /// A local clone of the canon to read instead of the mirror.
    pub(super) canon: Option<&'given Path>,
    /// The repository's commit whose baseline may not be exceeded.
    pub(super) base: Option<&'given str>,
}

/// Run the `check.sh` that `canon.toml` at `root` places, measuring the
/// pins against `to` or the default commit of the local clone `canon` or
/// the mirror. With `base`, the baseline is first compared with that
/// commit's: one raised while its pin is unchanged is refused before the
/// script runs.
pub(super) fn check(ctx: &Ctx<'_>, root: &Path, against: &Against<'_>) -> Result<Outcome, Error> {
    let (to, canon) = (against.to, against.canon);
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let worktree = Worktree::new(root.to_path_buf());
    let declared =
        declared(&worktree)?.map_err(|refusal| refused(Refusal::Declaration(refusal)))?;
    let adopt = &declared.adopt;
    if !worktree.exists_unlinked(&format!("{}/{CHECK}", adopt.path))? {
        return Err(refused(Refusal::NotSynced {
            path: adopt.path.clone(),
        }));
    }
    let pins = pins(&worktree, &adopt.path);
    let (pins, pin_error) = match pins {
        Ok(Ok(pins)) => (pins, None),
        Ok(Err(found)) => return Err(refused(Refusal::LockFormat(found))),
        Err(err @ WorktreeError::TooLarge { .. }) => {
            (None, Some(format!("canon.lock could not be read: {err}")))
        }
        Err(err) => return Err(err.into()),
    };
    let side = match against.base {
        Some(rev) => Some((rev, base::read(ctx, root, rev, &adopt.path)?)),
        None => None,
    };
    let names = file_names(&worktree, adopt, pins.as_ref())?;
    let explicit = to.is_some() || canon.is_some();
    let (canon, standards, unreachable) =
        match measured(ctx, adopt, pins.as_ref(), &names, to, canon) {
            Ok(Some((measured, standards))) => (Some(measured), standards, None),
            Ok(None) => (None, Vec::new(), None),
            Err(err) if explicit => return Err(err.into_error(root)),
            Err(err) => (
                None,
                Vec::new(),
                Some(format!("the canon could not be read: {}", err.message())),
            ),
        };
    // Share the worktree with other checks, which only read it, and exclude
    // a writer while the vendor generation is read and stamped: ensure the
    // pin distances still describe the lock observed before measuring the
    // canon, and that check.sh was generated for this declaration.
    let hold = worktree.hold_root_shared()?;
    match (pin_error.is_some(), self::pins(&worktree, &adopt.path)) {
        (true, Err(WorktreeError::TooLarge { .. })) => {}
        (_, Ok(Err(found))) => return Err(refused(Refusal::LockFormat(found))),
        (false, Ok(Ok(current))) if pins == current => {}
        (_, Ok(Ok(_))) | (false, Err(WorktreeError::TooLarge { .. })) => {
            return Err(refused(Refusal::Changed));
        }
        (_, Err(err)) => return Err(err.into()),
    }
    fresh(&worktree, root, &declared, pins.as_ref(), &names)?;
    let base = match side {
        Some((rev, side)) => Some(base::compare(&worktree, root, rev, side, pins.as_ref())?),
        None => None,
    };
    let observed = generation(&worktree, adopt)?;
    drop(hold);
    let (ran, _, declaration) = run_unlocked(ctx, &worktree, adopt, root, &observed, || {
        adopter_problems(adopt, &worktree)
    })?;
    Ok(Outcome::Checked {
        root: root.to_path_buf(),
        path: adopt.path.clone(),
        ended: ran.ended,
        lines: ran.lines,
        truncated: ran.truncated,
        incomplete: ran.incomplete,
        unswept: ran.unswept,
        canon,
        standards,
        unreachable: match (pin_error, unreachable) {
            (Some(pin), Some(canon)) => Some(format!("{pin}; {canon}")),
            (Some(reason), None) | (None, Some(reason)) => Some(reason),
            (None, None) => None,
        },
        base,
        declaration,
    })
}

/// Run the `check.sh` that `canon.toml` at `root` places, as `check` runs
/// it and without measuring the pins: the same refusals (no script, a lock
/// format this tool does not read, a script generated for another
/// declaration, pins that changed before the script starts), the same
/// containment, and a run that spans a write to the vendor generation is
/// refused rather than reported.
pub(super) fn execute(ctx: &Ctx<'_>, root: &Path) -> Result<Executed, Error> {
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let worktree = Worktree::new(root.to_path_buf());
    let declared =
        declared(&worktree)?.map_err(|refusal| refused(Refusal::Declaration(refusal)))?;
    let adopt = &declared.adopt;
    if !worktree.exists_unlinked(&format!("{}/{CHECK}", adopt.path))? {
        return Err(refused(Refusal::NotSynced {
            path: adopt.path.clone(),
        }));
    }
    let read_pins = || match pins(&worktree, &adopt.path) {
        Ok(Ok(pins)) => Ok(pins),
        Ok(Err(found)) => Err(refused(Refusal::LockFormat(found))),
        Err(WorktreeError::TooLarge { .. }) => Ok(None),
        Err(err) => Err(err.into()),
    };
    // The walk covers the whole repository, so it runs before the lock is
    // taken and never excludes a writer (STD-03 R1). The pins decide whether
    // to walk, so they are read again under the lock.
    let pins = read_pins()?;
    let names = file_names(&worktree, adopt, pins.as_ref())?;
    let hold = worktree.hold_root_shared()?;
    if read_pins()? != pins {
        return Err(refused(Refusal::Changed));
    }
    fresh(&worktree, root, &declared, pins.as_ref(), &names)?;
    let observed = generation(&worktree, adopt)?;
    drop(hold);
    let (ran, diagnostics, ()) = run_unlocked(ctx, &worktree, adopt, root, &observed, || ())?;
    Ok(Executed {
        path: adopt.path.clone(),
        ran,
        diagnostics,
    })
}

/// The names of the repository's files, read when the profile in effect
/// depends on them: a format 2 lock with a declared profile. This walks the
/// whole tree, so no caller holds the worktree's lock across it.
fn file_names(
    worktree: &Worktree,
    adopt: &Adopt,
    pins: Option<&Lock>,
) -> Result<Vec<String>, WorktreeError> {
    if pins.is_some_and(|lock| lock.format == 2) && adopt.profile.is_some() {
        worktree.file_names()
    } else {
        Ok(Vec::new())
    }
}

/// Whether `check.sh` was generated for this declaration, with the
/// worktree's shared lock held: in format 2 its recorded profile and decline
/// list are the ones in effect, and `canon.toml` is still the text
/// `declared` read.
fn fresh(
    worktree: &Worktree,
    root: &Path,
    declared: &Declared,
    pins: Option<&Lock>,
    names: &[String],
) -> Result<(), Error> {
    if pins.is_none_or(|lock| lock.format != 2) {
        return Ok(());
    }
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let adopt = &declared.adopt;
    let script = worktree.read(&format!("{}/{CHECK}", adopt.path))?;
    let vocabulary = worktree.read(&format!("{}/{}", adopt.path, FILE))?;
    let (vocabulary, _) = vocabulary::parse(&String::from_utf8_lossy(&vocabulary));
    let effective = adopter::profile_in_effect(adopt, &vocabulary, names);
    let expected = vendor::check::effective_record(&effective);
    let script = String::from_utf8_lossy(&script);
    if !script.lines().any(|line| line == expected)
        || adopter::checks_stale(adopt, &script).is_some()
    {
        return Err(refused(Refusal::ChecksStale));
    }
    if worktree.read(config::FILE)? != declared.bytes {
        return Err(refused(Refusal::Changed));
    }
    Ok(())
}

/// Run `check.sh` and then `read` without the worktree's lock, then refuse
/// the run when the vendor generation is not the one `observed`.
///
/// The script is slow work, so it runs without the lock (STD-03 R1): a
/// writer may replace the generation meanwhile. The stamp is taken again
/// under the shared lock afterwards, and a run that spans a write is
/// refused rather than reported. Whatever the result takes from the vendored
/// files after the script is read in `read`, before that stamp, so no result
/// describes two generations.
fn run_unlocked<T>(
    ctx: &Ctx<'_>,
    worktree: &Worktree,
    adopt: &Adopt,
    root: &Path,
    observed: &Stamp,
    read: impl FnOnce() -> T,
) -> Result<(Ran, StderrDiagnostics, T), Error> {
    let (ran, diagnostics) = Script::new(root.to_path_buf(), ctx.state().check_vars().to_vec())
        .run(&adopt.path, scan_stderr)?;
    let read = read();
    let hold = worktree.hold_root_shared()?;
    let changed = generation(worktree, adopt)?.changed_since(observed);
    drop(hold);
    match changed {
        Some(path) => Err(Error::Refused {
            root: root.to_path_buf(),
            refusal: Refusal::Superseded { path },
        }),
        None => Ok((ran, diagnostics, read)),
    }
}

/// Extract cannot-run and refused-run diagnostics from all captured stderr
/// before display trimming.
fn scan_stderr(stderr: &str) -> StderrDiagnostics {
    let mut cannot_run = None;
    let mut refused_run = false;
    let mut fail_detail = None;
    for line in stderr.lines() {
        if cannot_run.is_none() {
            cannot_run = rule::cannot_run_line(line);
        }
        if rule::is_refused_line(line) {
            refused_run = true;
        }
        if fail_detail.is_none()
            && let Some((_, rest)) = line.split_once("FAIL: ")
        {
            fail_detail = Some(rest.to_owned());
        }
    }
    StderrDiagnostics {
        cannot_run,
        refused_run,
        fail_detail,
    }
}

/// The canon commit and each pin measured against it; `None` when no canon
/// is reachable and none was asked for.
fn measured(
    ctx: &Ctx<'_>,
    adopt: &Adopt,
    lock: Option<&Lock>,
    names: &[String],
    to: Option<&str>,
    canon: Option<&Path>,
) -> Result<Option<(Canon, Vec<Standard>)>, Unreachable> {
    match locate(ctx.state(), &adopt.canon, canon, to).map_err(Unreachable::Git)? {
        Located::Found(repository, rev) => {
            let head = head(&repository, &rev)?;
            let standards = measure(&repository, &head, lock, adopt, names)?;
            let measured = Canon {
                url: adopt.canon.clone(),
                commit: head.commit,
            };
            Ok(Some((measured, standards)))
        }
        Located::NotFetched | Located::NoDataDir if to.is_some() => {
            Err(Unreachable::Refused(Refusal::NotFetched {
                url: adopt.canon.clone(),
            }))
        }
        Located::NotFetched | Located::NoDataDir => Ok(None),
    }
}

/// The pins in `<path>/canon.lock`; none when it is missing or not a lock,
/// which `check.sh` reports as a failed integrity check. A lock of a format
/// this tool does not read is not that: the inner `Err` carries the format
/// found, so the caller refuses it rather than reading it as missing. A path the
/// worktree refuses (a link, a special file) is an error, and so is any
/// other read failure; the caller treats only [`WorktreeError::TooLarge`]
/// as an unavailable distance.
fn pins(worktree: &Worktree, path: &str) -> Result<Result<Option<Lock>, i64>, WorktreeError> {
    let bytes = match worktree.read(&format!("{path}/{LOCK}")) {
        Ok(bytes) => bytes,
        Err(WorktreeError::NotFound { .. }) => return Ok(Ok(None)),
        Err(err) => return Err(err),
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(Ok(None));
    };
    Ok(match Lock::parse(&text) {
        Ok(lock) => Ok(Some(lock)),
        Err(Unreadable::FormatUnsupported(found)) => Err(found),
        Err(Unreadable::Invalid(_)) => Ok(None),
    })
}

/// Each of `pins` against the canon at `head`: its version there, and its
/// directory's tree id when the version is the pinned one.
fn measure(
    repository: &Repository,
    head: &Head,
    lock: Option<&Lock>,
    adopt: &Adopt,
    names: &[String],
) -> Result<Vec<Standard>, Failure> {
    let Some(lock) = lock else {
        return Ok(Vec::new());
    };
    let pins = &lock.standard;
    let pinned = std::cell::OnceCell::new();
    let mut standards = Vec::with_capacity(pins.len());
    for pin in pins {
        let selected = match vendor::select(&head.tree, std::slice::from_ref(&pin.id)) {
            Ok(selected) => selected,
            Err(VendorRefusal::Unknown { .. }) => {
                standards.push(Standard {
                    id: pin.id.clone(),
                    pinned: pin.version,
                    current: None,
                    distance: Distance::Missing,
                });
                continue;
            }
            Err(refusal) => return Err(Failure::Refused(CanonRefusal::Vendor(refusal))),
        };
        let Some(chosen) = selected.first() else {
            continue;
        };
        let rules = format!("{}/{}.md", chosen.directory, chosen.id);
        let current = head
            .tree
            .text(&rules)
            .and_then(|text| frontmatter::version(&frontmatter::fields(&text)));
        let found = current.map_or(Found::Unreadable, Found::Version);
        let same_tree = if current == Some(pin.version) {
            let directory = format!("{}/{}", head.canon.path, chosen.directory);
            Some(
                repository.standard_tree_id(&head.commit, &directory, head.canon.format)?
                    == pin.tree,
            )
        } else {
            None
        };
        let mut distance = distance::measure(pin.version, found, same_tree);
        if distance == Distance::Behind
            && head.canon.format == 2
            && pinned
                .get_or_init(|| Head::pinned(repository, lock))
                .as_ref()
                .is_some_and(|old| old.same_binding(repository, pin, &head.tree, adopt, names))
        {
            distance = Distance::Inapplicable;
        }
        standards.push(Standard {
            id: pin.id.clone(),
            pinned: pin.version,
            current,
            distance,
        });
    }
    Ok(standards)
}
