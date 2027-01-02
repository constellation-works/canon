//! The working-tree adapter's boundary (STD-05): every path stays beneath
//! the root, a link is never followed on a read or a write, and a write keeps
//! a file's mode. Each test works in its own temporary root (STD-03 R20).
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
    reason = "a test sets up fixture files; production code may not"
)]
#![cfg(unix)]

use canon_core::format::FileKind;
use canon_core::worktree::{Mode, Worktree};
use cw_testkit::TempRoot;
use std::io::Write as _;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;

/// A fresh root with `docs/a.md` in it.
fn fixture() -> (TempRoot, Worktree) {
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/a.md"), "a\n").unwrap();
    (temp, Worktree::new(root))
}

/// The permission bits of a file.
fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_file_beneath_the_root_is_read() {
    let (_temp, tree) = fixture();
    assert_eq!(tree.read("docs/a.md").unwrap(), b"a\n");
}

#[test]
fn a_path_that_leaves_the_root_is_refused_on_read_and_write() {
    let (_temp, tree) = fixture();
    let outside = format!("{}/x", tree.root().display());
    for path in [
        "",
        "../x",
        "docs/../a.md",
        "./docs/a.md",
        outside.as_str(),
        "docs\\a.md",
        "docs/./a.md",
        "docs//a.md",
        "docs/",
        ".git/HEAD",
        ".GIT/hooks/post-checkout",
        "docs/.git/config",
        "docs/a\0.md",
    ] {
        assert_eq!(
            tree.read(path).unwrap_err().code(),
            "path_outside_root",
            "{path}"
        );
        assert_eq!(
            tree.write(path, b"x", Mode::Plain).unwrap_err().code(),
            "path_outside_root",
            "{path}"
        );
    }
}

#[test]
fn a_link_at_any_component_is_refused_and_nothing_is_written_through_it() {
    let (temp, tree) = fixture();
    let elsewhere = temp.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("secret"), "s\n").unwrap();
    symlink(&elsewhere, tree.root().join("linked")).unwrap();
    for spelling in ["linked", "linked/", "linked/."] {
        let linked = Worktree::new(tree.root().join(spelling));
        assert_eq!(
            linked.root_private().unwrap_err().code(),
            "path_link",
            "{spelling}"
        );
    }
    symlink(elsewhere.join("secret"), tree.root().join("docs/b.md")).unwrap();
    assert_eq!(tree.read("linked/secret").unwrap_err().code(), "path_link");
    assert_eq!(tree.read("docs/b.md").unwrap_err().code(), "path_link");
    for path in ["linked/new", "docs/b.md"] {
        assert_eq!(
            tree.write(path, b"x", Mode::Plain).unwrap_err().code(),
            "path_link"
        );
    }
    assert!(!elsewhere.join("new").exists());
    assert_eq!(std::fs::read(elsewhere.join("secret")).unwrap(), b"s\n");
}

