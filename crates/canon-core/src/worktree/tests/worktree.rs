//! A replacement during failed-create rollback survives, and the failure is
//! still reported. The probe is the interleaving seam (STD-04 R23).

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files; production code may not"
)]

use crate::worktree::{Mode, Worktree};
use cw_testkit::TempRoot;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

/// Clears the thread-local probe, including when the test panics.
struct ClearAfterLink;

impl Drop for ClearAfterLink {
    fn drop(&mut self) {
        crate::worktree::install_after_link(None);
    }
}

/// Replace the linked target with a peer's file. Installed only on this test's
/// thread, between the link and rollback.
fn replace_with_sentinel(full: &Path) {
    std::fs::remove_file(full).unwrap();
    std::fs::write(full, b"kept-by-peer\n").unwrap();
}

#[test]
#[expect(
    clippy::print_stderr,
    reason = "a skipped test names the missing capability (STD-04 R8)"
)]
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
        eprintln!(
            "skip: directory sync cannot be forced to fail on this host, \
             so the replacement check did not run"
        );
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
        "io_failed",
        "failed create must still be reported"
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
