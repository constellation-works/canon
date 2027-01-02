//! A stamp changes with every write, creation or removal at or beneath its
//! paths, ABA included, and stays equal when nothing was written.
//!
//! STD-04 R23: ABA rewrites and entry changes between two stamps are invisible via CLI.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture files; production code may not"
)]

use cw_testkit::TempRoot;

use crate::worktree::{Mode, Worktree};

/// The paths a sync writes in [`fixture`].
const PATHS: [&str; 3] = ["canon.toml", "docs/standards", "AGENTS.md"];

/// A worktree holding `canon.toml`, `AGENTS.md` and a vendored directory
/// with one nested file.
fn fixture(temp: &TempRoot) -> Worktree {
    let root = temp.path().join("repo");
    std::fs::create_dir_all(root.join("docs/standards/STD-01")).unwrap();
    std::fs::write(root.join("canon.toml"), "[adopt]\n").unwrap();
    std::fs::write(root.join("AGENTS.md"), "# Agents\n").unwrap();
    std::fs::write(root.join("docs/standards/STD-01/STD-01.md"), "one\n").unwrap();
    Worktree::new(root)
}

/// Returns once the file system gives a later time than any it gave before.
/// Some kernels advance file times only every few milliseconds, so two changes
/// within one step carry the same time.
fn next_file_time(temp: &TempRoot) {
    let probe = temp.path().join("probe");
    let time = || {
        std::fs::write(&probe, "x").unwrap();
        std::fs::metadata(&probe).unwrap().modified().unwrap()
    };
    let first = time();
    while time() <= first {}
}

#[test]
fn a_stamp_is_equal_until_something_is_written() {
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let before = worktree.stamp(&PATHS).unwrap();
    // A read, and a file made and removed again inside a directory, write
    // nothing that a stamp records.
    worktree.tree("docs/standards").unwrap();
    let scratch = worktree.root().join("docs/standards/.scratch");
    std::fs::write(&scratch, "x").unwrap();
    std::fs::remove_file(&scratch).unwrap();
    std::fs::write(worktree.root().join("docs/standards/.DS_Store"), "x").unwrap();

    assert_eq!(worktree.stamp(&PATHS).unwrap().changed_since(&before), None);
}

#[test]
fn a_captured_stamp_detects_directory_entry_changes() {
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let before = worktree.stamp(&PATHS).unwrap();
    assert_eq!(worktree.changed_since(&before).unwrap(), None);

    next_file_time(&temp);
    let scratch = worktree.root().join("docs/standards/.scratch");
    std::fs::write(&scratch, "x").unwrap();
    std::fs::remove_file(&scratch).unwrap();

    assert_eq!(
        worktree.changed_since(&before).unwrap(),
        Some("docs/standards".to_owned())
    );
}

#[test]
fn a_captured_stamp_detects_a_rewritten_nested_file() {
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let before = worktree.stamp(&PATHS).unwrap();
    let path = "docs/standards/STD-01/STD-01.md";
    worktree.write(path, b"two\n", Mode::Plain).unwrap();

    assert_eq!(
        worktree.changed_since(&before).unwrap(),
        Some(path.to_owned())
    );
}

