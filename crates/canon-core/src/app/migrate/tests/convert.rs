//! A linked file whose cleanup fails is a partial migration rollback.
//! The probe is the fault seam (STD-04 R23).

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files; production code may not"
)]

use crate::app::migrate::{self, Command};
use crate::composition::{Runtime, State};
use crate::worktree::Error as WorktreeError;
use canon_store::Store;
use cw_app::{Origin, Surface};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

const RULES: &str = "docs/standards/STD-01-example/rules.toml";

const STANDARD: &str = "\
---
id: STD-01-example
title: Example
summary: \"A rule.\"
tags: [standard]
version: 1
created_date: 2026-01-01
updated_date: 2026-01-01
last_validated: 2026-01-01
---

## Rules

- **R1.** A rule.
";

/// Clears the thread-local create probes, including when the test panics.
struct ClearHooks;

impl Drop for ClearHooks {
    fn drop(&mut self) {
        crate::worktree::install_after_link(None);
        crate::worktree::fail_next_create_after_link(None);
    }
}

/// Puts the directory mode back so the temporary root can be removed.
struct RestoreMode {
    directory: PathBuf,
    mode: std::fs::Permissions,
}

impl Drop for RestoreMode {
    fn drop(&mut self) {
        let _ignored = std::fs::set_permissions(&self.directory, self.mode.clone());
    }
}

/// Drop write permission so rollback cannot unlink the linked target.
fn refuse_unlink(full: &Path) {
    let parent = full.parent().expect("linked file has a parent");
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o555)).unwrap();
}

/// The path and error kind of an [`WorktreeError::Io`].
fn io_fault(error: &WorktreeError) -> Option<(&str, std::io::ErrorKind)> {
    error.io().map(|(path, source)| (path, source.kind()))
}

/// One legacy standard that lints clean once its index is added.
fn write_standard(root: &Path) {
    let dir = root.join("docs/standards/STD-01-example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("STD-01.md"), STANDARD).unwrap();
    std::fs::write(dir.join("why.md"), "- **R1.** Because.\n").unwrap();
    std::fs::write(
        dir.join("checks.md"),
        "| Rule | Gate |\n|---|---|\n| R1 | review-only |\n",
    )
    .unwrap();
    std::fs::write(dir.join("exemplars.md"), "# Exemplars\n\nA rule.\n").unwrap();
    std::fs::write(
        dir.join("CHANGELOG.md"),
        "- v1 (2026-01-01): initial, R1.\n",
    )
    .unwrap();
}

#[test]
fn failed_cleanup_of_a_newly_linked_target_reports_the_partial_rollback() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let repo = temp.path().join("repo");
    write_standard(&repo);
    let standard_dir = repo.join("docs/standards/STD-01-example");
    let original = std::fs::metadata(&standard_dir).unwrap().permissions();
    let _restore = RestoreMode {
        directory: standard_dir,
        mode: original,
    };
    let _clear = ClearHooks;
    crate::worktree::install_after_link(Some(refuse_unlink));
    crate::worktree::fail_next_create_after_link(Some(std::io::Error::new(
        std::io::ErrorKind::QuotaExceeded,
        "post-link directory sync failed",
    )));

    let runtime = Runtime::new(temp.path(), State::new(Store::open(temp.path())));
    let origin = Origin::new(Surface::CLI, None);
    let (outcome, audit) = migrate::exec(
        &runtime,
        &origin,
        Command::Convert {
            root: repo.clone(),
            name: "example".to_owned(),
            path: Some("docs/standards".to_owned()),
        },
    )
    .into_parts();
    let reported = outcome.expect_err("post-link failure and failed cleanup");
    let _warning = audit.settle();

    let migrate::Error::Rollback {
        write,
        cleanup,
        remaining,
    } = reported
        .downcast_ref::<migrate::Error>()
        .unwrap_or_else(|| panic!("partial rollback must be a migrate error, got {reported:?}"))
    else {
        panic!("migration must report the partial rollback, got {reported:?}");
    };
    assert_eq!(
        io_fault(write),
        Some((RULES, std::io::ErrorKind::QuotaExceeded)),
        "the original post-link failure must be kept"
    );
    assert_eq!(
        cleanup.len(),
        2,
        "each cleanup failure must be kept: {cleanup:?}"
    );
    assert_eq!(
        io_fault(&cleanup[0]),
        Some((RULES, std::io::ErrorKind::PermissionDenied)),
        "failed unlink of the linked target"
    );
    let (staged, staged_kind) = io_fault(&cleanup[1]).expect("staged cleanup is an io error");
    assert_eq!(staged_kind, std::io::ErrorKind::PermissionDenied);
    assert!(
        staged.starts_with("docs/standards/STD-01-example/.canon-") && staged.ends_with(".tmp"),
        "staged cleanup must be named by its own path, not the destination: {staged}"
    );
    assert_eq!(remaining, &vec![RULES.to_owned(), staged.to_owned()]);
    let linked = std::fs::read(repo.join(RULES)).expect("linked target remains");
    assert!(linked.starts_with(b"[R1]\n"), "the linked index remains");
    assert!(repo.join(staged).is_file(), "the staged file remains");
    assert!(!repo.join("canon.toml").exists());
}