#[test]
fn a_new_file_takes_the_mode_named_and_a_replaced_one_keeps_its_own() {
    let (_temp, tree) = fixture();
    tree.write("docs/plain.md", b"p\n", Mode::Plain).unwrap();
    tree.write("docs/check.sh", b"#!/bin/sh\n", Mode::Executable)
        .unwrap();
    assert_eq!(mode_of(&tree.root().join("docs/plain.md")), 0o644);
    assert_eq!(mode_of(&tree.root().join("docs/check.sh")), 0o755);
    tree.write("docs/check.sh", b"#!/bin/sh\nexit 0\n", Mode::Plain)
        .unwrap();
    assert_eq!(mode_of(&tree.root().join("docs/check.sh")), 0o755);
    assert_eq!(tree.read("docs/check.sh").unwrap(), b"#!/bin/sh\nexit 0\n");
    let leftovers: Vec<_> = std::fs::read_dir(tree.root().join("docs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert_eq!(leftovers, Vec::<String>::new());
}

#[test]
fn a_tree_lists_files_with_their_kind_skips_git_and_never_follows_a_link() {
    let (temp, tree) = fixture();
    std::fs::create_dir_all(tree.root().join(".git")).unwrap();
    std::fs::write(tree.root().join(".git/HEAD"), "ref\n").unwrap();
    tree.write("docs/check.sh", b"#!/bin/sh\n", Mode::Executable)
        .unwrap();
    let elsewhere = temp.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("secret"), "s\n").unwrap();
    symlink(&elsewhere, tree.root().join("docs/linked")).unwrap();
    let listed = tree.tree("").unwrap();
    let kinds: Vec<(&str, FileKind)> = listed
        .files
        .iter()
        .map(|(path, file)| (path.as_str(), file.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("docs/a.md", FileKind::Regular),
            ("docs/check.sh", FileKind::Executable),
            ("docs/linked", FileKind::Other),
        ]
    );
    let docs = tree.tree("docs").unwrap();
    assert_eq!(docs.text("a.md").as_deref(), Some("a\n"));
}

#[test]
fn a_missing_file_or_a_directory_is_named_as_such() {
    let (_temp, tree) = fixture();
    assert_eq!(
        tree.read("docs/none.md").unwrap_err().code(),
        "file_not_found"
    );
    assert_eq!(tree.read("docs").unwrap_err().code(), "path_not_regular");
    assert_eq!(tree.tree("none").unwrap_err().code(), "file_not_found");
}

#[test]
fn a_write_never_reaches_git_metadata() {
    let (_temp, tree) = fixture();
    std::fs::create_dir_all(tree.root().join(".git/hooks")).unwrap();
    let refused = tree.write(".git/hooks/post-checkout", b"#!/bin/sh\n", Mode::Executable);
    assert_eq!(refused.unwrap_err().code(), "path_outside_root");
    assert!(!tree.root().join(".git/hooks/post-checkout").exists());
}

#[test]
fn a_replaced_private_file_stays_private() {
    let (_temp, tree) = fixture();
    let path = tree.root().join("docs/a.md");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    tree.write("docs/a.md", b"b\n", Mode::Plain).unwrap();
    assert_eq!(mode_of(&path), 0o600);
    assert_eq!(tree.read("docs/a.md").unwrap(), b"b\n");
}

#[test]
fn a_write_onto_a_directory_or_under_a_missing_one_is_named_as_such() {
    let (_temp, tree) = fixture();
    assert_eq!(
        tree.write("docs", b"x", Mode::Plain).unwrap_err().code(),
        "path_not_regular"
    );
    assert_eq!(
        tree.write("none/a.md", b"x", Mode::Plain)
            .unwrap_err()
            .code(),
        "file_not_found"
    );
    let below = tree.write("docs/a.md/b", b"x", Mode::Plain).unwrap_err();
    assert_eq!(below.code(), "path_not_directory");
    assert_eq!(below.to_string(), "docs/a.md: not a directory");
}

#[test]
fn a_file_above_a_path_is_the_one_named_and_holds_no_directory() {
    let (_temp, tree) = fixture();
    let file = tree.root().join("docs/a.md");
    let rooted = Worktree::new(file.clone());
    let root = format!("{}: not a directory", file.display());
    for (said, err) in [
        (
            "docs/a.md: not a directory",
            tree.read("docs/a.md/b/c").unwrap_err(),
        ),
        (
            "docs/a.md: not a directory",
            tree.exists("docs/a.md/b").unwrap_err(),
        ),
        (
            "docs/a.md: not a directory",
            tree.follow("docs/a.md/b").unwrap_err(),
        ),
        (root.as_str(), rooted.read("canon.toml").unwrap_err()),
    ] {
        assert_eq!(err.code(), "path_not_directory", "{err}");
        assert_eq!(err.to_string(), said);
    }
    for path in ["docs/a.md/b", "docs/a.md/b/c", "docs/a.md", "none/b"] {
        assert!(!tree.is_dir(path).unwrap(), "{path}");
    }
    assert!(tree.is_dir("docs").unwrap());
}

#[test]
fn a_write_passes_over_the_staged_files_an_earlier_process_left() {
    let (_temp, tree) = fixture();
    let docs = tree.root().join("docs");
    let left: Vec<_> = (0..64)
        .map(|count| docs.join(format!(".canon-{}-{count}.tmp", std::process::id())))
        .collect();
    for path in &left {
        std::fs::write(path, "left\n").unwrap();
    }
    tree.write("docs/new.md", b"n\n", Mode::Plain).unwrap();
    tree.create("docs/made.md", b"m\n", Mode::Plain).unwrap();
    tree.replace_unchanged("docs/a.md", b"a\n", b"b\n").unwrap();
    assert_eq!(tree.read("docs/new.md").unwrap(), b"n\n");
    assert_eq!(tree.read("docs/made.md").unwrap(), b"m\n");
    assert_eq!(tree.read("docs/a.md").unwrap(), b"b\n");
    for path in &left {
        assert_eq!(std::fs::read(path).unwrap(), b"left\n", "{path:?}");
    }
    assert_eq!(std::fs::read_dir(&docs).unwrap().count(), left.len() + 3);
}

#[test]
fn a_file_past_the_cap_is_refused() {
    let (_temp, tree) = fixture();
    let big = std::fs::File::create(tree.root().join("docs/big.bin")).unwrap();
    big.set_len(canon_core::worktree::FILE_CAP + 1).unwrap();
    assert_eq!(
        tree.read("docs/big.bin").unwrap_err().code(),
        "file_too_large"
    );
    assert_eq!(tree.tree("docs").unwrap_err().code(), "file_too_large");
}

#[test]
fn a_tree_lists_a_backslash_name_as_other() {
    let (_temp, tree) = fixture();
    std::fs::write(tree.root().join("docs/a\\b.md"), "x\n").unwrap();
    let listed = tree.tree("docs").unwrap();
    let file = listed.files.get("a\\b.md").unwrap();
    assert_eq!(file.kind, FileKind::Other);
    assert!(file.bytes.is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn a_tree_refuses_a_name_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt as _;
    let (_temp, tree) = fixture();
    let name = std::ffi::OsStr::from_bytes(b"bad\xff.md");
    std::fs::write(tree.root().join("docs").join(name), "x\n").unwrap();
    assert_eq!(tree.tree("docs").unwrap_err().code(), "path_name_invalid");
}

#[test]
fn a_replaced_file_keeps_only_its_permission_bits() {
    let (_temp, tree) = fixture();
    let path = tree.root().join("docs/a.md");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o1755)).unwrap();
    tree.write("docs/a.md", b"b\n", Mode::Plain).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o755);
}

