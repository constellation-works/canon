//! A link at the last component of a path is followed within the root, and
//! which links above a guarded directory count as protected.
//!
//! STD-04 R23: a root-owned link, holder or target cannot be made without privilege.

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

/// The rule `root_is_protected_link` applies, on its inputs; the macOS setup
/// tests follow the real `/var` link.
#[test]
fn only_a_link_root_owns_in_and_to_protected_directories_is_protected() {
    use crate::worktree::dir::protected_link;
    let root_dir = (0, 0o040_755);
    let sticky = (0, 0o041_777);
    for (link_uid, holder, chain, protected) in [
        (0, root_dir, vec![root_dir, root_dir, root_dir], true),
        (0, sticky, vec![root_dir, sticky], true),
        (501, root_dir, vec![root_dir, root_dir], false),
        (0, (501, 0o040_755), vec![root_dir, root_dir], false),
        (0, (0, 0o040_775), vec![root_dir, root_dir], false),
        (0, (0, 0o040_777), vec![root_dir, root_dir], false),
        (0, root_dir, vec![root_dir, (501, 0o040_755)], false),
        (0, root_dir, vec![root_dir, (0, 0o040_757)], false),
        // An intervening directory of the resolved path counts like the target.
        (
            0,
            root_dir,
            vec![root_dir, (501, 0o040_755), root_dir],
            false,
        ),
        (0, root_dir, vec![root_dir, (0, 0o040_777), root_dir], false),
        (0, root_dir, vec![], false),
    ] {
        assert_eq!(
            protected_link(link_uid, holder, &chain),
            protected,
            "link {link_uid}, holder {holder:?}, chain {chain:?}"
        );
    }
}

#[test]
fn a_link_the_user_owns_is_not_protected() {
    use std::os::unix::fs::symlink;
    let temp = TempRoot::new("CANON").unwrap();
    let real = temp.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = temp.path().join("link");
    symlink(&real, &link).unwrap();
    assert!(!Worktree::new(link).root_is_protected_link().unwrap());
    assert!(!Worktree::new(real).root_is_protected_link().unwrap());
    let missing = temp.path().join("missing");
    assert!(!Worktree::new(missing).root_is_protected_link().unwrap());
}
