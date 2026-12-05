use crate::git::mirror::{Mirror, key};
use std::path::PathBuf;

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
        "HTTPS://host/canon",
    ] {
        assert!(
            Mirror::new(url, PathBuf::from("/c"), Vec::new()).is_ok(),
            "{url}"
        );
    }
    for url in [
        "fd::17",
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
