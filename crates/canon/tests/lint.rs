//! `canon lint` through the built binary: a clean canon exits 0 with a
//! notice, a broken one prints every problem and exits 1, `--rev` reads a
//! commit rather than the working tree, a directory without a canon is
//! named, and a format 2 adopter's record is checked against the files
//! beside it. Each test copies `tests/fixture/canon/` into its own temp root
//! or writes its adopter there.
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test copies the fixture canon and runs git and the binary"
)]

mod support;

use cw_testkit::Goldens;
use std::path::{Path, PathBuf};
use std::process::Output;

use support::Fixture;

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A fixture with a copy of the canon at `canon/`.
fn canon() -> (Fixture, PathBuf) {
    let fx = Fixture::new();
    let dir = fx.canon("canon");
    (fx, dir)
}

/// The binary with `args`, run in `dir`, so the output names it `.`.
fn lint_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(&["--root", "data", "lint"]);
    cmd.args(args).current_dir(dir);
    cmd.output().unwrap()
}

/// Break the standard: drop its `why.md`, so the layout and every rule's
/// reason go missing.
fn break_canon(dir: &Path) {
    let standard = dir.join("standards/STD-01-todo-comments");
    std::fs::remove_file(standard.join("why.md")).unwrap();
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn a_clean_canon_exits_zero_with_a_notice_and_an_empty_stdout() {
    let (fx, dir) = canon();
    let out = lint_in(&fx, &dir, &["."]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(text(&out.stderr), ".: no problems in 1 standard(s)\n");
    let json = lint_in(&fx, &dir, &["--json"]);
    assert_eq!(json.status.code(), Some(0));
    goldens().assert("output/lint-clean.json", &text(&json.stdout));
}

#[test]
fn a_broken_canon_lists_every_problem_and_exits_one() {
    let (fx, dir) = canon();
    break_canon(&dir);
    let plain = lint_in(&fx, &dir, &["."]);
    assert_eq!(plain.status.code(), Some(1));
    assert!(
        text(&plain.stderr).starts_with("error: .: the canon has "),
        "{}",
        text(&plain.stderr)
    );
    goldens().assert("output/lint-broken.plain.txt", &text(&plain.stdout));
    let table = lint_in(&fx, &dir, &["--format", "table"]);
    goldens().assert("output/lint-broken.table.txt", &text(&table.stdout));
    let json = lint_in(&fx, &dir, &["--json"]);
    assert_eq!(json.status.code(), Some(1));
    goldens().assert("output/lint-broken.json", &text(&json.stdout));
    let error: serde_json::Value = serde_json::from_slice(&json.stderr).unwrap();
    assert_eq!(error["code"], "lint_failed");
}

#[test]
fn rev_reads_the_commit_and_not_the_working_tree() {
    let (fx, dir) = canon();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);
    break_canon(&dir);
    assert_eq!(lint_in(&fx, &dir, &["."]).status.code(), Some(1));
    let at_head = lint_in(&fx, &dir, &["--rev", "HEAD", "--json"]);
    assert_eq!(at_head.status.code(), Some(0), "{}", text(&at_head.stderr));
    let payload: serde_json::Value = serde_json::from_slice(&at_head.stdout).unwrap();
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["commit"].as_str().map(str::len), Some(40));
}

