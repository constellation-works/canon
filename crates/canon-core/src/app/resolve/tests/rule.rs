use crate::app::resolve::rule::{
    Selector, citations, glob_matches, ranges, selector, standard_id, summary,
};

/// `path` relative to `/repo`, as a resolved root gives it.
fn under_repo(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/repo")?;
    if rest.is_empty() {
        return Some(String::new());
    }
    rest.strip_prefix('/')
        .map(|rest| rest.trim_end_matches('/').to_owned())
}

/// A file selector for `path`.
fn file(path: &str) -> Selector {
    Selector {
        path: path.to_owned(),
        under: false,
    }
}

/// A directory selector for `path`.
fn dir(path: &str) -> Selector {
    Selector {
        path: path.to_owned(),
        under: true,
    }
}

#[test]
fn a_glob_matches_a_file_segment_by_segment() {
    let cases = [
        ("**/*.css", "a.css", true),
        ("**/*.css", "x/y/a.css", true),
        ("**/*.css", "a.css.map", false),
        ("*.css", "a.css", true),
        ("*.css", "x/a.css", false),
        ("src/**", "src/a/b.rs", true),
        ("src/**", "src", false),
        ("src/*/mod.rs", "src/a/mod.rs", true),
        ("src/*/mod.rs", "src/a/b/mod.rs", false),
        ("src/**/mod.rs", "src/mod.rs", true),
        ("src/**/mod.rs", "src/a/b/mod.rs", true),
        ("docs/?.md", "docs/a.md", true),
        ("docs/[ab].md", "docs/c.md", false),
        ("docs/[ab].md", "docs/b.md", true),
        ("docs/[!ab].md", "docs/c.md", true),
        ("docs/[a-c].md", "docs/b.md", true),
        ("docs/[a.md", "docs/[a.md", true),
        ("**", "anything/at/all", true),
        ("A.css", "a.css", false),
    ];
    for (glob, path, want) in cases {
        assert_eq!(glob_matches(glob, &file(path)), want, "{glob} {path}");
    }
}

#[test]
fn a_glob_matches_a_directory_when_it_could_match_a_file_under_it() {
    let cases = [
        ("src/**", "src", true),
        ("src/**", "src/a", true),
        ("src/**", "docs", false),
        ("src/a/*.rs", "src", true),
        ("src/a/*.rs", "src/a", true),
        ("src/a/*.rs", "src/a/b", false),
        ("**/*.css", "anywhere/deep", true),
        ("src/a", "src", true),
        ("src/a", "src/a", false),
        ("src/a", "src/a/b", false),
        ("**/x.rs", "", true),
    ];
    for (glob, path, want) in cases {
        assert_eq!(glob_matches(glob, &dir(path)), want, "{glob} {path}");
    }
}

#[test]
fn a_selector_names_a_file_a_directory_or_a_symbol_s_file() {
    let read = |text: &str| selector(text, under_repo);
    assert_eq!(read("file:./a/b.rs"), Ok(file("a/b.rs")));
    assert_eq!(read("a/b.rs"), Ok(file("a/b.rs")));
    assert_eq!(read("a/./b.rs"), Ok(file("a/b.rs")));
    assert_eq!(read("symbol:a/b.rs#name:fn"), Ok(file("a/b.rs")));
    assert_eq!(read("dir:src/"), Ok(dir("src")));
    assert_eq!(
        read("src/"),
        Ok(dir("src")),
        "a trailing / names a directory"
    );
    assert_eq!(read("dir:."), Ok(dir("")));
    assert_eq!(read("/repo/a/b.rs"), Ok(file("a/b.rs")));
    assert_eq!(read("dir:/repo"), Ok(dir("")));
}

#[test]
fn a_selector_that_leaves_the_root_or_names_nothing_is_refused() {
    for text in [
        "/elsewhere/a.rs",
        "/repository/a.rs",
        "../other/x.css",
        "src/../x.rs",
        "dir:..",
        "dir:",
        "file:",
        "symbol:#name",
        "dir:/repo/..",
    ] {
        assert!(selector(text, under_repo).is_err(), "{text}");
    }
    assert!(
        selector("/repo/a.rs", |_| None).is_err(),
        "a path the root does not hold"
    );
}

#[test]
fn a_standard_id_is_read_ignoring_case_as_two_digits_at_least() {
    assert_eq!(standard_id("std-2"), Some("STD-02".to_owned()));
    assert_eq!(standard_id("STD-007"), Some("STD-07".to_owned()));
    assert_eq!(standard_id("STD-123"), Some("STD-123".to_owned()));
    assert_eq!(standard_id("STD-"), None);
    assert_eq!(standard_id("STD-2x"), None);
    assert_eq!(standard_id("ui"), None);
}

#[test]
fn every_form_of_citation_is_read_once_in_order() {
    let text = "STD-07 §R1, R3 and STD-1 §R2 / R3, STD-07@1 §R1 again; see STD-07 §P3 and \
                STD-99 §R1. std-02 §r4 & §R5; XSTD-03 §R1; STD-04@ §R1";
    let cited = citations(text);
    let found: Vec<(&str, &str)> = cited
        .iter()
        .map(|(id, rule)| (id.as_str(), rule.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("STD-07", "1"),
            ("STD-07", "3"),
            ("STD-01", "2"),
            ("STD-01", "3"),
            ("STD-99", "1"),
            ("STD-02", "4"),
            ("STD-02", "5"),
        ]
    );
}

#[test]
fn ranges_join_runs_of_rule_numbers() {
    assert_eq!(ranges(&[7, 1, 2, 3, 27, 28, 30]), "R1–R3, R7, R27–R28, R30");
    assert_eq!(ranges(&[]), "");
}

#[test]
fn a_summary_is_the_first_sentence_after_an_italic_name() {
    assert_eq!(
        summary(
            " *Declared layer order.* Code in a lower layer MUST NOT import from a higher one, \
             and the architecture map says which."
        ),
        "Declared layer order. Code in a lower layer MUST NOT import from a higher one, and the \
         architecture map says which."
    );
    assert_eq!(
        summary(
            " A verb MUST mean the same thing on every noun, e.g. `list` always lists. Second."
        ),
        "A verb MUST mean the same thing on every noun, e.g. `list` always lists."
    );
    assert_eq!(
        summary(" Code `a. b` stays whole. Next."),
        "Code `a. b` stays whole."
    );
    assert_eq!(summary(" *Name only.*"), "Name only.");
}

#[test]
fn a_long_summary_is_cut_with_an_ellipsis() {
    let long = summary(
        " `Result<T, E>` MUST carry a typed error, never a string: the whole point is that a \
         caller can match on it, which is why this sentence runs on well past the cut at one \
         hundred and twenty characters.",
    );
    assert_eq!(long.chars().count(), 120);
    assert!(long.starts_with("`Result<T, E>` MUST carry a typed error, never a string: the whole"));
    assert!(long.ends_with('…'));
}

#[test]
fn a_rule_number_too_large_for_an_integer_is_read_whole() {
    let cited = citations("STD-01 §R99999999999999999999, R007 and STD-0 §R1");
    let found: Vec<(&str, &str)> = cited
        .iter()
        .map(|(id, rule)| (id.as_str(), rule.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("STD-01", "99999999999999999999"),
            ("STD-01", "7"),
            ("STD-00", "1")
        ]
    );
}
