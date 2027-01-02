//! `create` and `replace_unchanged`: a replacement during failed-create
//! rollback survives and the failure is still reported, and a file changed
//! after the read is refused. The probe is the interleaving seam (STD-04 R23).
//!
//! STD-04 R23: failed-create rollback and peer replacement need the in-process interleaving probe.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files; production code may not"
)]

use cw_testkit::TempRoot;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::worktree::{Error, Mode, Worktree};

/// Clears the thread-local probe, including when the test panics.
struct ClearAfterLink;

impl Drop for ClearAfterLink {
    fn drop(&mut self) {
        crate::worktree::install_after_link(None);
        crate::worktree::fail_next_create_after_link(None);
        crate::worktree::fail_undo_cleanup_when(None);
        crate::worktree::install_before_compare(None);
    }
}

/// Replace the linked target with a peer's file. Installed only on this test's
/// thread, between the link and rollback.
fn replace_with_sentinel(full: &Path) {
    std::fs::remove_file(full).unwrap();
    std::fs::write(full, b"kept-by-peer\n").unwrap();
}

#[test]
fn a_replacement_survives_failed_create_cleanup_and_the_failure_is_reported() {
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    let tree = Worktree::new(root);
    let directory = tree.root().join("docs");
    let original = std::fs::metadata(&directory).unwrap().permissions();
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o300)).unwrap();
    if std::fs::File::open(&directory).is_ok() {
        std::fs::set_permissions(&directory, original).unwrap();
        let reason = concat!(
            "skip: this caller can bypass directory read permissions; the rollback ",
            "assertions did not run (needs a caller without DAC read/search privilege)",
        );
        assert!(std::env::var_os("CI").is_none(), "{reason}");
        writeln!(std::io::stderr().lock(), "{reason}").unwrap();
        return;
    }

    let _clear = ClearAfterLink;
    crate::worktree::install_after_link(Some(replace_with_sentinel));
    let error = tree
        .create("docs/rules.toml", b"created\n", Mode::Plain)
        .unwrap_err();
    std::fs::set_permissions(&directory, original).unwrap();

    assert_eq!(
        error.code(),
        "create_undo_failed",
        "failed create and failed cleanup must both be reported"
    );
    let Error::Undo {
        cause,
        cleanup,
        remaining,
    } = error
    else {
        panic!("a failed undo must keep the create failure and the cleanup failure");
    };
    let Error::Io {
        path,
        cause: source,
    } = cause.as_ref()
    else {
        panic!("the create failure must name the destination, got {cause:?}");
    };
    assert_eq!(path, "docs/rules.toml");
    assert_eq!(source.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(
        cleanup.iter().any(|error| matches!(
            error,
            Error::Io { path, cause: source }
                if path == "docs" && source.kind() == std::io::ErrorKind::PermissionDenied
        )),
        "directory sync cleanup must be named by the directory, got {cleanup:?}"
    );
    assert!(
        remaining.is_empty(),
        "a replaced target is kept, not reported as a failed removal"
    );
    assert_eq!(
        std::fs::read(tree.root().join("docs/rules.toml")).unwrap(),
        b"kept-by-peer\n",
        "replacement must survive failed-create cleanup"
    );
    let leftovers: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert_eq!(leftovers, Vec::<String>::new());
}

/// An edit through the public link changes both names of the same file.
fn edit_linked(full: &Path) {
    std::fs::write(full, b"peer edit\n").unwrap();
}

#[test]
fn failed_create_keeps_an_edit_but_releases_its_temporary_link() {
    let temp = TempRoot::new("CANON").unwrap();
    let tree = Worktree::new(temp.path().join("repo"));
    tree.make_root().unwrap();
    let _clear = ClearAfterLink;
    crate::worktree::install_after_link(Some(edit_linked));
    crate::worktree::fail_next_create_after_link(Some(std::io::Error::other("post-link failure")));
    let error = tree.create("file", b"original\n", Mode::Plain).unwrap_err();
    assert_eq!(error.code(), "io_failed");
    assert_eq!(tree.read("file").unwrap(), b"peer edit\n");
    assert_eq!(std::fs::read_dir(tree.root()).unwrap().count(), 1);
}

#[test]
fn a_post_link_failure_whose_undo_succeeds_reports_only_that_failure() {
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    let tree = Worktree::new(root);
    let _clear = ClearAfterLink;
    crate::worktree::fail_next_create_after_link(Some(std::io::Error::new(
        std::io::ErrorKind::QuotaExceeded,
        "post-link directory sync failed",
    )));
    let error = tree
        .create("docs/rules.toml", b"created\n", Mode::Plain)
        .unwrap_err();
    assert_eq!(error.code(), "io_failed");
    let Error::Io {
        path,
        cause: source,
    } = error
    else {
        panic!("successful undo must keep only the post-link failure, got {error:?}");
    };
    assert_eq!(path, "docs/rules.toml");
    assert_eq!(source.kind(), std::io::ErrorKind::QuotaExceeded);
    assert!(!tree.root().join("docs/rules.toml").exists());
    let leftovers: Vec<_> = std::fs::read_dir(tree.root().join("docs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert_eq!(leftovers, Vec::<String>::new());
}

/// A peer's edit of `canon.toml`, between the reader's read and its rename.
fn peer_edits(full: &Path) {
    std::fs::write(full, b"[adopt]\ncanon = \"u\"\nstandards = [\"STD-09\"]\n").unwrap();
}

#[test]
fn a_file_changed_after_the_read_is_refused_and_the_peers_edit_kept() {
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let read = b"[adopt]\ncanon = \"u\"\nstandards = []\n";
    std::fs::write(root.join("canon.toml"), read).unwrap();
    let tree = Worktree::new(root.clone());
    let _clear = ClearAfterLink;
    crate::worktree::install_before_compare(Some(peer_edits));

    let error = tree
        .replace_unchanged("canon.toml", read, b"mine\n")
        .unwrap_err();

    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(
        std::fs::read(root.join("canon.toml")).unwrap(),
        b"[adopt]\ncanon = \"u\"\nstandards = [\"STD-09\"]\n"
    );
    let names: Vec<_> = std::fs::read_dir(&root).unwrap().collect();
    assert_eq!(names.len(), 1, "nothing staged is left: {names:?}");
}

#[test]
fn an_unchanged_file_is_replaced_keeping_its_mode() {
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("canon.toml"), b"old\n").unwrap();
    std::fs::set_permissions(
        root.join("canon.toml"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let tree = Worktree::new(root.clone());

    tree.replace_unchanged("canon.toml", b"old\n", b"new\n")
        .unwrap();

    assert_eq!(std::fs::read(root.join("canon.toml")).unwrap(), b"new\n");
    let mode = std::fs::metadata(root.join("canon.toml"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}