#[test]
fn a_tree_lists_a_backslash_directory_as_other_without_descending() {
    let (_temp, tree) = fixture();
    std::fs::create_dir_all(tree.root().join("docs/a\\b")).unwrap();
    std::fs::write(tree.root().join("docs/a\\b/x.md"), "x\n").unwrap();
    let listed = tree.tree("docs").unwrap();
    assert_eq!(listed.files.get("a\\b").unwrap().kind, FileKind::Other);
    assert!(!listed.files.contains_key("a\\b/x.md"));
}

#[test]
fn a_tree_of_a_file_is_named_not_a_directory() {
    let (_temp, tree) = fixture();
    let err = tree.tree("docs/a.md").unwrap_err();
    assert_eq!(err.code(), "path_not_directory");
    assert_eq!(err.to_string(), "docs/a.md: not a directory");
}

#[test]
fn a_tree_skips_git_metadata_in_any_case_and_at_any_depth() {
    let (_temp, tree) = fixture();
    for dir in [".GIT", "docs/.git"] {
        std::fs::create_dir_all(tree.root().join(dir)).unwrap();
        std::fs::write(tree.root().join(dir).join("config"), "c\n").unwrap();
    }
    let paths: Vec<String> = tree.tree("").unwrap().files.into_keys().collect();
    assert_eq!(paths, vec!["docs/a.md".to_owned()]);
}