#[test]
fn a_directory_without_a_canon_is_named() {
    let (fx, dir) = canon();
    let empty = dir.join("standards");
    let out = lint_in(&fx, &empty, &["--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_found");
    assert_eq!(error["error"], ".: holds no canon.toml");
}

#[test]
fn a_file_given_as_the_directory_is_named_as_no_directory() {
    let (fx, dir) = canon();
    let out = lint_in(&fx, &dir, &["canon.toml", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "path_not_directory");
    assert_eq!(error["error"], "canon.toml: not a directory");
}

#[test]
fn an_unknown_revision_is_refused_with_a_hint_in_both_modes() {
    // STD-01 R19, R20, R21: the error names the rejected revision, and its
    // hint says how to choose an existing one, in JSON and in human output.
    let (fx, dir) = canon();
    fx.git(&dir, &["init", "-q"]);
    // Before any commit no revision exists, and the hint must still be
    // actionable there: its remedy is to commit first.
    let unborn = lint_in(&fx, &dir, &["--rev", "no-such-branch", "--json"]);
    assert_eq!(unborn.status.code(), Some(1));
    let unborn_error: serde_json::Value = serde_json::from_slice(&unborn.stderr).unwrap();
    assert_eq!(unborn_error["code"], "rev_unknown");
    assert!(
        unborn_error["hint"]
            .as_str()
            .is_some_and(|hint| !hint.is_empty()),
        "{unborn_error}"
    );
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);
    let json = lint_in(&fx, &dir, &["--rev", "no-such-branch", "--json"]);
    assert_eq!(json.status.code(), Some(1));
    assert_eq!(text(&json.stdout), "");
    let error: serde_json::Value = serde_json::from_slice(&json.stderr).unwrap();
    assert_eq!(error["code"], "rev_unknown");
    let hint = error["hint"].as_str().expect("rev_unknown carries a hint");
    assert!(!hint.is_empty(), "{error}");

    let plain = lint_in(&fx, &dir, &["--rev", "no-such-branch"]);
    assert_eq!(plain.status.code(), Some(1));
    assert_eq!(text(&plain.stdout), "");
    let stderr = text(&plain.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{stderr:?}");
    assert!(
        lines[0].starts_with("error: no-such-branch: no such commit"),
        "{stderr:?}"
    );
    assert_eq!(lines[1], format!("hint: {hint}"));
}

#[test]
fn rev_reports_a_canon_broken_at_the_commit() {
    let (fx, dir) = canon();
    fx.git(&dir, &["init", "-q"]);
    break_canon(&dir);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "broken"]);
    let out = lint_in(&fx, &dir, &["--rev", "HEAD", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["problems"][0]["code"], "layout_missing");
}

#[test]
fn a_relative_directory_is_read_from_where_the_command_runs() {
    let (fx, dir) = canon();
    let parent = dir.parent().unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);
    for args in [
        &["canon", "--json"][..],
        &["canon", "--rev", "HEAD", "--json"],
    ] {
        let out = lint_in(&fx, parent, args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
        let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(payload["dir"], "canon");
    }
}

#[test]
fn a_path_that_names_no_directory_beneath_the_root_is_a_problem_row() {
    for path in ["none", "missing/dir", "canon.toml", "canon.toml/dir"] {
        let (fx, dir) = canon();
        let config = format!("[canon]\nformat = 1\nname = \"example\"\npath = {path:?}\n");
        std::fs::write(dir.join("canon.toml"), config).unwrap();
        let out = lint_in(&fx, &dir, &["--json"]);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{path:?}: {}",
            text(&out.stderr)
        );
        let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let codes: Vec<&str> = payload["problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|problem| problem["code"].as_str())
            .collect();
        assert_eq!(codes, vec!["layout_missing"], "{path:?}: {codes:?}");
    }
}

#[test]
fn an_unsafe_path_is_config_invalid_without_reading_it() {
    // Every unsafe form is refused as `config_invalid`, naming `path`, in
    // the working tree and at a commit. `./standards` exists, so
    // `config_invalid` there proves the path was validated, not read.
    let unsafe_toml: Vec<String> = [
        ".",
        "..",
        "../x",
        "a/../b",
        "a/./b",
        "./standards",
        ".git",
        ".GIT",
        ".Git/x",
        ".GIT/x",
        "/etc",
        "/",
        "",
    ]
    .iter()
    .map(|path| format!("[canon]\nformat = 1\nname = \"example\"\npath = {path:?}\n"))
    .chain(std::iter::once(
        "[canon]\nformat = 1\nname = \"example\"\npath = \"a\\u0001b\"\n".to_owned(),
    ))
    .collect();
    for config in &unsafe_toml {
        for rev in [false, true] {
            let (fx, dir) = canon();
            std::fs::write(dir.join("canon.toml"), config).unwrap();
            fx.git(&dir, &["init", "-q"]);
            fx.git(&dir, &["add", "-A"]);
            fx.git(&dir, &["commit", "-q", "-m", "canon"]);
            // Break the working tree after the commit, so a read of the
            // working tree would see a different canon than the commit.
            // Both modes must still report the declaration alone.
            break_canon(&dir);
            let args: Vec<&str> = if rev {
                vec!["--rev", "HEAD", "--json"]
            } else {
                vec!["--json"]
            };
            let out = lint_in(&fx, &dir, &args);
            assert_eq!(
                out.status.code(),
                Some(1),
                "{config:?} rev={rev}: {}",
                text(&out.stderr)
            );
            let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let problems = payload["problems"].as_array().unwrap();
            let codes: Vec<&str> = problems
                .iter()
                .filter_map(|problem| problem["code"].as_str())
                .collect();
            assert_eq!(
                codes,
                vec!["config_invalid"],
                "{config:?} rev={rev}: {codes:?}"
            );
            let message = problems[0]["message"].as_str().unwrap();
            assert!(
                message.contains("path"),
                "{config:?} rev={rev}: {message:?}"
            );
            assert_eq!(
                payload["standards"].as_array().unwrap().len(),
                0,
                "{config:?} rev={rev}"
            );
            let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(
                error["code"], "lint_failed",
                "{config:?} rev={rev}: {error}"
            );
        }
    }
}

#[test]
fn a_script_name_with_a_control_character_is_index_invalid() {
    let (fx, dir) = canon();
    let rules_path = dir.join("standards/STD-01-todo-comments/rules.toml");
    let valid = std::fs::read_to_string(&rules_path).unwrap();
    let ok = lint_in(&fx, &dir, &["--json"]);
    assert_eq!(ok.status.code(), Some(0), "{}", text(&ok.stderr));

    for script in [
        "checks/todo\\u0001item.sh",
        "checks/todo\\u001bitem.py",
        "checks/todo\\u007fitem.sh",
    ] {
        let (fx, dir) = canon();
        let rules_path = dir.join("standards/STD-01-todo-comments/rules.toml");
        let broken = valid.replace("checks/todo-item.sh", script);
        std::fs::write(&rules_path, broken).unwrap();
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", "canon"]);
        for rev in [false, true] {
            let codes = lint_codes(&fx, &dir, rev);
            assert!(
                codes.contains(&("STD-01".to_owned(), "index_invalid".to_owned())),
                "{script} rev={rev}: {codes:?}"
            );
        }
    }
}

#[test]
fn a_retired_entry_with_a_control_character_is_config_invalid() {
    let retired_toml = [
        r#"retired = [{ id = "STD-0\u00012" }]"#,
        r#"retired = [{ id = "STD-02", into = "STD-0\u001b3" }]"#,
        r#"retired = [{ id = "STD-02", rules = { "R\u00011" = ["STD-01 §R1"] } }]"#,
        r#"retired = [{ id = "STD-02", rules = { R1 = ["STD-01 §R\u001b1"] } }]"#,
        r#"retired = [{ id = "STD-02", rules = { R1 = [] }, relocated = { "R\u00011" = "runbook.md" } }]"#,
        r#"retired = [{ id = "STD-02", rules = { R1 = [] }, relocated = { R1 = "runbook\u001b.md" } }]"#,
    ];
    for retired in retired_toml {
        let config = format!("[canon]\nformat = 2\nname = \"example\"\n{retired}\n");
        let (fx, dir) = canon();
        std::fs::write(dir.join("canon.toml"), &config).unwrap();
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", "canon"]);
        for rev in [false, true] {
            let codes = lint_codes(&fx, &dir, rev);
            assert_eq!(
                codes,
                vec![("canon".to_owned(), "config_invalid".to_owned())],
                "{retired} rev={rev}"
            );
        }
    }
}

/// A format 2 canon: `canon-core`'s `canon-two` fixture at its own temp
/// root, committed, so `lint --rev` reads the same files as the working tree.
fn format_two_canon() -> (Fixture, PathBuf) {
    let fx = Fixture::new();
    let dir = fx.elsewhere("canon");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &dir,
    );
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);
    (fx, dir)
}

