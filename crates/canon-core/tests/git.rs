//! Reading a commit's files from git objects: what a commit holds, never the
//! working tree, with the working tree's path and size rules. Each test builds
//! a real repository in its own temporary root (STD-03 R20).
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up a repository with files and git; production code may not"
)]
#![cfg(unix)]

use canon_core::format::FileKind;
use canon_core::git::Repository;
use canon_core::worktree::FILE_CAP;
use cw_testkit::TempRoot;
use std::ffi::OsString;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

/// The system's program directories, where the tests find `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// A temporary root holding `repo/`, a repository with one commit.
struct Fixture {
    temp: TempRoot,
    root: PathBuf,
}

impl Fixture {
    /// `repo/` with `docs/a.md`, an executable `docs/check.sh`, a link
    /// `docs/link` and `docs2/b.md`, all committed.
    fn new() -> Self {
        let temp = TempRoot::new("CANON").unwrap();
        let root = temp.path().join("repo");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(root.join("docs2")).unwrap();
        std::fs::write(root.join("docs/a.md"), "a\n").unwrap();
        std::fs::write(root.join("docs/check.sh"), "#!/bin/sh\n").unwrap();
        let script = root.join("docs/check.sh");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        symlink("a.md", root.join("docs/link")).unwrap();
        std::fs::write(root.join("docs2/b.md"), "b\n").unwrap();
        let fixture = Self { temp, root };
        fixture.git(&["init", "-q"]);
        fixture.commit_all("first");
        fixture
    }

    /// Run `git` in the repository, through the isolated child environment.
    fn git(&self, args: &[&str]) -> String {
        let output = self
            .temp
            .command("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// Stage everything and commit it.
    fn commit_all(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    /// The repository, reading through the system's `git`.
    fn repository(&self) -> Repository {
        Repository::new(self.root.clone(), Some(OsString::from(SEARCH_PATH)))
    }

    /// A path in the working tree.
    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
}

/// The paths and kinds of a tree, in order.
fn kinds(tree: &canon_core::format::Tree) -> Vec<(&str, FileKind)> {
    tree.files
        .iter()
        .map(|(path, file)| (path.as_str(), file.kind))
        .collect()
}

#[test]
fn a_commit_is_named_by_its_full_id() {
    let fixture = Fixture::new();
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let repository = fixture.repository();
    assert_eq!(repository.commit("HEAD").unwrap(), head);
    assert_eq!(repository.commit(&head[..7]).unwrap(), head);
}

#[test]
fn a_revision_that_is_an_option_or_names_nothing_is_refused() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    for rev in ["", "-h", "--all", "HEAD\nHEAD"] {
        assert_eq!(
            repository.commit(rev).unwrap_err().code(),
            "rev_invalid",
            "{rev:?}"
        );
    }
    assert_eq!(
        repository.commit("no-such-branch").unwrap_err().code(),
        "rev_unknown"
    );
    let blob = fixture.git(&["rev-parse", "HEAD:docs/a.md"]);
    assert_eq!(repository.commit(&blob).unwrap_err().code(), "rev_unknown");
}

#[test]
fn a_tree_holds_the_commit_and_never_the_working_tree() {
    let fixture = Fixture::new();
    std::fs::write(fixture.path("docs/a.md"), "changed\n").unwrap();
    std::fs::write(fixture.path("docs/new.md"), "new\n").unwrap();
    let tree = fixture.repository().tree("HEAD", "docs").unwrap();
    assert_eq!(
        kinds(&tree),
        vec![
            ("a.md", FileKind::Regular),
            ("check.sh", FileKind::Executable),
            ("link", FileKind::Other),
        ]
    );
    assert_eq!(tree.text("a.md").as_deref(), Some("a\n"));
    assert!(tree.files["link"].bytes.is_empty());
}

#[test]
fn a_tree_of_the_root_keys_every_file_from_the_root() {
    let fixture = Fixture::new();
    let tree = fixture.repository().tree("HEAD", "").unwrap();
    let paths: Vec<&str> = tree.files.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        vec!["docs/a.md", "docs/check.sh", "docs/link", "docs2/b.md"]
    );
    assert_eq!(tree.text("docs2/b.md").as_deref(), Some("b\n"));
}

#[test]
fn a_directory_prefix_never_matches_a_longer_name_or_a_pattern() {
    let fixture = Fixture::new();
    let tree = fixture.repository().tree("HEAD", "docs").unwrap();
    assert!(!tree.files.keys().any(|path| path.contains("b.md")));
    assert_eq!(
        fixture
            .repository()
            .tree("HEAD", "doc*")
            .unwrap_err()
            .code(),
        "file_not_found"
    );
}

#[test]
fn an_earlier_commit_is_read_as_it_was() {
    let fixture = Fixture::new();
    let first = fixture.git(&["rev-parse", "HEAD"]);
    std::fs::write(fixture.path("docs/a.md"), "second\n").unwrap();
    fixture.commit_all("second");
    let repository = fixture.repository();
    let old = repository.tree(&first, "docs").unwrap();
    let new = repository.tree("HEAD", "docs").unwrap();
    assert_eq!(old.text("a.md").as_deref(), Some("a\n"));
    assert_eq!(new.text("a.md").as_deref(), Some("second\n"));
}

#[test]
fn a_replace_ref_does_not_change_what_a_commit_holds() {
    let fixture = Fixture::new();
    let original = fixture.git(&["rev-parse", "HEAD:docs/a.md"]);
    let forged = fixture.path("forged");
    std::fs::write(&forged, "forged\n").unwrap();
    let forged = fixture.git(&["hash-object", "-w", forged.to_str().unwrap()]);
    fixture.git(&["replace", &original, &forged]);
    let tree = fixture.repository().tree("HEAD", "docs").unwrap();
    assert_eq!(tree.text("a.md").as_deref(), Some("a\n"));
}

#[test]
fn a_path_that_leaves_the_root_is_refused() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    for path in [
        "../x",
        "docs/../docs",
        "./docs",
        "docs/",
        "docs//a",
        ".git",
        ".GIT/hooks",
        "a\\b",
    ] {
        assert_eq!(
            repository.tree("HEAD", path).unwrap_err().code(),
            "path_outside_root",
            "{path}"
        );
    }
}