#[test]
fn a_tree_past_the_total_cap_is_refused() {
    let (_temp, tree) = fixture();
    let size = canon_core::worktree::FILE_CAP;
    let count = canon_core::worktree::TREE_CAP / size + 1;
    for index in 0..count {
        let file = std::fs::File::create(tree.root().join(format!("docs/{index}.bin"))).unwrap();
        file.set_len(size).unwrap();
    }
    assert_eq!(tree.tree("").unwrap_err().code(), "file_too_large");
}

#[test]
fn a_create_writes_a_new_file_and_never_replaces_or_removes_one_already_there() {
    let (_temp, tree) = fixture();
    tree.create("docs/new.md", b"n\n", Mode::Plain).unwrap();
    assert_eq!(tree.read("docs/new.md").unwrap(), b"n\n");
    assert_eq!(mode_of(&tree.root().join("docs/new.md")), 0o644);
    let err = tree
        .create("docs/a.md", b"other\n", Mode::Plain)
        .unwrap_err();
    assert_eq!(err.code(), "path_exists");
    assert_eq!(tree.read("docs/a.md").unwrap(), b"a\n");
    tree.remove_file("docs/new.md").unwrap();
    assert!(!tree.exists("docs/new.md").unwrap());
    tree.remove_file("docs/new.md").unwrap();
    let leftovers: Vec<_> = std::fs::read_dir(tree.root().join("docs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert_eq!(leftovers, Vec::<String>::new());
}

#[test]
fn a_failed_directory_sync_after_link_removes_rules_and_config_files() {
    let (_temp, tree) = fixture();
    std::fs::create_dir_all(tree.root().join("docs/standards")).unwrap();
    for (path, parent) in [
        ("docs/standards/rules.toml", "docs/standards"),
        ("canon.toml", ""),
    ] {
        let directory = if parent.is_empty() {
            tree.root().to_path_buf()
        } else {
            tree.root().join(parent)
        };
        let original_mode = std::fs::metadata(&directory).unwrap().permissions().mode();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o300)).unwrap();
        if std::fs::File::open(&directory).is_ok() {
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(original_mode))
                .unwrap();
            let reason = concat!(
                "skip: this caller can bypass directory read permissions; the rollback ",
                "assertions did not run (needs a caller without DAC read/search privilege)",
            );
            assert!(std::env::var_os("CI").is_none(), "{reason}");
            writeln!(std::io::stderr().lock(), "{reason}").unwrap();
            return;
        }

        let error = tree.create(path, b"created\n", Mode::Plain).unwrap_err();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(original_mode))
            .unwrap();

        assert_eq!(error.code(), "create_undo_failed", "{path}");
        assert_eq!(error.kind(), canon_core::Kind::Io, "{path}");
        let message = error.to_string();
        assert!(
            message.contains(path) && message.contains("cleanup failed"),
            "{path}: {message}"
        );
        assert!(
            message.contains("may remain: none"),
            "{path} was removed, so no path may remain: {message}"
        );
        assert!(
            !tree.root().join(path).exists(),
            "{path} remained after failure"
        );
    }
}

#[test]
fn a_file_is_removed_only_while_it_holds_what_was_read() {
    let (_temp, tree) = fixture();
    let err = tree.remove_unchanged("docs/a.md", b"other\n").unwrap_err();
    assert_eq!(err.code(), "concurrent_edit");
    assert_eq!(tree.read("docs/a.md").unwrap(), b"a\n");
    tree.remove_unchanged("docs/a.md", b"a\n").unwrap();
    assert!(!tree.exists("docs/a.md").unwrap());
    let gone = tree.remove_unchanged("docs/a.md", b"a\n").unwrap_err();
    assert_eq!(gone.code(), "concurrent_edit");
    let names: Vec<_> = std::fs::read_dir(tree.root().join("docs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(names.is_empty(), "{names:?}");
}
