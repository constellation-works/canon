use crate::format::Tree;
use crate::format::vendor::checksum;
use crate::format::vendor::integrity::{Integrity, State, check};

/// A vendored copy of one standard with its check script, summed.
fn intact() -> Tree {
    let files = Tree::default()
        .with("STD-01-todo/STD-01.md", b"# STD-01\n")
        .with("check.sh", b"#!/bin/sh\n")
        .with("canon.lock", b"format = 1\n");
    let sums = checksum::text(&files);
    files.with("SHA256SUMS", sums.as_bytes())
}

/// The check of `tree` under `docs/standards`, with `AGENTS.md`.
fn judged(tree: &Tree, block: bool) -> Integrity {
    check(tree, "docs/standards", "AGENTS.md", block)
}

#[test]
fn an_intact_copy_with_its_block_is_ok() {
    assert_eq!(
        judged(&intact(), true),
        Integrity {
            state: State::Ok,
            paths: Vec::new()
        }
    );
}

#[test]
fn a_changed_an_unlisted_and_a_missing_file_each_fail() {
    let tree = intact()
        .with("STD-01-todo/STD-01.md", b"# edited\n")
        .with("notes.md", b"mine\n");
    let mut tree = tree;
    tree.files.remove("canon.lock");
    let found = judged(&tree, true);
    assert_eq!(found.state, State::Tampered);
    assert_eq!(
        found.paths,
        [
            "docs/standards/STD-01-todo/STD-01.md",
            "docs/standards/canon.lock",
            "docs/standards/notes.md",
        ]
    );
}

#[test]
fn a_missing_block_check_script_or_sums_file_fails() {
    assert_eq!(judged(&intact(), false).paths, ["AGENTS.md"]);
    let mut no_script = intact();
    no_script.files.remove("check.sh");
    let found = judged(&no_script, true);
    assert_eq!(found.state, State::Tampered);
    assert!(found.paths.contains(&"docs/standards/check.sh".to_owned()));
    let mut no_sums = intact();
    no_sums.files.remove("SHA256SUMS");
    assert_eq!(judged(&no_sums, true).paths, ["docs/standards/SHA256SUMS"]);
}

#[test]
fn a_copy_with_nothing_to_check_against_is_not_checked() {
    let tree = Tree::default().with("STD-01-todo/STD-01.md", b"# STD-01\n");
    assert_eq!(judged(&tree, false).state, State::NotChecked);
}

#[test]
fn an_intact_copy_in_the_old_layout_says_so() {
    let files = Tree::default()
        .with("STD-01-todo.md", b"# STD-01\n")
        .with("check.sh", b"#!/bin/sh\n");
    let sums = checksum::text(&files);
    let tree = files.with("SHA256SUMS", sums.as_bytes());
    assert_eq!(judged(&tree, true).state, State::LegacyLayout);
}

#[test]
fn sums_lines_in_binary_mode_and_upper_case_are_read() {
    let digest = checksum::digest(b"x");
    let text = format!(
        "{}  a\n{} *b\r\nnot a line\n",
        digest.to_ascii_uppercase(),
        digest
    );
    let listed = checksum::parse(&text);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed["a"], digest);
    assert_eq!(listed["b"], digest);
}
