//! A link at the last component of a path is followed within the root, and
//! which links above a guarded directory count as protected.
//!
//! STD-04 R23: a root-owned link, holder or target cannot be made without privilege.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture files; production code may not"
)]

use cw_testkit::TempRoot;

use crate::worktree::Worktree;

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

/// The directories counted are those the link's own target names: a direct
/// link reaches them, and a link through a second link to the same place is
/// refused, since the second link's directories would go unread.
#[test]
fn only_a_direct_link_has_its_target_directories_collected() {
    use std::os::unix::fs::{MetadataExt as _, symlink};

    use crate::worktree::dir::link_chain;
    let temp = TempRoot::new("CANON").unwrap();
    let base = std::fs::canonicalize(temp.path()).unwrap();
    let real = base.join("real");
    std::fs::create_dir_all(real.join("sub")).unwrap();
    let dirs = |path: &std::path::Path| -> Vec<(u32, u32)> {
        path.ancestors()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|dir| {
                let meta = std::fs::symlink_metadata(dir).unwrap();
                (meta.uid(), meta.mode())
            })
            .collect()
    };
    for (name, target) in [
        ("direct", real.join("sub")),
        ("relative", "real/sub".into()),
        ("hop", base.join("direct")),
        ("through", base.join("hop-dir/sub")),
        ("dotdot", base.join("real/../real/sub")),
        ("dangling", base.join("absent")),
    ] {
        if name == "through" {
            symlink(&real, base.join("hop-dir")).unwrap();
        }
        symlink(&target, base.join(name)).unwrap();
    }
    let holder = dirs(&base).last().copied();
    for (name, expected) in [
        ("direct", Some(dirs(&real.join("sub")))),
        ("relative", Some(dirs(&real.join("sub")))),
        ("hop", None),
        ("through", None),
        ("dotdot", None),
        ("dangling", None),
        ("real", None),
    ] {
        let got = link_chain(&base.join(name)).unwrap();
        assert_eq!(
            got.as_ref()
                .map(|(_, holder, chain)| (Some(*holder), chain.clone())),
            expected.map(|chain| (holder, chain)),
            "{name}"
        );
    }
    let below_a_link = base.join("hop-dir").join("sub");
    assert_eq!(link_chain(&below_a_link).unwrap(), None);
}
