//! STD-04 R23: Only direct calls exercise publication guards independently of mirror lookup.

use cw_testkit::TempRoot;
use std::ffi::OsString;
use std::path::PathBuf;

use crate::git::Repository;
use crate::git::mirror;
use crate::git::mirror::{Fetched, Mirror, key};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// Clears the injected sync failure, including when the test panics.
struct ClearSync;

impl Drop for ClearSync {
    fn drop(&mut self) {
        crate::worktree::fail_sync_at(None);
    }
}

/// Clears the injected removal failure, including when the test panics.
struct ClearRemoval;

impl Drop for ClearRemoval {
    fn drop(&mut self) {
        crate::worktree::fail_dir_removal_when(None);
    }
}

struct ClearRename;

impl Drop for ClearRename {
    fn drop(&mut self) {
        crate::worktree::install_after_dir_rename(None);
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test publishes a peer mirror at the interleaving"
)]
fn publish_peer(source: &std::path::Path, target: &std::path::Path) {
    if is_staging(target) {
        std::fs::create_dir(source).unwrap();
        std::fs::write(source.join("peer"), b"peer mirror").unwrap();
    }
}

fn publish_peer_and_fail_sync(source: &std::path::Path, target: &std::path::Path) {
    if is_staging(target) {
        publish_peer(source, target);
        crate::worktree::fail_sync_at(Some(1));
    }
}

fn is_public_key(path: &std::path::Path) -> bool {
    !is_staging(path)
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test publishes a peer mirror with an unsettled marker"
)]
fn publish_unsettled_peer(source: &std::path::Path, target: &std::path::Path) {
    if is_staging(target) {
        publish_peer(source, target);
        std::fs::write(source.join(".canon-unsettled"), b"").unwrap();
    }
}

#[cfg(unix)]
fn publish_peer_with_unverifiable_marker(source: &std::path::Path, target: &std::path::Path) {
    if is_staging(target) {
        publish_peer(source, target);
        std::os::unix::fs::symlink("missing", source.join(".canon-unsettled")).unwrap();
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test inspects a peer mirror in its private root"
)]
fn withdrawal_preserves_a_peer_published_after_rename() {
    for (hook, fail_removal, marker_present) in [
        (
            publish_peer as fn(&std::path::Path, &std::path::Path),
            false,
            false,
        ),
        (publish_peer, true, false),
        (publish_peer_and_fail_sync, false, false),
        (publish_peer_and_fail_sync, true, false),
        (publish_unsettled_peer, false, true),
        (publish_unsettled_peer, true, true),
    ] {
        let (_temp, mirror, canons) = upstream_mirror();
        let _sync = ClearSync;
        let _rename = ClearRename;
        let _removal = ClearRemoval;
        crate::worktree::fail_sync_at(Some(2));
        if fail_removal {
            crate::worktree::fail_dir_removal_when(Some(is_public_key));
        }
        crate::worktree::install_after_dir_rename(Some(hook));
        let err = mirror.fetch(time::OffsetDateTime::UNIX_EPOCH).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("final mirror key remains occupied"), "{text}");
        assert!(
            text.contains(&mirror.path().display().to_string()),
            "{text}"
        );
        assert_eq!(
            std::fs::read(mirror.path().join("peer")).unwrap(),
            b"peer mirror"
        );
        if marker_present {
            assert!(text.contains("unsettled marker is present"), "{text}");
            assert!(mirror.path().join(".canon-unsettled").exists());
        } else {
            assert!(text.contains("unsettled marker is absent"), "{text}");
            assert!(!mirror.path().join(".canon-unsettled").exists());
        }
        let entries: Vec<_> = std::fs::read_dir(canons).unwrap().collect();
        assert_eq!(entries.len(), 1, "failed attempt's staging must be cleaned");
    }
}