/// A listing gives names that a caller may not ask for; each is compared like
/// any other, at the end of a path and above it.
#[test]
fn a_captured_stamp_compares_a_recorded_name_that_is_not_plain() {
    for name in ["back\\slash.md", "tab\tname.md", "back\\dir/a.md"] {
        let temp = TempRoot::new("CANON").unwrap();
        let worktree = fixture(&temp);
        let path = format!("docs/standards/{name}");
        let full = worktree.root().join(&path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(&full, "one\n").unwrap();
        let before = worktree.stamp(&PATHS).unwrap();
        assert_eq!(worktree.changed_since(&before).unwrap(), None, "{name:?}");

        std::fs::write(&full, "longer\n").unwrap();
        let rewritten = worktree.changed_since(&before).unwrap();
        assert_eq!(rewritten.as_ref(), Some(&path), "{name:?}");

        std::fs::remove_file(&full).unwrap();
        let removed = worktree.changed_since(&before).unwrap();
        assert_eq!(removed.as_ref(), Some(&path), "{name:?}");
    }
}

#[test]
fn a_captured_stamp_detects_a_directory_replaced_by_a_file() {
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let path = "docs/standards/STD-01/STD-01.md";
    let before = worktree.stamp(&[path]).unwrap();
    let above = worktree.root().join("docs/standards/STD-01");
    std::fs::remove_dir_all(&above).unwrap();
    std::fs::write(&above, "a file\n").unwrap();

    assert_eq!(
        worktree.changed_since(&before).unwrap(),
        Some(path.to_owned())
    );
}

#[test]
fn a_rewrite_with_the_same_bytes_still_changes_the_stamp() {
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let path = "docs/standards/STD-01/STD-01.md";
    let before = worktree.stamp(&PATHS).unwrap();
    worktree.write(path, b"two\n", Mode::Plain).unwrap();
    worktree.write(path, b"one\n", Mode::Plain).unwrap();

    assert_eq!(worktree.read(path).unwrap(), b"one\n");
    assert_eq!(
        worktree.stamp(&PATHS).unwrap().changed_since(&before),
        Some(path.to_owned())
    );
}

#[test]
fn a_creation_or_a_removal_changes_the_stamp() {
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let paths = ["canon.toml", "docs/standards", "CLAUDE.md"];
    let before = worktree.stamp(&paths).unwrap();
    worktree
        .create("CLAUDE.md", b"# Claude\n", Mode::Plain)
        .unwrap();
    let created = worktree.stamp(&paths).unwrap();
    std::fs::create_dir(worktree.root().join("docs/standards/empty")).unwrap();
    let directory = worktree.stamp(&paths).unwrap();
    worktree
        .remove_file("docs/standards/STD-01/STD-01.md")
        .unwrap();
    let removed = worktree.stamp(&paths).unwrap();

    assert_eq!(created.changed_since(&before), Some("CLAUDE.md".to_owned()));
    assert_eq!(
        directory.changed_since(&created),
        Some("docs/standards/empty".to_owned())
    );
    assert_eq!(
        removed.changed_since(&directory),
        Some("docs/standards/STD-01/STD-01.md".to_owned())
    );
}

#[test]
fn a_link_at_the_last_component_is_stamped_not_followed() {
    use std::os::unix::fs::symlink;
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    symlink("AGENTS.md", worktree.root().join("CLAUDE.md")).unwrap();
    symlink("docs", worktree.root().join("linked")).unwrap();
    let before = worktree.stamp(&["CLAUDE.md"]).unwrap();
    worktree
        .write("AGENTS.md", b"# Changed\n", Mode::Plain)
        .unwrap();

    assert_eq!(
        worktree
            .stamp(&["CLAUDE.md"])
            .unwrap()
            .changed_since(&before),
        None
    );
    assert_eq!(
        worktree
            .stamp(&["linked/standards"])
            .map_err(|err| err.code()),
        Err("path_link")
    );
}

#[test]
fn a_captured_stamp_is_unchanged_while_absent_paths_stay_absent() {
    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let paths = ["canon.toml", "missing.md", "missing_dir/nested.md"];
    let before = worktree.stamp(&paths).unwrap();

    assert_eq!(worktree.changed_since(&before).unwrap(), None);
    assert_eq!(worktree.stamp(&paths).unwrap().changed_since(&before), None);
}

#[test]
fn a_captured_stamp_detects_an_absent_path_that_appears() {
    use std::os::unix::fs::symlink;

    let temp = TempRoot::new("CANON").unwrap();
    let worktree = fixture(&temp);
    let before = worktree
        .stamp(&["canon.toml", "missing.md", "missing_dir/nested.md"])
        .unwrap();

    worktree
        .create("missing.md", b"appeared\n", Mode::Plain)
        .unwrap();
    assert_eq!(
        worktree.changed_since(&before).unwrap(),
        Some("missing.md".to_owned())
    );

    let nested = worktree.stamp(&["missing_dir/nested.md"]).unwrap();
    std::fs::create_dir(worktree.root().join("missing_dir")).unwrap();
    assert_eq!(worktree.changed_since(&nested).unwrap(), None);
    worktree
        .create("missing_dir/nested.md", b"nested\n", Mode::Plain)
        .unwrap();
    assert_eq!(
        worktree.changed_since(&nested).unwrap(),
        Some("missing_dir/nested.md".to_owned())
    );

    let linked_target = worktree.stamp(&["ghost.md"]).unwrap();
    symlink("AGENTS.md", worktree.root().join("ghost.md")).unwrap();
    assert_eq!(
        worktree.changed_since(&linked_target).unwrap(),
        Some("ghost.md".to_owned())
    );

    let linked_parent = worktree.stamp(&["absent_parent/child.md"]).unwrap();
    symlink("docs", worktree.root().join("absent_parent")).unwrap();
    assert_eq!(
        worktree.changed_since(&linked_parent).unwrap(),
        Some("absent_parent/child.md".to_owned())
    );
}
