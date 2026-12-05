//! A link at the last component of a path is followed within the root.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture files; production code may not"
)]

use crate::worktree::Worktree;
use cw_testkit::TempRoot;

#[test]
fn a_link_at_the_last_component_is_followed_within_the_root() {
    use std::os::unix::fs::symlink;
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/GUIDE.md"), "g\n").unwrap();
    symlink("docs/GUIDE.md", root.join("CLAUDE.md")).unwrap();
    symlink("CLAUDE.md", root.join("AGENTS.md")).unwrap();
    symlink("../GUIDE.md", root.join("docs/up.md")).unwrap();
    symlink("/etc/hosts", root.join("absolute.md")).unwrap();
    symlink("../../outside.md", root.join("docs/escape.md")).unwrap();
    let worktree = Worktree::new(root);

    assert_eq!(
        worktree.follow("AGENTS.md").ok().as_deref(),
        Some("docs/GUIDE.md")
    );
    assert_eq!(
        worktree.follow("docs/up.md").ok().as_deref(),
        Some("GUIDE.md")
    );
    assert_eq!(
        worktree.follow("missing.md").ok().as_deref(),
        Some("missing.md")
    );
    for refused in ["absolute.md", "docs/escape.md"] {
        let code = worktree.follow(refused).map_err(|err| err.code());
        assert_eq!(code, Err("path_outside_root"), "{refused}");
    }
}