/// Replace `from` once with `to` in `directory`'s `rules.toml`, then commit.
fn edit_rules(fx: &Fixture, dir: &Path, directory: &str, from: &str, to: &str) {
    let path = dir.join("standards").join(directory).join("rules.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{directory} rules.toml lacks {from:?}");
    std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    fx.git(dir, &["add", "-A"]);
    fx.git(dir, &["commit", "-q", "-m", "edit"]);
}

/// The `(standard, code)` pairs a `rules.toml` of `directory` that is not
/// TOML gives, working tree or commit: the malformed index's refusal today,
/// which a refused control character must match.
fn malformed_index_codes(directory: &str, rev: bool) -> Vec<(String, String)> {
    let (fx, dir) = format_two_canon();
    edit_rules(&fx, &dir, directory, "[R1]", "this is = [not toml\n[R1]");
    lint_codes(&fx, &dir, rev)
}

#[test]
fn a_rules_toml_value_a_command_prints_with_a_control_character_is_refused_as_malformed() {
    // Each value is one a command prints: `relocated` in sync's and resolve's
    // output, `moved_to` and `merged_into` raw in lint's messages, and `refs`,
    // `realizes` and `refines` in lint's messages with `{:?}`.
    let cases = [
        (
            "STD-01-commit-messages",
            "STD-01",
            "merged_into = \"R4\"",
            "merged_into = \"R4\"\nrelocated = \"runbook\\u001b.md\"",
        ),
        (
            "STD-01-commit-messages",
            "STD-01",
            "merged_into = \"R4\"",
            "merged_into = \"R4\"\nmoved_to = [\"CP-1\\u001b\"]",
        ),
        (
            "STD-01-commit-messages",
            "STD-01",
            "merged_into = \"R4\"",
            "merged_into = \"R\\u001b4\"",
        ),
        (
            "STD-01-commit-messages",
            "STD-01",
            "refs = [\"task-a\"]",
            "refs = [\"task-a\\u001b\"]",
        ),
        (
            "STD-01-commit-messages",
            "STD-01",
            "refines = [\"CP-1\"]",
            "refines = [\"CP-\\u001b1\"]",
        ),
        (
            "STD-02-todo-comments",
            "STD-02",
            "realizes = [\"R1\"]",
            "realizes = [\"R\\u001b1\"]",
        ),
    ];
    for (directory, standard, from, to) in cases {
        for rev in [false, true] {
            let malformed = malformed_index_codes(directory, rev);
            let (fx, dir) = format_two_canon();
            edit_rules(&fx, &dir, directory, from, to);
            let codes = lint_codes(&fx, &dir, rev);
            assert!(
                codes.contains(&(standard.to_owned(), "index_invalid".to_owned())),
                "{to:?} rev={rev}: {codes:?}"
            );
            assert_eq!(codes, malformed, "{to:?} rev={rev}");
        }
    }
}

