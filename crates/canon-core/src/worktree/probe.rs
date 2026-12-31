//! Test-only failure injection for the write path: thread-local probes, their
//! installers, and the hooks the write path calls, each with a no-op twin in
//! production builds.

#[cfg(test)]
use std::cell::Cell;
use std::path::Path;

/// Test-only predicate selecting paths whose undo removal should fail.
#[cfg(test)]
pub(crate) type UndoCleanupProbe = fn(&Path) -> bool;

/// Test hook for a completed directory rename.
#[cfg(test)]
type DirRenameProbe = fn(&Path, &Path);

/// Test hook after [`super::Worktree::stamp`] captures its paths.
#[cfg(test)]
type AfterStampProbe = Box<dyn FnMut(&Path, &[&str])>;

// A unit test on this thread replaces the linked target after the link and
// before rollback unlinks it, or supplies the post-link failure. Production
// builds omit both. They are thread-local so another test cannot observe
// them (STD-04 R6).
#[cfg(test)]
thread_local! {
    static AFTER_LINK: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
    static POST_LINK_ERROR: Cell<Option<std::io::Error>> = const { Cell::new(None) };
    static UNDO_CLEANUP_FAILURE: Cell<Option<UndoCleanupProbe>> = const { Cell::new(None) };
    static BEFORE_COMPARE: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
    pub(super) static AFTER_COMPARE: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    static AFTER_STAMP: Cell<Option<AfterStampProbe>> = const { Cell::new(None) };
    static SYNC_FAILS_AT: Cell<Option<u32>> = const { Cell::new(None) };
    static DIR_REMOVAL_FAILURE: Cell<Option<UndoCleanupProbe>> = const { Cell::new(None) };
    static AFTER_DIR_RENAME: Cell<Option<DirRenameProbe>> = const { Cell::new(None) };
}

/// Invoke a test hook after a directory rename and before syncing its parent.
pub(super) fn after_dir_rename(source: &Path, target: &Path) {
    #[cfg(test)]
    AFTER_DIR_RENAME.with(|slot| {
        if let Some(probe) = slot.get() {
            probe(source, target);
        }
    });
    #[cfg(not(test))]
    let _ = (source, target);
}

/// Install a thread-local directory rename hook.
#[cfg(test)]
pub(crate) fn install_after_dir_rename(probe: Option<fn(&Path, &Path)>) {
    AFTER_DIR_RENAME.with(|slot| slot.set(probe));
}

/// The failure a test injected for this directory sync, if this is the one
/// it counted down to. Always `None` in production.
#[cfg(unix)]
pub(super) fn injected_sync_failure() -> Option<std::io::Error> {
    #[cfg(test)]
    {
        let fails = SYNC_FAILS_AT.with(|slot| match slot.get() {
            Some(1) => {
                slot.set(None);
                true
            }
            Some(left) => {
                slot.set(Some(left - 1));
                false
            }
            None => false,
        });
        if fails {
            return Some(std::io::Error::other("injected directory sync failure"));
        }
    }
    None
}

/// Run this thread's test probe, if one was installed. Empty in production.
#[cfg(test)]
pub(super) fn before_rollback(full: &Path) {
    AFTER_LINK.with(|slot| {
        if let Some(probe) = slot.get() {
            probe(full);
        }
    });
}

#[cfg(not(test))]
pub(super) fn before_rollback(_full: &Path) {}

/// Run this thread's compare probe, if one was installed: a test edits the
/// file here, after the replacement is staged and before it is compared.
/// Empty in production.
#[cfg(test)]
pub(super) fn before_compare(full: &Path) {
    BEFORE_COMPARE.with(|slot| {
        if let Some(probe) = slot.get() {
            probe(full);
        }
    });
}

#[cfg(not(test))]
pub(super) fn before_compare(_full: &Path) {}

/// Install `probe` to run before [`Worktree::replace_unchanged`] compares
/// on this thread. `None` clears it. Only a test calls this.
#[cfg(test)]
pub(crate) fn install_before_compare(probe: Option<fn(&Path)>) {
    BEFORE_COMPARE.with(|slot| slot.set(probe));
}

