//! STD-04 R23: pure glob, selector, range and summary parsing edge cases as tables.

use std::collections::BTreeMap;

use crate::app::resolve::rule::{Selector, as_written, glob_matches, ranges, selector, summary};
use crate::format::cite;
use crate::format::vendor::lock::Renumbered;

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
fn a_summary_only_skips_abbreviations_at_word_boundaries() {
    assert_eq!(
        summary(" Keep secrets out of envs. Next."),
        "Keep secrets out of envs."
    );
    assert_eq!(summary(" Ship to devs. Next."), "Ship to devs.");
    assert_eq!(
        summary(" Use a tool, e.g. grep. Next."),
        "Use a tool, e.g. grep."
    );
    assert_eq!(summary(" A vs. B is chosen. Next."), "A vs. B is chosen.");
}

#[test]
fn a_summary_keeps_a_star_inside_a_code_span() {
    assert_eq!(
        summary(
            " *No glob imports.* A `use` MUST NOT import with `*`, enforced by \
             `clippy::wildcard_imports` and `clippy::enum_glob_use`."
        ),
        "No glob imports. A `use` MUST NOT import with `*`, enforced by \
         `clippy::wildcard_imports` and `clippy::enum_glob_use`."
    );
    assert_eq!(
        summary(" Code MUST NOT use *glob* imports with `*`. Next."),
        "Code MUST NOT use glob imports with `*`."
    );
    assert_eq!(
        summary(" Code `` `*` `` stays whole"),
        "Code `` `*` `` stays whole"
    );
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

/// `STD-11` moved to `STD-08`, whose retired holder ended at version 4.
fn renumbering() -> Renumbered {
    Renumbered {
        date: "2027-01-14".to_owned(),
        map: BTreeMap::from([("STD-11".to_owned(), "STD-08".to_owned())]),
        until: BTreeMap::from([("STD-08".to_owned(), 4)]),
    }
}

/// The standards `text` cites once read as written on `as_of` (the retired
/// holder of a reissued number as `STD-nn@<until>`), with the codes of the
/// problems found.
fn written(text: &str, as_of: Option<&str>) -> (Vec<String>, Vec<&'static str>) {
    let mut reading = cite::read(text);
    let problems = as_written(&mut reading, &renumbering(), as_of);
    (
        reading
            .cited
            .iter()
            .map(|cited| cited.standard.clone())
            .collect(),
        problems.iter().map(|problem| problem.code).collect(),
    )
}

#[test]
fn a_citation_is_read_as_written_before_or_after_the_renumbering() {
    // Today the old number is refused, naming the new one.
    assert_eq!(
        written("STD-11 §R3", None),
        (Vec::new(), vec!["standard_renumbered"])
    );
    // Written before the renumbering, it is the moved standard.
    assert_eq!(
        written("STD-11 §R3", Some("2027-01-13")),
        (vec!["STD-08".to_owned()], Vec::new())
    );
    // A version under the old number was only ever the moved standard's.
    assert_eq!(
        written("STD-11@2 §R3", None),
        (vec!["STD-08".to_owned()], Vec::new())
    );
    // The reissued number at or below the retired holder's last version is
    // the retired standard; above it, or unversioned today, the moved one.
    assert_eq!(
        written("STD-08@4 §R1", None),
        (vec!["STD-08@4".to_owned()], Vec::new())
    );
    assert_eq!(
        written("STD-08@5 §R1", None),
        (vec!["STD-08".to_owned()], Vec::new())
    );
    assert_eq!(
        written("STD-08 §R1", None),
        (vec!["STD-08".to_owned()], Vec::new())
    );
    assert_eq!(
        written("STD-08 §R1", Some("2027-01-13")),
        (vec!["STD-08@4".to_owned()], Vec::new())
    );
    assert_eq!(
        written("STD-08 §R1", Some("2027-01-14")),
        (vec!["STD-08".to_owned()], Vec::new())
    );
}
