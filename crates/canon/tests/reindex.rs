//! `canon reindex` through the built binary, on a copy of the format 2
//! fixture canon committed in a repository of its own: a stale `INDEX.md`
//! is named by the lint at its first differing line, `reindex` rewrites it
//! with no version bump and no changelog entry, and the lint is then clean.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test builds a canon on disk and reads what the binary wrote"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixture setup must succeed"
)]

mod support;

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Output;
use support::{Fixture, copy_dir, text, tree};

/// The format 2 fixture canon.
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../canon-core/tests/fixture/canon-two"
);

/// A format 2 canon on disk, committed, and the fixture around it.
struct Canon {
    fx: Fixture,
    dir: PathBuf,
}

impl Canon {
    fn new() -> Self {
        let fx = Fixture::new();
        let dir = fx.elsewhere("canon");
        copy_dir(Path::new(FIXTURE), &dir);
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-qm", "canon"]);
        Self { fx, dir }
    }

    fn run(&self, args: &[&str]) -> Output {
        self.fx.cmd(args).current_dir(&self.dir).output().unwrap()
    }

    fn index(&self, standard: &str) -> PathBuf {
        let directory = std::fs::read_dir(self.dir.join("standards"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .find(|name| name.starts_with(standard))
            .unwrap();
        self.dir.join("standards").join(directory).join("INDEX.md")
    }

    /// Make `standard`'s index stale by changing its first rule line.
    fn stale(&self, standard: &str) -> String {
        let path = self.index(standard);
        let fresh = std::fs::read_to_string(&path).unwrap();
        let stale = fresh.replacen("- R1 · ", "- R1 · stale · ", 1);
        assert_ne!(stale, fresh, "the fixture index lists R1");
        std::fs::write(&path, stale).unwrap();
        fresh
    }

    /// The `index_stale` problems of the lint, as their messages.
    fn stale_problems(&self) -> Vec<String> {
        let lint = self.run(&["lint", "--json"]);
        let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
        report["problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|problem| problem["code"] == "index_stale")
            .map(|problem| problem["message"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[test]
fn the_lint_names_the_first_differing_line_and_the_command() {
    let canon = Canon::new();
    assert!(canon.stale_problems().is_empty());
    canon.stale("STD-02");
    let problems = canon.stale_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].starts_with("STD-02: INDEX.md differs"),
        "{problems:?}"
    );
    assert!(problems[0].contains("at line "), "{problems:?}");
    assert!(problems[0].contains("- R1 · stale · "), "{problems:?}");
    assert!(problems[0].contains("canon reindex"), "{problems:?}");
}

#[test]
fn the_lint_names_the_first_differing_line_when_the_generator_header_is_missing() {
    let canon = Canon::new();
    let path = canon.index("STD-02");
    let fresh = std::fs::read_to_string(&path).unwrap();
    let header = fresh.lines().next().unwrap();
    let malformed = fresh.replacen(header, "not an index", 1);
    assert_ne!(malformed, fresh, "the fixture has the generator header");
    std::fs::write(path, malformed).unwrap();

    let problems = canon.stale_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("at line 1:"), "{problems:?}");
    assert!(
        problems[0].contains("expected \"<!-- canon index generator 3:"),
        "{problems:?}"
    );
    assert!(
        problems[0].contains("found \"not an index\""),
        "{problems:?}"
    );
    assert!(problems[0].contains("canon reindex"), "{problems:?}");
}

#[test]
fn reindex_rewrites_a_stale_index_and_nothing_else() {
    let canon = Canon::new();
    let fresh = canon.stale("STD-02");
    canon.stale("STD-01");
    let before = tree(&canon.dir);
    let out = canon.run(&["reindex", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        printed["standards"].as_array().unwrap().len(),
        2,
        "{printed}"
    );
    assert!(
        printed["standards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|standard| standard["status"] == "written"),
        "{printed}"
    );
    assert_eq!(printed["files"].as_array().unwrap().len(), 2, "{printed}");
    assert_eq!(
        std::fs::read_to_string(canon.index("STD-02")).unwrap(),
        fresh
    );
    assert!(canon.stale_problems().is_empty());
    // Only the two indexes changed: no version, no changelog.
    let after = tree(&canon.dir);
    let changed: Vec<&String> = after
        .iter()
        .filter(|(path, bytes)| before.get(*path) != Some(*bytes))
        .map(|(path, _)| path)
        .collect();
    assert!(
        changed.iter().all(|path| path.ends_with("INDEX.md")),
        "{changed:?}"
    );
    assert_eq!(changed.len(), 2, "{changed:?}");
}

#[test]
fn reindex_of_one_standard_leaves_the_others_and_a_current_canon_is_a_no_op() {
    let canon = Canon::new();
    canon.stale("STD-02");
    canon.stale("STD-01");
    let out = canon.run(&["reindex", "--standard", "std-2", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["standards"][0]["id"], "STD-02", "{printed}");
    assert_eq!(canon.stale_problems().len(), 1);
    let all = canon.run(&["reindex", "--json"]);
    assert_eq!(all.status.code(), Some(0));
    assert!(canon.stale_problems().is_empty());
    let before = tree(&canon.dir);
    let again = canon.run(&["reindex", "--json"]);
    assert_eq!(again.status.code(), Some(0));
    let printed: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(printed["files"].as_array().unwrap().len(), 0, "{printed}");
    assert!(tree(&canon.dir) == before);
}

#[test]
fn reindex_refuses_an_unknown_standard_and_leaves_another_generators_index() {
    let canon = Canon::new();
    let before = tree(&canon.dir);
    let out = canon.run(&["reindex", "--standard", "STD-77", "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: Value =
        serde_json::from_slice(&out.stderr).unwrap_or_else(|_| panic!("{}", text(&out.stderr)));
    assert_eq!(error["code"], "unknown_standard", "{error}");
    assert!(tree(&canon.dir) == before);
    let path = canon.index("STD-02");
    let newer = std::fs::read_to_string(&path)
        .unwrap()
        .replacen("generator 3:", "generator 4:", 1);
    std::fs::write(&path, &newer).unwrap();
    let out = canon.run(&["reindex", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        printed["standards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|standard| standard["id"] == "STD-02" && standard["status"] == "left"),
        "{printed}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn reindex_refuses_a_directory_at_the_index_path_and_writes_nothing() {
    let canon = Canon::new();
    let path = canon.index("STD-02");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(
        path.is_dir(),
        "the fixture now holds a directory at the index"
    );
    let before = tree(&canon.dir);
    let out = canon.run(&["reindex", "--standard", "STD-02", "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: Value =
        serde_json::from_slice(&out.stderr).unwrap_or_else(|_| panic!("{}", text(&out.stderr)));
    assert_eq!(error["code"], "layout_invalid", "{error}");
    assert!(
        error["error"]
            .as_str()
            .unwrap_or_default()
            .contains("is not a regular file"),
        "{error}"
    );
    assert!(tree(&canon.dir) == before, "the checkout is unchanged");
}

#[test]
fn a_copy_missing_only_its_final_newline_is_named_on_the_line_it_ends() {
    let canon = Canon::new();
    let path = canon.index("STD-02");
    let fresh = std::fs::read_to_string(&path).unwrap();
    let bare = fresh.strip_suffix('\n').unwrap().to_owned();
    std::fs::write(&path, &bare).unwrap();
    let last = bare.rsplit('\n').next().unwrap();
    let line = bare.matches('\n').count() + 1;

    let problems = canon.stale_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains(&format!(
            "at line {line}: expected \"{last}\" followed by a line break, found \"{last}\" with no line break"
        )),
        "{problems:?}"
    );
    assert!(problems[0].contains("canon reindex"), "{problems:?}");

    let out = canon.run(&["reindex", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), fresh);
    assert!(canon.stale_problems().is_empty());
}

#[test]
fn reindex_rewrites_an_index_an_older_generator_wrote() {
    let canon = Canon::new();
    let path = canon.index("STD-02");
    let current = std::fs::read_to_string(&path).unwrap();
    let older = current.replacen("generator 3:", "generator 1:", 1);
    assert_ne!(older, current);
    std::fs::write(&path, &older).unwrap();
    assert!(canon.stale_problems().is_empty());

    let out = canon.run(&["reindex", "--json"]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        printed["standards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|standard| standard["id"] == "STD-02" && standard["status"] == "written"),
        "{printed}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), current);
}