#[cfg(unix)]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test makes a peer marker unverifiable and inspects the error"
)]
fn withdrawal_omits_a_peer_marker_whose_state_cannot_be_verified() {
    let (_temp, mirror, _canons) = upstream_mirror();
    let _clear_sync = ClearSync;
    let _clear_rename = ClearRename;
    crate::worktree::fail_sync_at(Some(2));
    crate::worktree::install_after_dir_rename(Some(publish_peer_with_unverifiable_marker));
    let err = mirror.fetch(time::OffsetDateTime::UNIX_EPOCH).unwrap_err();
    crate::worktree::fail_sync_at(None);
    crate::worktree::install_after_dir_rename(None);

    let text = err.to_string();
    assert!(text.contains("final mirror key remains occupied"), "{text}");
    assert!(
        !text.contains("unsettled marker"),
        "the marker state is reported despite the link: {text}"
    );
    assert!(mirror.path().join(".canon-unsettled").is_symlink());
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
        "ssh://git@[::1]/canon.git",
        "ssh://[2001:db8::1]:2222/canon",
        "git@[::1]:canon.git",
        "[::1]:canon.git",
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
        "ext::[::1]:canon.git",
        "helper::https://host/canon",
        "file:///tmp/canon",
        "http://host/canon",
        "/tmp/canon",
        "./canon",
        "host/path:x",
        "a/[::1]:canon.git",
        "[::1]canon.git",
        "[::1]",
        "git@[::1]/canon",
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
fn published_refuses_unsafe_urls_before_git_runs() {
    let repository = Repository::new(PathBuf::from("/c"), None);
    for url in [
        "fd::17",
        "ext::sh -c touch /tmp/x",
        "helper::ssh://host/canon",
        "-option",
        "https://host/\nrepo",
        "https://user@host/repo",
        "ssh://user:password@host/repo",
        "git://user:password@host/repo",
        "ssh://user%3Apassword@host/repo",
        "user:password@host:repo",
        "user:password%40host:repo",
    ] {
        let refused = mirror::published(&repository, url, "0", Vec::new());
        assert_eq!(
            refused.map_err(|err| err.code()),
            Err("canon_url_invalid"),
            "{url:?}"
        );
    }
}

/// A mirror of a one-commit upstream, in a temporary root that outlives it.
#[expect(
    clippy::disallowed_methods,
    reason = "a test sets up a repository and a Git configuration; production code may not"
)]
fn upstream_mirror() -> (TempRoot, Mirror, PathBuf) {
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
    (temp, mirror, canons)
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test inspects the directory a failed withdrawal leaves; production code may not"
)]
fn a_first_fetch_whose_parent_sync_fails_after_the_rename_leaves_no_mirror() {
    let (_temp, mirror, canons) = upstream_mirror();

    // The clone and the rename both succeed; only the sync of the parent
    // after the rename fails, after the marker's directory sync.
    let _clear = ClearSync;
    crate::worktree::fail_sync_at(Some(2));
    let err = mirror.fetch(time::OffsetDateTime::UNIX_EPOCH).unwrap_err();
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
    assert_eq!(
        mirror.fetch(time::OffsetDateTime::UNIX_EPOCH).unwrap(),
        Fetched::Cloned
    );
    assert!(mirror.exists());
}

/// A hidden staging directory, which the injected removal failure selects.
fn is_staging(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.') && name.ends_with(".clone"))
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test inspects the directory a failed withdrawal leaves; production code may not"
)]
fn a_failed_withdrawal_after_a_failed_parent_sync_reports_where_the_mirror_remains() {
    let (_temp, mirror, canons) = upstream_mirror();

    // The publication's parent sync fails, and then so does removing the
    // mirror that withdrawal moved out of sight.
    let _clear = ClearSync;
    let _unremovable = ClearRemoval;
    crate::worktree::fail_sync_at(Some(2));
    crate::worktree::fail_dir_removal_when(Some(is_staging));
    let err = mirror.fetch(time::OffsetDateTime::UNIX_EPOCH).unwrap_err();
    crate::worktree::fail_sync_at(None);
    crate::worktree::fail_dir_removal_when(None);

    let text = err.to_string();
    assert!(text.contains("published the mirror"), "{text}");
    assert!(text.contains("injected directory sync failure"), "{text}");
    assert!(!text.contains("it was removed"), "claimed removal: {text}");
    assert!(text.contains("private staging directory remains"), "{text}");
    assert!(
        text.contains("injected directory removal failure"),
        "{text}"
    );
    let left: Vec<_> = std::fs::read_dir(&canons)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(left.len(), 1, "left behind: {left:?}");
    assert!(
        text.contains("unsettled marker is present"),
        "the verified marker is not reported: {text}"
    );
    assert!(
        text.contains(&left[0].display().to_string()),
        "the error does not name {}: {text}",
        left[0].display()
    );
    assert!(
        text.contains("retry the fetch"),
        "the private staging leftover incorrectly blocks retry: {text}"
    );
    assert!(
        !text.contains("before fetching again"),
        "the private staging leftover is presented as a retry blocker: {text}"
    );

    // What remains is unsettled: no reader uses it, and a retry neither
    // adopts it nor passes it off as a fresh clone.
    assert!(!mirror.exists(), "an unsettled mirror reads as fetched");
    assert!(!mirror.path().exists(), "{text}");
    assert!(
        mirror.fetch(time::OffsetDateTime::UNIX_EPOCH).is_ok(),
        "a retry clones beside the leftover"
    );
    assert!(mirror.exists());
}