#[test]
fn an_ordinary_relocated_value_lints_clean_with_its_index_line() {
    let (fx, dir) = format_two_canon();
    edit_rules(
        &fx,
        &dir,
        "STD-01-commit-messages",
        "merged_into = \"R4\"",
        "merged_into = \"R4\"\nrelocated = \"runbook.md\"",
    );
    let index = dir.join("standards/STD-01-commit-messages/INDEX.md");
    let before = std::fs::read_to_string(&index).unwrap();
    let after = before.replacen(
        "- R2 · merged into R4\n",
        "- R2 · merged into R4; relocated: runbook.md\n",
        1,
    );
    assert_ne!(before, after, "INDEX.md lacks the retired rule's line");
    std::fs::write(&index, after).unwrap();
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "index"]);
    for args in [&["--json"][..], &["--rev", "HEAD", "--json"][..]] {
        let out = lint_in(&fx, &dir, args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
}

/// The `(standard, code)` pairs of a `--json` lint, working tree or commit.
fn lint_codes(fx: &Fixture, dir: &Path, rev: bool) -> Vec<(String, String)> {
    let args: Vec<&str> = if rev {
        vec!["--rev", "HEAD", "--json"]
    } else {
        vec!["--json"]
    };
    let out = lint_in(fx, dir, &args);
    assert_eq!(
        out.status.code(),
        Some(1),
        "rev={rev}: {}",
        text(&out.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    payload["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            (
                problem["standard"].as_str().unwrap().to_owned(),
                problem["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_non_utf8_canon_toml_is_config_invalid_in_both_modes() {
    for rev in [false, true] {
        let (fx, dir) = canon();
        let mut bytes = b"# \xff\xfe comment\n".to_vec();
        bytes.extend(std::fs::read(dir.join("canon.toml")).unwrap());
        std::fs::write(dir.join("canon.toml"), bytes).unwrap();
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", "canon"]);
        let codes = lint_codes(&fx, &dir, rev);
        assert_eq!(
            codes,
            vec![("canon".to_owned(), "config_invalid".to_owned())],
            "rev={rev}"
        );
    }
}

#[test]
fn a_non_utf8_standard_file_is_a_utf8_invalid_row_in_both_modes() {
    for file in ["STD-01.md", "why.md", "exemplars.md", "rules.toml"] {
        for rev in [false, true] {
            let (fx, dir) = canon();
            let path = dir.join("standards/STD-01-todo-comments").join(file);
            let mut bytes = std::fs::read(&path).unwrap();
            bytes.splice(0..0, b"# \xff\xfe\n".iter().copied());
            std::fs::write(&path, bytes).unwrap();
            fx.git(&dir, &["init", "-q"]);
            fx.git(&dir, &["add", "-A"]);
            fx.git(&dir, &["commit", "-q", "-m", "canon"]);
            let codes = lint_codes(&fx, &dir, rev);
            assert!(
                codes.contains(&("STD-01".to_owned(), "utf8_invalid".to_owned())),
                "{file} rev={rev}: {codes:?}"
            );
        }
    }
}

#[test]
fn rev_in_a_subdirectory_of_a_repository_never_reads_the_repository() {
    let (fx, dir) = canon();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);
    let out = lint_in(&fx, &dir.join("standards"), &["--rev", "HEAD", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "git_failed");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("not a git repository"),
        "{error}"
    );
}

/// Remove the standard directory, so its place can hold something else.
fn remove_standard(standard: &Path) {
    std::fs::remove_dir_all(standard).unwrap();
}

/// Move the standard out of the canon and link its place to it. Its
/// `why.md` is removed first, so a lint that followed the link would report
/// a missing entry for `STD-01`.
fn link_to_directory(fx: &Fixture, standard: &Path) {
    let outside = fx.elsewhere("outside/STD-01-todo-comments");
    std::fs::rename(standard, &outside).unwrap();
    std::fs::remove_file(outside.join("why.md")).unwrap();
    std::os::unix::fs::symlink(&outside, standard).unwrap();
}

fn link_to_file(fx: &Fixture, standard: &Path) {
    remove_standard(standard);
    let file = fx.elsewhere("outside.md");
    std::fs::write(&file, "# a file\n").unwrap();
    std::os::unix::fs::symlink(&file, standard).unwrap();
}

fn dangling_link(fx: &Fixture, standard: &Path) {
    remove_standard(standard);
    std::os::unix::fs::symlink(fx.elsewhere("missing"), standard).unwrap();
}

fn link_to_itself(_fx: &Fixture, standard: &Path) {
    remove_standard(standard);
    std::os::unix::fs::symlink(standard, standard).unwrap();
}

fn regular_file(_fx: &Fixture, standard: &Path) {
    remove_standard(standard);
    std::fs::write(standard, "# a file\n").unwrap();
}

#[test]
fn a_standard_entry_that_is_not_a_directory_is_layout_extra_and_never_followed() {
    type Make = fn(&Fixture, &Path);
    let cases: [(&str, Make); 5] = [
        ("a link to a directory", link_to_directory),
        ("a link to a file", link_to_file),
        ("a dangling link", dangling_link),
        ("a link to itself", link_to_itself),
        ("a regular file", regular_file),
    ];
    for (case, make) in cases {
        for rev in [false, true] {
            let (fx, dir) = canon();
            make(&fx, &dir.join("standards/STD-01-todo-comments"));
            if rev {
                fx.git(&dir, &["init", "-q"]);
                fx.git(&dir, &["add", "-A"]);
                fx.git(&dir, &["commit", "-q", "-m", "canon"]);
            }
            let codes = lint_codes(&fx, &dir, rev);
            assert_eq!(
                codes,
                vec![("canon".to_owned(), "layout_extra".to_owned())],
                "{case} rev={rev}"
            );
        }
    }
}

/// A format 2 adopter in `fx`'s `adopter/`: a record whose profile names a
/// key its vendored vocabulary lacks, a deviation whose decision has no
/// such anchor, and a `check.sh` generated for the profile `rust`.
fn format_two_adopter(fx: &Fixture) -> PathBuf {
    let dir = fx.base().join("adopter");
    let vendored = dir.join("docs/standards");
    std::fs::create_dir_all(&vendored).unwrap();
    std::fs::create_dir_all(dir.join("docs/design/history")).unwrap();
    let record = "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\nstandards = \
        [\"STD-01\"]\nprofile = [\"go\"]\n\n[[adopt.deviation]]\nrule = \"STD-01@3 §R1\"\n\
        decision = \"docs/design/history/4_decisions.md#long-subjects\"\nkind = \"waiver\"\n";
    std::fs::write(dir.join("canon.toml"), record).unwrap();
    std::fs::write(
        vendored.join("vocabulary.toml"),
        "[profile.rust]\ntitle = \"Rust\"\n",
    )
    .unwrap();
    std::fs::write(
        vendored.join("check.sh"),
        "#!/bin/sh\n# canon profile: rust\n# canon declined:\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("docs/design/history/4_decisions.md"),
        "# Decisions\n\n## Short subjects\n",
    )
    .unwrap();
    dir
}

#[test]
fn a_format_two_record_is_checked_against_the_files_beside_it_in_both_modes() {
    let fx = Fixture::new();
    let dir = format_two_adopter(&fx);
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopter"]);
    let expected: Vec<(String, String)> = [
        "profile_unknown",
        "deviation_decision_missing",
        "checks_stale",
    ]
    .iter()
    .map(|code| ("adopt".to_owned(), (*code).to_owned()))
    .collect();

    assert_eq!(lint_codes(&fx, &dir, false), expected);
    assert_eq!(lint_codes(&fx, &dir, true), expected);
    let plain = lint_in(&fx, &dir, &["."]);
    assert_eq!(plain.status.code(), Some(1));
    let stderr = text(&plain.stderr);
    assert!(
        stderr.starts_with("error: .: the adopter declaration has ")
            && !stderr.contains("the canon"),
        "{stderr}"
    );
    std::fs::write(
        dir.join("docs/design/history/4_decisions.md"),
        "# Decisions\n\n## Long subjects\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        std::fs::read_to_string(dir.join("canon.toml"))
            .unwrap()
            .replace("[\"go\"]", "[\"rust\"]"),
    )
    .unwrap();
    let out = lint_in(&fx, &dir, &["."]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stdout));
}

/// Canon no longer reads the answers in `foresight.toml` or the passes in
/// `UPKEEP.md`: a leftover one is not read, in both modes.
#[test]
fn leftover_foresight_and_upkeep_files_are_ignored_in_both_modes() {
    let fx = Fixture::new();
    let dir = fx.canon("canon");
    std::fs::write(dir.join("standards/foresight.toml"), "not toml [\n").unwrap();
    std::fs::write(dir.join("standards/UPKEEP.md"), "free text\n").unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);

    for args in [&["."][..], &[".", "--rev", "HEAD"]] {
        let out = lint_in(&fx, &dir, args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stdout)
        );
    }
}

/// Canon once kept a certification ledger in `canon.certified/`. A leftover
/// one is a directory like any other: neither its rows nor their faults are
/// read, in both modes.
#[test]
fn a_leftover_certification_ledger_is_ignored_in_both_modes() {
    let fx = Fixture::new();
    let dir = format_two_adopter(&fx);
    std::fs::create_dir(dir.join("canon.certified")).unwrap();
    std::fs::write(
        dir.join("canon.certified/STD-01.tsv"),
        b"not a header\nsrc/main.rs\tnot-a-blob\t\xff\n",
    )
    .unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopter"]);
    let expected: Vec<(String, String)> = [
        "profile_unknown",
        "deviation_decision_missing",
        "checks_stale",
    ]
    .iter()
    .map(|code| ("adopt".to_owned(), (*code).to_owned()))
    .collect();

    assert_eq!(lint_codes(&fx, &dir, false), expected);
    assert_eq!(lint_codes(&fx, &dir, true), expected);
}

#[test]
fn a_baseline_is_linted_for_a_missing_deviation_a_malformed_line_and_a_duplicate_key() {
    let fx = Fixture::new();
    let dir = format_two_adopter(&fx);
    std::fs::write(
        dir.join("docs/design/history/4_decisions.md"),
        "# Decisions\n\n## Long subjects\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        std::fs::read_to_string(dir.join("canon.toml"))
            .unwrap()
            .replace("[\"go\"]", "[\"rust\"]"),
    )
    .unwrap();
    let clean = "STD-01 §R1\t4294967296\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n";
    std::fs::write(dir.join("canon.baseline"), clean).unwrap();
    let out = lint_in(&fx, &dir, &["."]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stdout));

    let broken = "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t3\tsrc/a.rs\nSTD-02 §R4\t1\tsrc/c.rs\n\
        STD-02 §R4\t1\tsrc/d.rs\nSTD-01 §R1\t0\tsrc/e.rs\nSTD-01 §R1 2 src/f.rs\n";
    std::fs::write(dir.join("canon.baseline"), broken).unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopter"]);
    let adopt = |code: &str| ("adopt".to_owned(), code.to_owned());
    let expected = vec![
        adopt("baseline_duplicate"),
        adopt("baseline_malformed"),
        adopt("baseline_malformed"),
        adopt("baseline_no_deviation"),
    ];

    assert_eq!(lint_codes(&fx, &dir, false), expected);
    assert_eq!(lint_codes(&fx, &dir, true), expected);
}

