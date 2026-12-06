//! `check`: read the declaration, measure each pin in `canon.lock`
//! against the canon when it is reachable, then run `check.sh`. The canon
//! is measured first, so a `--to` that names no commit is refused before
//! anything runs; it is read from git objects and never fetched.

use super::{Canon, Error, Outcome, Refusal, Standard};
use crate::app::fetch::declared;
use crate::app::sync::{Failure, Head, Located, Refusal as CanonRefusal, head, locate};
use crate::composition::Ctx;
use crate::format::config::Adopt;
use crate::format::frontmatter;
use crate::format::vendor::distance::{self, Distance, Found};
use crate::format::vendor::lock::{Lock, Pin, Unreadable};
use crate::format::vendor::{self, CHECK, LOCK, Refusal as VendorRefusal};
use crate::git::{Error as GitError, Repository};
use crate::script::Script;
use crate::worktree::{Error as WorktreeError, Worktree};
use std::path::Path;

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

/// Run the `check.sh` that `canon.toml` at `root` places, measuring the
/// pins against `to` or the default commit of the local clone `canon` or
/// the mirror.
pub(super) fn check(
    ctx: &Ctx<'_>,
    root: &Path,
    to: Option<&str>,
    canon: Option<&Path>,
) -> Result<Outcome, Error> {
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
        Err(err @ WorktreeError::TooLarge { .. }) => (
            Vec::new(),
            Some(format!("canon.lock could not be read: {err}")),
        ),
        Err(err) => return Err(err.into()),
    };
    let state = ctx.state();
    let explicit = to.is_some() || canon.is_some();
    let (canon, standards, unreachable) = match measured(ctx, adopt, &pins, to, canon) {
        Ok(Some((measured, standards))) => (Some(measured), standards, None),
        Ok(None) => (None, Vec::new(), None),
        Err(err) if explicit => return Err(err.into_error(root)),
        Err(err) => (
            None,
            Vec::new(),
            Some(format!("the canon could not be read: {}", err.message())),
        ),
    };
    // Share the worktree with other checks, which only read it, and
    // exclude sync while the script verifies the vendor generation; then
    // ensure the pin distances still describe the lock observed before
    // measuring the canon.
    let _hold = worktree.hold_root_shared()?;
    match (pin_error.is_some(), self::pins(&worktree, &adopt.path)) {
        (true, Err(WorktreeError::TooLarge { .. })) => {}
        (_, Ok(Err(found))) => return Err(refused(Refusal::LockFormat(found))),
        (false, Ok(Ok(current))) if pins == current => {}
        (_, Ok(Ok(_))) | (false, Err(WorktreeError::TooLarge { .. })) => {
            return Err(refused(Refusal::Changed));
        }
        (_, Err(err)) => return Err(err.into()),
    }
    let ran = Script::new(root.to_path_buf(), state.check_vars().to_vec()).run(&adopt.path)?;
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
    })
}

/// The canon commit and each pin measured against it; `None` when no canon
/// is reachable and none was asked for.
fn measured(
    ctx: &Ctx<'_>,
    adopt: &Adopt,
    pins: &[Pin],
    to: Option<&str>,
    canon: Option<&Path>,
) -> Result<Option<(Canon, Vec<Standard>)>, Unreachable> {
    match locate(ctx.state(), &adopt.canon, canon).map_err(Unreachable::Git)? {
        Located::Found(repository, default) => {
            let head = head(&repository, to.unwrap_or(default))?;
            let standards = measure(&repository, &head, pins)?;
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
fn pins(worktree: &Worktree, path: &str) -> Result<Result<Vec<Pin>, i64>, WorktreeError> {
    let bytes = match worktree.read(&format!("{path}/{LOCK}")) {
        Ok(bytes) => bytes,
        Err(WorktreeError::NotFound { .. }) => return Ok(Ok(Vec::new())),
        Err(err) => return Err(err),
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(Ok(Vec::new()));
    };
    Ok(match Lock::parse(&text) {
        Ok(lock) => Ok(lock.standard),
        Err(Unreadable::FormatUnsupported(found)) => Err(found),
        Err(Unreadable::Invalid(_)) => Ok(Vec::new()),
    })
}

/// Each of `pins` against the canon at `head`: its version there, and its
/// directory's tree id when the version is the pinned one.
fn measure(repository: &Repository, head: &Head, pins: &[Pin]) -> Result<Vec<Standard>, Failure> {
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
            .and_then(|text| frontmatter::fields(&text).get("version").cloned())
            .and_then(|raw| frontmatter::positive(&raw));
        let found = current.map_or(Found::Unreadable, Found::Version);
        let same_tree = if current == Some(pin.version) {
            let directory = format!("{}/{}", head.path, chosen.directory);
            Some(repository.tree_id(&head.commit, &directory)? == pin.tree)
        } else {
            None
        };
        let distance = distance::measure(pin.version, found, same_tree);
        standards.push(Standard {
            id: pin.id.clone(),
            pinned: pin.version,
            current,
            distance,
        });
    }
    Ok(standards)
}
