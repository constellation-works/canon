//! `check --base`: read the repository's `canon.baseline` and the pinned
//! trees of its `canon.lock` at the base commit, from git objects, and
//! compare them with the working tree's under the shared lock `check`
//! already holds. A base that cannot be read is a refusal, never a pass.

use std::collections::BTreeMap;
use std::path::Path;

use super::{Base, Error, Refusal, rule};
use crate::composition::Ctx;
use crate::format::baseline::{self, Entry};
use crate::format::config;
use crate::format::vendor::LOCK;
use crate::format::vendor::lock::Lock;
use crate::git::{Error as GitError, Repository};
use crate::worktree::{Error as WorktreeError, Worktree};

/// The baseline and the pinned trees at the base commit.
pub(super) struct Side {
    /// The base commit's full id.
    commit: String,
    /// The baseline's entries; none without the file.
    entries: Vec<Entry>,
    /// Each pinned standard's tree id, by id; none without a lock.
    trees: BTreeMap<String, String>,
}

/// The baseline and the pins of the repository at `root` as the commit
/// `rev` holds them. The lock is read where that commit's own declaration
/// places it, or at `path`, the current one, when it has none.
///
/// # Errors
///
/// [`Error::Git`] when `rev` names no commit or a file cannot be read from
/// it, and [`Refusal::BaseUnreadable`] when its declaration or lock does not
/// parse.
pub(super) fn read(ctx: &Ctx<'_>, root: &Path, rev: &str, path: &str) -> Result<Side, Error> {
    let unreadable = |file: String, why: String| Error::Refused {
        root: root.to_path_buf(),
        refusal: Refusal::BaseUnreadable {
            rev: rev.to_owned(),
            file,
            why,
        },
    };
    let repository = Repository::new(root.to_path_buf(), ctx.state().search_path().cloned());
    let commit = repository.commit(rev)?;
    let declared = match optional(repository.read(&commit, config::FILE))? {
        None => None,
        Some(bytes) => {
            let parsed = std::str::from_utf8(&bytes)
                .map_err(|_| "it is not valid UTF-8".to_owned())
                .and_then(|text| {
                    config::read(text).map_err(|refusal| refusal.message_for(config::LATEST))
                })
                .map_err(|why| unreadable(config::FILE.to_owned(), why))?;
            parsed.adopt.map(|adopt| adopt.path)
        }
    };
    let lock_file = format!("{}/{LOCK}", declared.as_deref().unwrap_or(path));
    let trees = match optional(repository.read(&commit, &lock_file))? {
        None => BTreeMap::new(),
        Some(bytes) => {
            let lock = std::str::from_utf8(&bytes)
                .map_err(|_| "it is not valid UTF-8".to_owned())
                .and_then(|text| Lock::parse(text).map_err(|refusal| refusal.message()))
                .map_err(|why| unreadable(lock_file.clone(), why))?;
            trees(&lock)
        }
    };
    let entries = optional(repository.read(&commit, baseline::FILE))?
        .map(|bytes| baseline::parse(&String::from_utf8_lossy(&bytes)).0)
        .unwrap_or_default();
    Ok(Side {
        commit,
        entries,
        trees,
    })
}

/// Compare the working tree's baseline with `side`, the base `rev`'s, with
/// the shared lock held: refuse an entry that is new or higher while the
/// pinned tree of its standard in `pins` is the base's, and name the ones a
/// moved pin admits. A pin that cannot be read moves nothing.
///
/// # Errors
///
/// [`Refusal::BaselineRaised`] for such an entry, and [`Error::Worktree`]
/// when the working tree's baseline cannot be read.
pub(super) fn compare(
    worktree: &Worktree,
    root: &Path,
    rev: &str,
    side: Side,
    pins: Option<&Lock>,
) -> Result<Base, Error> {
    let current = match worktree.read(baseline::FILE) {
        Ok(bytes) => baseline::parse(&String::from_utf8_lossy(&bytes)).0,
        Err(WorktreeError::NotFound { .. }) => Vec::new(),
        Err(err) => return Err(err.into()),
    };
    let now = pins.map(trees).unwrap_or_default();
    let (raised, admitted) = rule::ratchet(&current, &side.entries, |standard| {
        now.get(standard)
            .is_some_and(|tree| side.trees.get(standard) != Some(tree))
    });
    if !raised.is_empty() {
        return Err(Error::Refused {
            root: root.to_path_buf(),
            refusal: Refusal::BaselineRaised {
                rev: rev.to_owned(),
                raised,
            },
        });
    }
    Ok(Base {
        rev: rev.to_owned(),
        commit: side.commit,
        admitted,
    })
}

/// Each pinned standard's tree id, by id.
fn trees(lock: &Lock) -> BTreeMap<String, String> {
    lock.standard
        .iter()
        .map(|pin| (pin.id.clone(), pin.tree.clone()))
        .collect()
}

/// A file read from git, `None` when the commit has nothing at its path.
fn optional(read: Result<Vec<u8>, GitError>) -> Result<Option<Vec<u8>>, GitError> {
    match read {
        Ok(bytes) => Ok(Some(bytes)),
        Err(GitError::NotFound { .. }) => Ok(None),
        Err(err) => Err(err),
    }
}