#[test]
fn a_crlf_baseline_line_is_malformed_as_the_generated_check_reads_it() {
    let fx = Fixture::new();
    let dir = format_two_adopter(&fx);
    std::fs::write(
        dir.join("docs/design/history/4_decisions.md"),
        "# Decisions\n\n## Long subjects\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        std::fs::read_to_string(dir.join("canon.toml"))
            .unwrap()
            .replace("[\"go\"]", "[\"rust\"]"),
    )
    .unwrap();
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t1\tsrc/a.rs\r\n").unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopter"]);
    let adopt = |code: &str| ("adopt".to_owned(), code.to_owned());
    let expected = vec![adopt("baseline_malformed")];

    assert_eq!(lint_codes(&fx, &dir, false), expected);
    assert_eq!(lint_codes(&fx, &dir, true), expected);
}

#[test]
fn a_non_utf8_baseline_is_baseline_malformed_in_both_modes() {
    let fx = Fixture::new();
    let dir = format_two_adopter(&fx);
    std::fs::write(
        dir.join("docs/design/history/4_decisions.md"),
        "# Decisions\n\n## Long subjects\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        std::fs::read_to_string(dir.join("canon.toml"))
            .unwrap()
            .replace("[\"go\"]", "[\"rust\"]"),
    )
    .unwrap();
    let mut baseline = Vec::new();
    baseline.extend_from_slice("STD-01 §R1\t1\tsrc/".as_bytes());
    baseline.push(0xff);
    baseline.extend_from_slice(".rs\n".as_bytes());
    std::fs::write(dir.join("canon.baseline"), baseline).unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopter"]);
    let out = lint_in(&fx, &dir, &["--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let problems = payload["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0]["standard"], "adopt");
    assert_eq!(problems[0]["code"], "baseline_malformed");
    assert!(
        problems[0]["message"]
            .as_str()
            .unwrap()
            .contains("is not valid UTF-8"),
        "{problems:?}"
    );
    let adopt = |code: &str| ("adopt".to_owned(), code.to_owned());
    let expected = vec![adopt("baseline_malformed")];
    assert_eq!(lint_codes(&fx, &dir, false), expected);
    assert_eq!(lint_codes(&fx, &dir, true), expected);
}

