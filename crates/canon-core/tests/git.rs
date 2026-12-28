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
use canon_core::worktree::{FILE_CAP, TREE_CAP};
use cw_supervise::{End, Run};
use cw_testkit::TempRoot;
use std::ffi::OsString;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::PathBuf;
use std::time::Duration;

/// The system's program directories, where the tests find `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// How long one `git` call a fixture makes may run before the kit stops it.
const GIT_DEADLINE: Duration = Duration::from_secs(120);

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
        self.git_input(args, &[])
    }

    /// Run `git` in the repository with `input` on its stdin, through the
    /// kit's bounded runner: the call is stopped at [`GIT_DEADLINE`].
    fn git_input(&self, args: &[&str], input: &[u8]) -> String {
        let mut command = self.temp.command("git");
        command
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid");
        let outcome = Run::new(command, GIT_DEADLINE).stdin(input).run().unwrap();
        assert!(
            matches!(outcome.end, End::Exited(status) if status.success()),
            "git {args:?}: {outcome:?}"
        );
        String::from_utf8(outcome.stdout.bytes)
            .unwrap()
            .trim()
            .to_owned()
    }

    /// A commit whose root tree holds one blob under the raw `name`.
    fn crafted(&self, name: &[u8]) -> String {
        let blob = self.git(&["rev-parse", "HEAD:docs/a.md"]);
        let mut line = format!("100644 blob {blob}\t").into_bytes();
        line.extend_from_slice(name);
        line.push(0);
        let tree = self.git_input(&["mktree", "-z"], &line);
        self.git(&["commit-tree", &tree, "-m", "crafted"])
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
fn a_file_past_the_cap_is_refused() {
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
    let err = repository.commit("HEAD").unwrap_err();
    assert_eq!(err.code(), "git_unavailable");
    // The supervisor's cause is kept, so git missing reads as missing.
    let message = err.to_string();
    assert!(message.contains("os error"), "{message}");
}

#[test]
fn a_root_inside_another_repository_never_reads_the_outer_one() {
    let fixture = Fixture::new();
    let plain = fixture.temp.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    for root in [plain, fixture.path("docs")] {
        let repository = Repository::new(root.clone(), Some(OsString::from(SEARCH_PATH)));
        assert_eq!(
            repository.commit("HEAD").unwrap_err().code(),
            "git_failed",
            "{}",
            root.display()
        );
    }
}

#[test]
fn a_name_in_the_tree_that_the_working_tree_refuses_fails_the_read() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    for name in [&b".git"[..], b"..", b".GIT", b"a\\b"] {
        let commit = fixture.crafted(name);
        assert_eq!(
            repository.tree(&commit, "").unwrap_err().code(),
            "path_outside_root",
            "{}",
            String::from_utf8_lossy(name)
        );
    }
    let commit = fixture.crafted(b"bad\xff.md");
    assert_eq!(
        repository.tree(&commit, "").unwrap_err().code(),
        "path_name_invalid"
    );
}

#[test]
fn a_name_with_a_tab_or_a_newline_is_refused() {
    let fixture = Fixture::new();
    let commit = fixture.crafted(b"a\tb\nc.md");
    let refused = fixture.repository().tree(&commit, "");
    assert_eq!(
        refused.map_err(|err| err.code()).err(),
        Some("path_outside_root")
    );
}

#[test]
fn a_submodule_is_listed_as_other_without_bytes() {
    let fixture = Fixture::new();
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let entry = format!("160000,{head},docs/sub");
    fixture.git(&["update-index", "--add", "--cacheinfo", &entry]);
    fixture.git(&["commit", "-q", "-m", "sub"]);
    let tree = fixture.repository().tree("HEAD", "docs").unwrap();
    assert_eq!(tree.files["sub"].kind, FileKind::Other);
    assert!(tree.files["sub"].bytes.is_empty());
}

#[test]
fn a_tree_past_the_total_cap_is_refused() {
    let fixture = Fixture::new();
    let count = TREE_CAP / FILE_CAP + 1;
    for index in 0..count {
        let path = fixture.path(&format!("docs/{index}.bin"));
        std::fs::File::create(path)
            .unwrap()
            .set_len(FILE_CAP)
            .unwrap();
    }
    fixture.commit_all("big");
    let code = fixture.repository().tree("HEAD", "").unwrap_err().code();
    assert_eq!(code, "file_too_large");
}

#[test]
fn a_missing_object_is_named_not_internal() {
    let fixture = Fixture::new();
    let blob = fixture.git(&["rev-parse", "HEAD:docs2/b.md"]);
    let (dir, file) = blob.split_at(2);
    std::fs::remove_file(fixture.path(&format!(".git/objects/{dir}/{file}"))).unwrap();
    let code = fixture
        .repository()
        .tree("HEAD", "docs2")
        .unwrap_err()
        .code();
    assert_eq!(code, "object_missing");
}

#[test]
fn a_tree_whose_listing_passes_a_mebibyte_is_read() {
    // The kit caps a listing at 1 MiB unless the caller sets its own; canon
    // reads a tree up to its own caps, so a listing of this size must pass.
    // The tree names one blob under each of the 12,000 names, so no working
    // file is written: git makes the trees from the entries in one call each.
    let fixture = Fixture::new();
    let count = 12_000;
    let blob = fixture.git_input(&["hash-object", "-w", "--stdin"], b"x\n");
    let entries: String = (0..count)
        .map(|index| {
            format!("100644 blob {blob}\ta-long-enough-name-for-the-listing-{index:05}.md\n")
        })
        .collect();
    let many = fixture.git_input(&["mktree"], entries.as_bytes());
    let docs = fixture.git_input(
        &["mktree"],
        format!("040000 tree {many}\tmany\n").as_bytes(),
    );
    let root = fixture.git_input(
        &["mktree"],
        format!("040000 tree {docs}\tdocs\n").as_bytes(),
    );
    let commit = fixture.git(&["commit-tree", &root, "-m", "many"]);
    let tree = fixture.repository().tree(&commit, "docs/many").unwrap();
    assert_eq!(tree.files.len(), count);
}

#[test]
fn a_root_without_its_own_git_entry_is_not_read() {
    // The kit's ceiling would resolve a `.git` directory or a bare
    // repository given as the root; canon reads only a root holding `.git`.
    let fixture = Fixture::new();
    let bare = fixture.temp.path().join("bare");
    fixture.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    for root in [fixture.path(".git"), bare] {
        let repository = Repository::new(root.clone(), Some(OsString::from(SEARCH_PATH)));
        assert_eq!(
            repository.commit("HEAD").unwrap_err().code(),
            "git_failed",
            "{}",
            root.display()
        );
    }
}