#[test]
fn a_missing_directory_or_a_file_is_named_as_such() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    assert_eq!(
        repository.tree("HEAD", "none").unwrap_err().code(),
        "file_not_found"
    );
    assert_eq!(
        repository.tree("HEAD", "docs/a.md").unwrap_err().code(),
        "path_not_directory"
    );
}

#[test]
fn a_file_past_the_cap_is_refused_before_it_is_read() {
    let fixture = Fixture::new();
    let big = std::fs::File::create(fixture.path("docs/big.bin")).unwrap();
    big.set_len(FILE_CAP + 1).unwrap();
    fixture.commit_all("big");
    assert_eq!(
        fixture
            .repository()
            .tree("HEAD", "docs")
            .unwrap_err()
            .code(),
        "file_too_large"
    );
}

#[test]
fn git_not_on_the_search_path_is_named_unavailable() {
    let fixture = Fixture::new();
    let empty = fixture.temp.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let repository = Repository::new(fixture.root.clone(), Some(empty.into_os_string()));
    assert_eq!(
        repository.commit("HEAD").unwrap_err().code(),
        "git_unavailable"
    );
}

#[test]
fn a_directory_that_is_not_a_repository_fails_with_git_failed() {
    let fixture = Fixture::new();
    let plain: &Path = fixture.temp.path();
    let outside = plain.join("plain");
    std::fs::create_dir_all(&outside).unwrap();
    let repository = Repository::new(outside, Some(OsString::from(SEARCH_PATH)));
    let code = repository.tree("HEAD", "").unwrap_err().code();
    assert!(matches!(code, "rev_unknown" | "git_failed"), "{code}");
}
