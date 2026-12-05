use crate::git::mirror::{Fetched, Mirror, key};
use cw_testkit::TempRoot;
use std::ffi::OsString;
use std::path::PathBuf;

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// Clears the injected sync failure, including when the test panics.
struct ClearSync;

impl Drop for ClearSync {
    fn drop(&mut self) {
        crate::worktree::fail_sync_at(None);
    }
}

#[test]
fn a_url_becomes_one_directory_name() {
    for (url, name) in [
        (
            "https://github.com/constellation-works/standards",
            "github.com-constellation-works-standards",
        ),
        (
            "https://github.com/org/standards.git",
            "github.com-org-standards",
        ),
        (
            "git@github.com:org/standards.git",
            "github.com-org-standards",
        ),
        ("ssh://user@host:22/a b/", "host-22-a-b"),
        ("/tmp/x/canon", "tmp-x-canon"),
    ] {
        let found = key(url).unwrap();
        let (folded, hash) = found.rsplit_once('-').unwrap();
        assert_eq!(folded, name, "{url}");
        assert_eq!(hash.len(), 8, "{url}");
        assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()), "{url}");
    }
    assert_eq!(key("://"), None);
}

#[test]
fn an_option_like_or_empty_url_is_refused() {
    for url in ["", "-uhttps://x", "https://x/\nb", "..."] {
        let refused = Mirror::new(url, PathBuf::from("/c"), Vec::new());
        assert_eq!(
            refused.map_err(|err| err.code()),
            Err("canon_url_invalid"),
            "{url:?}"
        );
    }
}

#[test]
fn two_urls_that_fold_to_one_name_keep_two_mirrors() {
    let one = key("https://host/a/b-c").unwrap();
    let two = key("https://host/a-b/c").unwrap();

    assert!(one.starts_with("host-a-b-c-") && two.starts_with("host-a-b-c-"));
    assert_ne!(one, two);
}

#[test]
fn only_https_ssh_and_git_urls_are_fetched() {
    for url in [
        "https://github.com/org/canon",
        "ssh://git@host/org/canon.git",
        "git://host/canon",
        "git@github.com:org/canon.git",
    ] {
        assert!(
            Mirror::new(url, PathBuf::from("/c"), Vec::new()).is_ok(),
            "{url}"
        );
    }
    for url in [
        "fd::17",
        "HTTPS://host/canon",
        "ext::sh -c touch% /tmp/x",
        "helper::https://host/canon",
        "file:///tmp/canon",
        "http://host/canon",
        "/tmp/canon",
        "./canon",
        "host/path:x",
    ] {
        let refused = Mirror::new(url, PathBuf::from("/c"), Vec::new());
        assert_eq!(
            refused.map_err(|err| err.code()),
            Err("canon_url_unsupported"),
            "{url:?}"
        );
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test sets up a repository and a Git configuration; production code may not"
)]
fn a_first_fetch_whose_parent_sync_fails_after_the_rename_leaves_no_mirror() {
    let temp = TempRoot::new("CANON").unwrap();
    let upstream = temp.path().join("upstream");
    let home = temp.path().join("home");
    std::fs::create_dir_all(&upstream).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "canon",
        ],
    ] {
        let out = temp
            .command("git")
            .arg("-C")
            .arg(&upstream)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }
    let url = "https://example.invalid/canon";
    std::fs::write(
        home.join(".gitconfig"),
        format!("[url \"{}\"]\n\tinsteadOf = {url}\n", upstream.display()),
    )
    .unwrap();
    let vars = vec![
        (OsString::from("HOME"), home.clone().into_os_string()),
        (OsString::from("PATH"), OsString::from(SEARCH_PATH)),
    ];
    let canons = temp.path().join("canons");
    let mirror = Mirror::new(url, canons.clone(), vars).unwrap();

    // The clone and the rename both succeed; only the sync of the parent
    // after the rename fails, as the first directory sync of this fetch.
    let _clear = ClearSync;
    crate::worktree::fail_sync_at(Some(1));
    let err = mirror.fetch().unwrap_err();
    crate::worktree::fail_sync_at(None);

    let text = err.to_string();
    assert!(text.contains("published the mirror"), "{text}");
    assert!(text.contains("injected directory sync failure"), "{text}");
    assert!(!mirror.exists(), "the failed fetch left a mirror: {text}");
    assert!(!mirror.path().exists(), "{text}");
    let left: Vec<_> = std::fs::read_dir(&canons)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "left behind: {left:?}");

    // A retry clones again, and the reported outcome now matches the state.
    assert_eq!(mirror.fetch().unwrap(), Fetched::Cloned);
    assert!(mirror.exists());
}