/// Run `probe` once after this thread's next successful replacement
/// comparison and before its rename.
#[cfg(test)]
pub(crate) fn install_after_compare(probe: impl FnOnce() + 'static) {
    AFTER_COMPARE.with(|slot| slot.set(Some(Box::new(probe))));
}

/// Invoke this thread's post-stamp probe, if installed. Empty in production.
pub(super) fn after_stamp(root: &Path, paths: &[&str]) {
    #[cfg(test)]
    if let Some(mut probe) = AFTER_STAMP.with(Cell::take) {
        probe(root, paths);
        AFTER_STAMP.with(|slot| {
            let replacement = slot.take();
            slot.set(replacement.or(Some(probe)));
        });
    }
    #[cfg(not(test))]
    let _ = (root, paths);
}

/// Install `probe` to run after [`super::Worktree::stamp`] on this thread.
/// Only a test calls this.
#[cfg(test)]
pub(crate) fn install_after_stamp(probe: impl FnMut(&Path, &[&str]) + 'static) {
    AFTER_STAMP.with(|slot| slot.set(Some(Box::new(probe))));
}

/// Clear any [`install_after_stamp`] hook on this thread.
#[cfg(test)]
pub(crate) fn clear_after_stamp() {
    AFTER_STAMP.with(|slot| slot.set(None));
}

/// The post-link failure a test injected for the next link, if any.
pub(super) fn take_post_link_error() -> Option<std::io::Error> {
    #[cfg(test)]
    {
        POST_LINK_ERROR.with(Cell::take)
    }
    #[cfg(not(test))]
    {
        None
    }
}

/// A test's synthetic refusal, if one was installed for this undo path.
pub(super) fn undo_cleanup_failure(path: &Path) -> Option<std::io::Error> {
    #[cfg(test)]
    {
        if UNDO_CLEANUP_FAILURE.with(|slot| slot.get().is_some_and(|fails| fails(path))) {
            return Some(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected undo cleanup failure",
            ));
        }
    }
    #[cfg(not(test))]
    let _ = path;
    None
}

/// A test's synthetic refusal, if one was installed for this directory removal.
pub(super) fn dir_removal_failure(path: &Path) -> Option<std::io::Error> {
    #[cfg(test)]
    {
        if DIR_REMOVAL_FAILURE.with(|slot| slot.get().is_some_and(|fails| fails(path))) {
            return Some(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected directory removal failure",
            ));
        }
    }
    #[cfg(not(test))]
    let _ = path;
    None
}

/// Refuse [`Worktree::remove_dir`] on the paths `fails` selects, on this
/// thread. `None` clears the test hook.
#[cfg(test)]
pub(crate) fn fail_dir_removal_when(fails: Option<UndoCleanupProbe>) {
    DIR_REMOVAL_FAILURE.with(|slot| slot.set(fails));
}

/// Install `probe` for the next failed-create rollback on this thread.
/// `None` clears it. Only a test calls this.
#[cfg(test)]
pub(crate) fn install_after_link(probe: Option<fn(&Path)>) {
    AFTER_LINK.with(|slot| slot.set(probe));
}

/// Make the next successful link fail with `source` before its staged name
/// is removed, so rollback runs. `None` clears it. Only a test calls this.
#[cfg(test)]
pub(crate) fn fail_next_create_after_link(source: Option<std::io::Error>) {
    POST_LINK_ERROR.with(|slot| slot.set(source));
}

/// Fail the `nth` directory sync from now on this thread (1 is the next),
/// once: the rename before it has happened. `None` clears it. Only a test
/// calls this.
#[cfg(test)]
pub(crate) fn fail_sync_at(nth: Option<u32>) {
    SYNC_FAILS_AT.with(|slot| slot.set(nth));
}

/// Refuse undo removals selected by `fails`. `None` clears the test hook.
#[cfg(test)]
pub(crate) fn fail_undo_cleanup_when(fails: Option<UndoCleanupProbe>) {
    UNDO_CLEANUP_FAILURE.with(|slot| slot.set(fails));
}