/// A format 2 lock whose `[renumbering].until` is `until`, or a format 1 lock
/// carrying the same table when `format` is 1.
fn lock_with_until(format: u32, until: &str) -> String {
    format!(
        "format = {format}\ntool = \"canon 0.0.0\"\n\n\
         [canon]\nurl = \"https://example.invalid/canon\"\nname = \"example\"\n\
         commit = \"0000000000000000000000000000000000000000\"\n\n\
         [forward]\n\n\
         [renumbering]\ndate = \"2027-01-14\"\n\
         map = {{ \"STD-09\" = \"STD-01\" }}\nuntil = {{ {until} }}\n\n\
         [[standard]]\nid = \"STD-01\"\nversion = 5\ntree = \"t1\"\n"
    )
}

/// The `(standard, code)` pairs of a lint, or none when it exits 0.
fn problem_codes(fx: &Fixture, dir: &Path, rev: bool) -> Vec<(String, String)> {
    let args: Vec<&str> = if rev {
        vec!["--rev", "HEAD", "--json"]
    } else {
        vec!["--json"]
    };
    let out = lint_in(fx, dir, &args);
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let codes = payload["problems"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|problem| {
            (
                problem["standard"].as_str().unwrap_or_default().to_owned(),
                problem["code"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    match out.status.code() {
        Some(0) => {
            assert_eq!(
                codes,
                Vec::<(String, String)>::new(),
                "{}",
                text(&out.stderr)
            );
            codes
        }
        Some(1) => codes,
        other => panic!("rev={rev} exit {other:?}: {}", text(&out.stderr)),
    }
}

#[test]
fn a_retired_holders_deviation_does_not_cover_a_reissued_baseline_rule() {
    let adopt = |code: &str| ("adopt".to_owned(), code.to_owned());
    // `missing` is `baseline_no_deviation`. An unversioned deviation still
    // covers the live rule, and is also `deviation_invalid` because a
    // deviation must name a version.
    let cases = [
        ("STD-01@4 §R1", 2, "\"STD-01\" = 4", true, None),
        ("STD-01@2 §R1", 2, "\"STD-01\" = 4", true, None),
        ("STD-01@5 §R1", 2, "\"STD-01\" = 4", false, None),
        (
            "STD-01 §R1",
            2,
            "\"STD-01\" = 4",
            false,
            Some("deviation_invalid"),
        ),
        ("STD-01@3 §R1", 2, "\"STD-08\" = 4", false, None),
        ("STD-01@4 §R1", 1, "\"STD-01\" = 4", false, None),
    ];
    for (rule, format, until, missing, extra) in cases {
        for rev in [false, true] {
            let fx = Fixture::new();
            let dir = format_two_adopter(&fx);
            std::fs::write(
                dir.join("docs/design/history/4_decisions.md"),
                "# Decisions\n\n## Long subjects\n",
            )
            .unwrap();
            let record = std::fs::read_to_string(dir.join("canon.toml"))
                .unwrap()
                .replace("[\"go\"]", "[\"rust\"]")
                .replace("STD-01@3 §R1", rule);
            std::fs::write(dir.join("canon.toml"), record).unwrap();
            std::fs::write(
                dir.join("docs/standards/canon.lock"),
                lock_with_until(format, until),
            )
            .unwrap();
            std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t1\tsrc/a.rs\n").unwrap();
            if rev {
                fx.git(&dir, &["init", "-q"]);
                fx.git(&dir, &["add", "-A"]);
                fx.git(&dir, &["commit", "-q", "-m", "adopter"]);
            }
            let codes = problem_codes(&fx, &dir, rev);
            let baseline = codes
                .iter()
                .any(|(_, code)| code == "baseline_no_deviation");
            assert_eq!(
                baseline, missing,
                "{rule} format {format} rev={rev}: {codes:?}"
            );
            if let Some(code) = extra {
                assert!(codes.contains(&adopt(code)), "{rule} rev={rev}: {codes:?}");
            } else if !missing {
                assert_eq!(codes, Vec::<(String, String)>::new(), "{rule} rev={rev}");
            }
        }
    }
}

#[test]
fn an_oversized_lock_records_no_reissued_until_in_both_modes() {
    let mut oversized_lock = lock_with_until(2, "\"STD-01\" = 4");
    let padding_line = format!("# {}\n", "p".repeat(126));
    while oversized_lock.len() <= 4 * 1024 * 1024 {
        oversized_lock.push_str(&padding_line);
    }
    let cases = [
        ("STD-01 §R1\t1\tsrc/a.rs\n", Vec::new()),
        (
            "STD-01 §R1\t1\tsrc/a.rs\nSTD-02 §R4\t1\tsrc/b.rs\n",
            vec![("adopt".to_owned(), "baseline_no_deviation".to_owned())],
        ),
    ];
    for (baseline, expected) in cases {
        let fx = Fixture::new();
        let dir = format_two_adopter(&fx);
        std::fs::write(
            dir.join("docs/design/history/4_decisions.md"),
            "# Decisions\n\n## Long subjects\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("canon.toml"),
            std::fs::read_to_string(dir.join("canon.toml"))
                .unwrap()
                .replace("[\"go\"]", "[\"rust\"]"),
        )
        .unwrap();
        std::fs::write(dir.join("docs/standards/canon.lock"), &oversized_lock).unwrap();
        std::fs::write(dir.join("canon.baseline"), baseline).unwrap();
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", "adopter"]);
        for rev in [false, true] {
            let args: Vec<&str> = if rev {
                vec!["--rev", "HEAD", "--json"]
            } else {
                vec!["--json"]
            };
            let out = lint_in(&fx, &dir, &args);
            let want_exit = if expected.is_empty() { 0 } else { 1 };
            assert_eq!(
                out.status.code(),
                Some(want_exit),
                "rev={rev} baseline={baseline:?}: {}",
                text(&out.stderr)
            );
            let payload: serde_json::Value =
                serde_json::from_slice(&out.stdout).unwrap_or_else(|err| {
                    panic!(
                        "rev={rev} baseline={baseline:?}: invalid json ({err}); stderr={}",
                        text(&out.stderr)
                    )
                });
            let codes: Vec<(String, String)> = payload["problems"]
                .as_array()
                .unwrap()
                .iter()
                .map(|problem| {
                    (
                        problem["standard"].as_str().unwrap().to_owned(),
                        problem["code"].as_str().unwrap().to_owned(),
                    )
                })
                .collect();
            assert_eq!(codes, expected, "rev={rev} baseline={baseline:?}");
        }
    }
}

#[test]
fn crate_permissions_are_strict_and_scoped_to_format_two() {
    use canon_core::format::config;

    let declaration = |version: &str, facts: &str| {
        format!(
            "[adopt]\n{version}\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-02\"]\n{facts}"
        )
    };
    let valid = "[adopt.facts.crates]\ncore = {}";
    let package = |name: &str| format!("[adopt.facts.crates]\n{name:?} = {{ dev = [{name:?}] }}");
    for name in ["_", "_pkg", "core-2", "café", "δοκιμή"] {
        let record = config::read(&declaration("format = 2", &package(name))).unwrap();
        let facts = record.adopt.unwrap().facts.unwrap();
        assert_eq!(facts.crates[name].dev, [name]);
    }
    for name in ["", "a b", "a\nb", "a/b", "1pkg", "-pkg", "x.y", "*"] {
        let facts = format!("[adopt.facts.crates]\n{name:?} = {{}}");
        let error = config::read(&declaration("format = 2", &facts)).unwrap_err();
        assert_eq!(error.code(), "config_invalid", "{facts}");
        let message = error.message();
        assert!(message.contains(&format!("{name:?}")), "{message}");
        assert!(!message.contains('\n'), "{message}");
        for kind in ["normal", "build", "dev"] {
            let facts = format!("[adopt.facts.crates]\ncore = {{ {kind} = [{name:?}] }}");
            let error = config::read(&declaration("format = 2", &facts)).unwrap_err();
            assert_eq!(error.code(), "config_invalid", "{facts}");
            let message = error.message();
            assert!(message.contains(&format!("{name:?}")), "{message}");
            assert!(message.contains("\"core\""), "{message}");
            assert!(message.contains(kind), "{message}");
            assert!(!message.contains('\n'), "{message}");
        }
    }
    for (version, facts) in [
        ("", valid),
        ("format = 1", valid),
        ("format = 2", "[adopt.facts]"),
        ("format = 2", "facts = [{ core = {} }]"),
        ("format = 2", "[adopt.facts]\ncrates = []"),
        ("format = 2", "[adopt.facts]\ncrates = {}\ntypes = {}"),
        ("format = 2", "[adopt.facts.crates]\ncore = []"),
        ("format = 2", "[adopt.facts.crates.core]\ntest = []"),
        ("format = 2", "[adopt.facts.crates.core]\nbuild = \"store\""),
        ("format = 2", "[adopt.facts.crates.core]\ndev = [1]"),
        (
            "format = 2",
            "[adopt.facts.crates.core]\nnormal = [\"store\", \"store\"]",
        ),
    ] {
        let error = config::read(&declaration(version, facts)).unwrap_err();
        assert_eq!(error.code(), "config_invalid", "{version} {facts}");
    }
    // Each refusal names the rejected input: the repeated target's row, kind
    // list and package, the invalid target's row and kind, and a row that is
    // not a table.
    let error = config::read(&declaration(
        "format = 2",
        "[adopt.facts.crates]\nstore = { dev = [\"core\", \"core\"] }",
    ))
    .unwrap_err();
    assert_eq!(error.code(), "config_invalid");
    let message = error.message();
    assert!(message.contains("\"store\""), "{message}");
    assert!(message.contains("\"core\""), "{message}");
    assert!(message.contains("dev"), "{message}");
    let error = config::read(&declaration(
        "format = 2",
        "[adopt.facts.crates]\nb = { normal = [\"a\", \"bad name\"] }",
    ))
    .unwrap_err();
    assert_eq!(error.code(), "config_invalid");
    let message = error.message();
    assert!(message.contains("\"b\""), "{message}");
    assert!(message.contains("\"bad name\""), "{message}");
    assert!(message.contains("normal"), "{message}");
    let error = config::read(&declaration(
        "format = 2",
        "[adopt.facts.crates]\ncore = []",
    ))
    .unwrap_err();
    assert_eq!(error.code(), "config_invalid");
    assert!(error.message().contains("\"core\""), "{}", error.message());
}

#[test]
fn an_adopter_only_notice_names_the_declaration_and_notes_format_one() {
    // Format 2 adopter-only: names the declaration and count of adopted standards.
    let fx = Fixture::new();
    let dir = format_two_adopter(&fx);
    std::fs::write(
        dir.join("docs/design/history/4_decisions.md"),
        "# Decisions\n\n## Long subjects\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        std::fs::read_to_string(dir.join("canon.toml"))
            .unwrap()
            .replace("[\"go\"]", "[\"rust\"]")
            .replace("[\"STD-01\"]", "[\"STD-01\", \"STD-02\"]")
            + "\n[adopt.facts.crates]\ncli = { normal = [\"core-lib\"], build = [\"helper\"] }\n\
               core-lib = { normal = [\"store\"], dev = [\"store\", \"core-lib\"] }\n\
               store = {}\nhelper = {}\n",
    )
    .unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "clean format 2 adopter"]);
    for args in [&["."][..], &["--rev", "HEAD"]] {
        let out = lint_in(&fx, &dir, args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert_eq!(text(&out.stdout), "", "{args:?}");
        assert_eq!(
            text(&out.stderr),
            ".: no problems in the declaration of 2 adopted standard(s)\n",
            "{args:?}"
        );
    }

    // Format 1 adopter-only (both implicit and explicit format = 1): also notes
    // that decision anchors were not checked.
    for header in ["[adopt]", "[adopt]\nformat = 1"] {
        let fx = Fixture::new();
        let dir = fx.elsewhere("adopter-one");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("canon.toml"),
            format!(
                "{header}\ncanon = \"https://example.invalid/canon\"\n\
                 standards = [\"STD-01\", \"STD-02\", \"STD-03\"]\n"
            ),
        )
        .unwrap();
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", "clean format 1 adopter"]);
        for args in [&["."][..], &["--rev", "HEAD"]] {
            let out = lint_in(&fx, &dir, args);
            assert_eq!(
                out.status.code(),
                Some(0),
                "{args:?}: {}",
                text(&out.stderr)
            );
            assert_eq!(text(&out.stdout), "", "{args:?}");
            assert_eq!(
                text(&out.stderr),
                ".: no problems in the declaration of 3 adopted standard(s) \
                 (format 1: decision anchors were not checked)\n",
                "{args:?}"
            );
        }
    }

    // A repository holding both [canon] and [adopt] keeps the canon notice.
    let (fx, dir) = canon();
    let both = format!(
        "{}\n[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
        std::fs::read_to_string(dir.join("canon.toml")).unwrap()
    );
    std::fs::write(dir.join("canon.toml"), both).unwrap();
    let out = lint_in(&fx, &dir, &["."]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
    assert_eq!(text(&out.stderr), ".: no problems in 1 standard(s)\n");
}
