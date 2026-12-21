//! Unit tests for the `git` module, one file per source file (STD-02 R19).

mod mirror;

use cw_testkit::TempRoot;
use std::ffi::OsString;

use crate::git::{Error, Repository};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test sets up a repository with files and git; production code may not"
)]
fn a_tree_or_empty_is_empty_where_the_path_is_absent_and_reads_the_rest_as_tree_does() {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("repo");
    std::fs::create_dir_all(dir.join("standards")).unwrap();
    std::fs::write(dir.join("standards/a.md"), b"a\n").unwrap();
    std::fs::write(dir.join("file"), b"f\n").unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "repo",
        ],
    ] {
        let out = temp
            .command("git")
            .arg("-C")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }
    let repository = Repository::new(dir, Some(OsString::from(SEARCH_PATH)));
    let head = repository.commit("HEAD").unwrap();

    let present = repository.tree_or_empty(&head, "standards").unwrap();
    assert_eq!(present.text("a.md").as_deref(), Some("a\n"));
    for path in ["missing", "file"] {
        let tree = repository.tree_or_empty(&head, path).unwrap();
        assert_eq!(tree, crate::format::Tree::default(), "{path}");
    }
    let unknown = repository.tree_or_empty(&"0".repeat(40), "standards");
    assert!(
        matches!(unknown, Err(Error::RevUnknown { .. })),
        "{unknown:?}"
    );
}
