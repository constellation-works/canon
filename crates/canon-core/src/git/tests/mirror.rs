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
        assert_eq!(key(url).as_deref(), Some(name), "{url}");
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
