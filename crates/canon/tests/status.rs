//! `canon status` through the built binary (design §10): one reading of a
//! canon at one commit and of each adopter's clone at its ref, from git
//! objects; an adopter it cannot read is listed with the reason; a pin is
//! current, behind or editorially behind; a changed vendored file or a
//! missing block reads as tampered; and it exits 0 whatever is out of step.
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
    reason = "a test builds a canon and its adopters with files and git, and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::Value;
use std::path::{Path, PathBuf};

use support::{Fixture, text, tree};

/// The format 2 fixture canon, which retired `STD-03` into `STD-01 §R1`
/// and `CP-1`.
const CANON_TWO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../canon-core/tests/fixture/canon-two"
);

/// The adopters the canon declares: three cloned in the clones directory,
/// one not cloned.
const ADOPTERS: &str = r#"
[[canon.adopter]]
name = "kept"
url = "https://example.invalid/kept"
branch = "main"

[[canon.adopter]]
name = "second"
url = "https://example.invalid/second"
branch = "main"

[[canon.adopter]]
name = "absent"
url = "https://example.invalid/absent"

[[canon.adopter]]
name = "plain"
url = "https://example.invalid/plain"
branch = "dev"
"#;

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A canon declaring [`ADOPTERS`], committed, and beside it `clones/`,
/// with `kept` and `second` synced from the canon and committed on `main`,
/// `origin/main` pointing there, and `plain` a repository with no `dev`
/// ref. Returns the canon and the clones directory.
fn canon(fx: &Fixture) -> (PathBuf, PathBuf) {
    let dir = fx.canon("canon");
    let clones = fx.elsewhere("clones");
    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    std::fs::write(dir.join("canon.toml"), format!("{config}{ADOPTERS}")).unwrap();
    fx.git(&dir, &["init", "-q"]);
    commit(fx, &dir, "canon v1");
    for name in ["kept", "second"] {
        let clone = clones.join(name);
        std::fs::create_dir_all(&clone).unwrap();
        std::fs::write(
            clone.join("canon.toml"),
            format!(
                "[adopt]\ncanon = \"{}\"\nstandards = [\"STD-01\"]\n",
                dir.display()
            ),
        )
        .unwrap();
        std::fs::write(clone.join("AGENTS.md"), "# Agents\n").unwrap();
        fx.git(&clone, &["init", "-q", "-b", "main"]);
        let canon = dir.display().to_string();
        let mut cmd = fx.cmd(&["sync", "--canon", &canon]);
        cmd.current_dir(&clone);
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        publish(fx, &clone, "sync");
    }
    let plain = clones.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("README.md"), "plain\n").unwrap();
    fx.git(&plain, &["init", "-q", "-b", "main"]);
    publish(fx, &plain, "plain");
    (dir, clones)
}

/// Commit everything in `dir` and return the commit.
fn commit(fx: &Fixture, dir: &Path, message: &str) -> String {
    fx.git(dir, &["add", "-A"]);
    fx.git(dir, &["commit", "-q", "-m", message]);
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    text(&out.stdout).trim().to_owned()
}

/// Commit everything in the clone `dir` and point `origin/main` at it.
fn publish(fx: &Fixture, dir: &Path, message: &str) {
    commit(fx, dir, message);
    fx.git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
}

/// `canon status <dir> --clones <clones> --json`, which must exit 0.
fn status(fx: &Fixture, dir: &Path, clones: &Path) -> Value {
    let dir = dir.display().to_string();
    let clones = clones.display().to_string();
    let out = fx.run(&["status", &dir, "--clones", &clones, "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The adopter named `name` in a reading.
fn named<'a>(read: &'a Value, name: &str) -> &'a Value {
    read["adopters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|adopter| adopter["name"] == name)
        .unwrap()
}

#[test]
fn status_reads_each_adopter_at_its_ref_and_says_why_one_is_unread() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let before = status(&fx, &dir, &clones);
    // An uncommitted edit in a clone is not its ref, and one in the canon
    // is not its commit, so neither is read.
    std::fs::write(clones.join("kept/docs/standards/canon.lock"), "dirty\n").unwrap();
    let rules = dir.join("standards/STD-01-todo-comments/STD-01.md");
    let text_now = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, text_now.replace("version: 1", "version: 9")).unwrap();

    let read = status(&fx, &dir, &clones);

    assert_eq!(read, before);

    let mut shown = serde_json::to_string_pretty(&read)
        .unwrap()
        .replace(&dir.display().to_string(), "<canon>")
        .replace(&clones.display().to_string(), "<clones>");
    for commit in [
        read["commit"].as_str().unwrap(),
        named(&read, "kept")["commit"].as_str().unwrap(),
        named(&read, "second")["commit"].as_str().unwrap(),
    ] {
        shown = shown.replace(commit, "<commit>");
    }
    for adopter in read["adopters"].as_array().unwrap() {
        if let Some(stamp) = adopter["fetched"].as_str() {
            shown = shown.replace(stamp, "<fetched>");
        }
    }
    goldens().assert("output/status.json", &format!("{shown}\n"));
    let states: Vec<(&str, &str)> = read["adopters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|adopter| {
            (
                adopter["name"].as_str().unwrap(),
                adopter["reason"].as_str().unwrap_or("read"),
            )
        })
        .collect();
    assert_eq!(
        states,
        [
            ("kept", "read"),
            ("second", "read"),
            ("absent", "not_cloned"),
            ("plain", "ref_unavailable"),
        ]
    );
    assert_eq!(named(&read, "kept")["integrity"]["state"], "ok");
    assert_eq!(named(&read, "kept")["pins"][0]["distance"], "current");
}

#[test]
fn a_clone_with_no_declaration_at_its_ref_is_not_adopting() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let plain = clones.join("plain");
    fx.git(&plain, &["update-ref", "refs/remotes/origin/dev", "HEAD"]);

    let read = status(&fx, &dir, &clones);

    assert_eq!(named(&read, "plain")["reason"], "not_adopting");
    assert!(named(&read, "plain")["commit"].is_string());
}

#[test]
fn an_editorial_change_then_a_version_bump_move_the_pin() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let standard = dir.join("standards/STD-01-todo-comments");
    std::fs::write(standard.join("why.md"), "reworded\n").unwrap();
    let reworded = commit(&fx, &dir, "editorial");

    let editorial = status(&fx, &dir, &clones);
    let rules = std::fs::read_to_string(standard.join("STD-01.md")).unwrap();
    std::fs::write(
        standard.join("STD-01.md"),
        rules.replace("version: 1", "version: 2"),
    )
    .unwrap();
    commit(&fx, &dir, "v2");
    let bumped = status(&fx, &dir, &clones);
    let canon = dir.display().to_string();
    let clones = clones.display().to_string();
    let out = fx.run(&[
        "status", &canon, "--rev", &reworded, "--clones", &clones, "--json",
    ]);
    let at: Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(at, editorial);
    let pin = &named(&editorial, "kept")["pins"][0];
    assert_eq!(
        (pin["distance"].as_str(), pin["behind"].as_i64()),
        (Some("editorial"), Some(0))
    );
    let pin = &named(&bumped, "kept")["pins"][0];
    assert_eq!(
        (pin["distance"].as_str(), pin["behind"].as_i64()),
        (Some("behind"), Some(1))
    );
    assert_eq!(pin["current"], 2);
}

#[test]
fn a_changed_vendored_file_or_a_missing_block_reads_as_tampered() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let clone = clones.join("second");
    std::fs::write(clone.join("docs/standards/README.md"), "edited\n").unwrap();
    std::fs::write(clone.join("AGENTS.md"), "# Agents\n").unwrap();
    publish(&fx, &clone, "edit");

    let read = status(&fx, &dir, &clones);

    let edited = named(&read, "second");
    assert_eq!(edited["integrity"]["state"], "tampered");
    assert_eq!(
        edited["integrity"]["paths"],
        serde_json::json!(["AGENTS.md", "docs/standards/README.md"])
    );
    assert_eq!(edited["block"], false);
    assert_eq!(named(&read, "kept")["integrity"]["state"], "ok");
}

#[test]
fn the_table_has_a_row_per_pin_and_the_notice_counts_the_adopters() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let dir = dir.display().to_string();
    let clones = clones.display().to_string();

    let out = fx.run(&["status", &dir, "--clones", &clones]);
    let table = fx.run(&["status", &dir, "--clones", &clones, "--format", "table"]);
    let none = fx.run(&["status", &dir, "--json"]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    goldens().assert("output/status.plain.txt", &stdout);
    goldens().assert("output/status.table.txt", &text(&table.stdout));
    let rows: Vec<&str> = stdout.lines().collect();
    assert_eq!(rows.len(), 4, "{stdout}");
    assert!(
        rows[0].starts_with("kept\tSTD-01\t1\t1\tcurrent\tok\tyes"),
        "{stdout}"
    );
    assert!(
        rows[2].starts_with("absent\t-\t-\t-\tnot_cloned\t-\t-"),
        "{stdout}"
    );
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("lint clean; 2 adopter(s) read, 2 unread; "),
        "{stderr}"
    );
    // Without --clones no adopter is read, and each says why.
    let none: Value = serde_json::from_slice(&none.stdout).unwrap();
    for adopter in none["adopters"].as_array().unwrap() {
        assert_eq!(adopter["reason"], "no_clones", "{adopter}");
        assert!(adopter["clone"].is_null(), "{adopter}");
    }
}

#[test]
fn status_names_the_scripts_that_differ_and_totals_each_adopters_baseline_without_running_any() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let same = status(&fx, &dir, &clones);
    for name in ["kept", "second"] {
        let adopter = named(&same, name);
        assert_eq!(adopter["scripts"], serde_json::json!([]), "{adopter}");
        assert_eq!(adopter["baseline"], serde_json::json!([]), "no baseline");
        assert!(adopter.get("baseline_error").is_none(), "{adopter}");
    }

    // The canon changes one script, adds one and removes none the copy
    // holds; `kept` has a baseline, `second` has none.
    let checks = dir.join("standards/STD-01-todo-comments/checks");
    std::fs::write(
        checks.join("todo-item.sh"),
        "#!/bin/sh\n: > ran-by-status\nexit 0\n",
    )
    .unwrap();
    std::fs::write(checks.join("extra.py"), "print('x')\n").unwrap();
    commit(&fx, &dir, "script changes");
    let kept = clones.join("kept");
    std::fs::write(
        kept.join("docs/standards/STD-01-todo-comments/checks/retired.sh"),
        "#!/bin/sh\nexit 0\n",
    )
    .unwrap();
    std::fs::write(
        kept.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t3\tsrc/b.rs\nSTD-01 §R10\t1\tsrc/a.rs\n\
         STD-01 §R2\t4\tsrc/a.rs\n",
    )
    .unwrap();
    publish(&fx, &kept, "baseline and a script");
    let (canon_before, clones_before) = (tree(&dir), tree(&clones));

    let read = status(&fx, &dir, &clones);

    let scripts = serde_json::json!([
        {"path": "STD-01-todo-comments/checks/extra.py", "change": "added"},
        {"path": "STD-01-todo-comments/checks/retired.sh", "change": "removed"},
        {"path": "STD-01-todo-comments/checks/todo-item.sh", "change": "changed"},
    ]);
    let kept = named(&read, "kept");
    assert_eq!(kept["scripts"], scripts, "{kept}");
    assert_eq!(
        kept["baseline"],
        serde_json::json!([
            {"rule": "STD-01 §R1", "count": 5},
            {"rule": "STD-01 §R2", "count": 4},
            {"rule": "STD-01 §R10", "count": 1},
        ]),
        "{kept}"
    );
    let second = named(&read, "second");
    assert_eq!(
        second["scripts"],
        scripts
            .as_array()
            .map(|all| serde_json::json!([all[0], all[2]]))
            .unwrap()
    );
    assert_eq!(second["baseline"], serde_json::json!([]), "no baseline");
    for adopter in ["absent", "plain"] {
        let unread = named(&read, adopter);
        assert_eq!(unread["scripts"], serde_json::json!([]), "{unread}");
        assert_eq!(unread["baseline"], serde_json::json!([]), "{unread}");
    }
    assert_eq!(
        (tree(&dir), tree(&clones)),
        (canon_before, clones_before),
        "a reading writes nothing"
    );
    assert!(
        !clones.join("kept/ran-by-status").exists() && !dir.join("ran-by-status").exists(),
        "nothing was executed"
    );

    let (dir_arg, clones_arg) = (dir.display().to_string(), clones.display().to_string());
    let out = fx.run(&["status", &dir_arg, "--clones", &clones_arg]);
    let stderr = text(&out.stderr);
    let lines: String = stderr
        .lines()
        .filter(|line| line.contains("adopter kept") || line.contains("adopter second"))
        .map(|line| format!("{line}\n"))
        .collect();
    goldens().assert("output/status-clones.txt", &lines);
}

#[test]
fn a_standard_whose_version_cannot_be_read_is_unreadable() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let rules = dir.join("standards/STD-01-todo-comments/STD-01.md");
    let text_now = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, text_now.replace("version: 1", "version: one")).unwrap();
    commit(&fx, &dir, "broken version");

    let read = status(&fx, &dir, &clones);

    let pin = &named(&read, "kept")["pins"][0];
    assert_eq!(pin["distance"], "unreadable");
    assert!(pin["current"].is_null() && pin["behind"].is_null(), "{pin}");
}

#[test]
fn a_directory_with_no_canon_or_an_unknown_rev_fails() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let canon = dir.display().to_string();
    let clone = clones.join("kept").display().to_string();

    let unknown = fx.run(&["status", &canon, "--rev", "no-such-branch", "--json"]);
    let adopter = fx.run(&["status", &clone, "--json"]);

    assert_eq!(unknown.status.code(), Some(1));
    assert!(text(&unknown.stderr).contains("rev_unknown"), "{unknown:?}");
    assert_eq!(adopter.status.code(), Some(1));
    assert!(
        text(&adopter.stderr).contains("canon_not_found"),
        "{adopter:?}"
    );
}

#[test]
fn one_adopter_that_cannot_be_read_never_fails_the_command() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    // A vendored file past the size cap is the copy's problem: tampered.
    let second = clones.join("second");
    std::fs::write(second.join("docs/standards/huge.md"), vec![b'x'; 5 << 20]).unwrap();
    publish(&fx, &second, "huge");
    // An [adopt] path outside the repository is the adopter's: unreadable.
    let kept = clones.join("kept");
    let config = std::fs::read_to_string(kept.join("canon.toml")).unwrap();
    std::fs::write(
        kept.join("canon.toml"),
        config.replace("[adopt]\n", "[adopt]\npath = \"../outside\"\n"),
    )
    .unwrap();
    publish(&fx, &kept, "outside");

    let read = status(&fx, &dir, &clones);

    let second = named(&read, "second");
    assert_eq!(second["integrity"]["state"], "tampered");
    assert_eq!(
        second["integrity"]["paths"],
        serde_json::json!(["docs/standards/huge.md"])
    );
    assert_eq!(second["pins"][0]["distance"], "current");
    let kept = named(&read, "kept");
    assert_eq!(
        (kept["reason"].as_str(), kept["error"].as_str()),
        (Some("unreadable"), Some("path_outside_root"))
    );
}

#[test]
fn a_name_that_is_not_one_plain_segment_names_no_clone() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        config.replace("name = \"absent\"", "name = \"c:absent\""),
    )
    .unwrap();
    commit(&fx, &dir, "rename");

    let read = status(&fx, &dir, &clones);

    let odd = named(&read, "c:absent");
    assert_eq!(
        (odd["reason"].as_str(), odd["error"].as_str()),
        (Some("unreadable"), Some("adopter_name_invalid"))
    );
    assert!(odd["clone"].is_null());
}

#[test]
fn status_lint_counts_match_rev_lint() {
    let fx = Fixture::new();
    let dir = fx.canon("canon");
    fx.git(&dir, &["init", "-q"]);
    commit(&fx, &dir, "canon v1");
    let canon = dir.display().to_string();

    // A value outside a table is malformed: `lint --rev` fails it.
    let index = dir.join("standards/STD-01-todo-comments/rules.toml");
    let sound = std::fs::read_to_string(&index).unwrap();
    std::fs::write(&index, format!("orphan = \"x\"\n{sound}")).unwrap();
    commit(&fx, &dir, "malformed index");

    let lint = fx.run(&["lint", &canon, "--rev", "HEAD", "--json"]);
    assert_eq!(lint.status.code(), Some(1), "{}", text(&lint.stderr));
    let linted: Value = serde_json::from_slice(&lint.stdout).unwrap();
    assert_eq!(linted["ok"], false);
    let errors = linted["error_count"].as_u64().unwrap();
    assert!(errors > 0, "{linted}");
    assert_eq!(
        linted["problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|problem| problem["severity"] == "error")
            .count() as u64,
        errors,
        "{linted}"
    );
    assert_eq!(linted["problems"][0]["code"], "index_invalid");

    // `status` reads the same commit and reports the same lint.
    let out = fx.run(&["status", &canon, "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let read: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(read["lint"]["ok"], false, "{read}");
    assert_eq!(read["lint"]["error_count"], errors, "{read}");

    // The index put back lints clean in both.
    std::fs::write(&index, sound).unwrap();
    commit(&fx, &dir, "sound index");

    let lint = fx.run(&["lint", &canon, "--rev", "HEAD", "--json"]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
    let linted: Value = serde_json::from_slice(&lint.stdout).unwrap();
    assert_eq!(linted["ok"], true, "{linted}");

    let out = fx.run(&["status", &canon, "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let read: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(read["lint"]["ok"], true, "{read}");
    assert_eq!(read["lint"]["error_count"], 0, "{read}");
}

#[test]
fn a_shallow_canon_reports_a_pin_its_graft_cuts_off_as_unknown() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let head = fx
        .command("git")
        .arg("-C")
        .arg(&dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let first = text(&head.stdout).trim().to_owned();
    // `old` keeps the commit both adopters were synced at; the default
    // branch moves on, and `second` is synced at its tip.
    fx.git(&dir, &["branch", "old", &first]);
    let why = dir.join("standards/STD-01-todo-comments/why.md");
    std::fs::write(&why, "# Why\n\nLater.\n").unwrap();
    let later = commit(&fx, &dir, "later");
    let second = clones.join("second");
    let canon = dir.display().to_string();
    let mut cmd = fx.cmd(&["sync", "--canon", &canon]);
    cmd.current_dir(&second);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    publish(&fx, &second, "sync the later commit");
    // A depth-one clone of every branch holds both commits, each cut off
    // from its history; then its origin advertises only the later tip.
    let shallow = fx.elsewhere("shallow");
    let parent = shallow.parent().unwrap().to_path_buf();
    fx.git(
        &parent,
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            "--no-single-branch",
            &format!("file://{canon}"),
            &shallow.display().to_string(),
        ],
    );
    fx.git(&shallow, &["update-ref", "-d", "refs/remotes/origin/old"]);
    // A full clone with the same remote-tracking refs proves the pin.
    let full = fx.elsewhere("full");
    fx.git(
        &parent,
        &["clone", "-q", &canon, &full.display().to_string()],
    );
    fx.git(&full, &["update-ref", "-d", "refs/remotes/origin/old"]);
    let clones_arg = clones.display().to_string();

    let out = fx.run(&[
        "status",
        &shallow.display().to_string(),
        "--clones",
        &clones_arg,
        "--json",
    ]);
    let read: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let warnings = text(&out.stderr);
    let whole = status(&fx, &full, &clones);

    assert_eq!(out.status.code(), Some(0), "{warnings}");
    let kept = named(&read, "kept");
    assert_eq!(kept["locked_commit"], first.as_str(), "{kept}");
    assert_eq!(kept["published"], Value::Null, "{kept}");
    let second = named(&read, "second");
    assert_eq!(second["locked_commit"], later.as_str(), "{second}");
    assert_eq!(second["published"], true, "{second}");
    assert!(
        !warnings.contains("not reachable from the canon's local origin-tracking refs"),
        "{warnings}"
    );
    assert_eq!(named(&whole, "kept")["published"], true, "{whole}");
    assert_eq!(named(&whole, "second")["published"], true, "{whole}");
}

/// Replace `canon.toml` or the lock in the clone `name` and publish it.
fn republish(fx: &Fixture, clones: &Path, name: &str, file: &str, edit: impl Fn(&str) -> String) {
    let clone = clones.join(name);
    let path = clone.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, edit(&text)).unwrap();
    publish(fx, &clone, "later format");
}

#[test]
fn an_adopter_of_a_later_format_is_unread_by_name_and_nothing_is_written() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let lock = "docs/standards/canon.lock";
    republish(&fx, &clones, "kept", "canon.toml", |text| {
        text.replacen("[adopt]\n", "[adopt]\nformat = 3\nsurprise = true\n", 1)
    });
    republish(&fx, &clones, "second", lock, |text| {
        text.replacen("format = 1", "format = 3", 1)
    });
    let (canon_before, clones_before) = (tree(&dir), tree(&clones));

    let read = status(&fx, &dir, &clones);

    for (name, file, found) in [
        ("kept", "canon.toml", "[adopt] format 3"),
        ("second", "canon.lock", "format 3"),
    ] {
        let adopter = named(&read, name);
        assert_eq!(adopter["state"], "unread", "{adopter}");
        assert_eq!(adopter["reason"], "unreadable", "{adopter}");
        assert_eq!(adopter["error"], "format_unsupported", "{adopter}");
        let detail = adopter["detail"].as_str().unwrap();
        assert!(
            detail.contains(file)
                && detail.contains(found)
                && detail.contains("reads formats 1 and 2"),
            "{detail}"
        );
        assert_eq!(
            adopter["pins"],
            serde_json::json!([]),
            "no pins from other data"
        );
    }
    assert_eq!((tree(&dir), tree(&clones)), (canon_before, clones_before));
}

#[test]
fn a_missing_lock_is_read_from_the_rules_files_and_differs_from_a_later_one() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let clone = clones.join("kept");
    std::fs::remove_file(clone.join("docs/standards/canon.lock")).unwrap();
    publish(&fx, &clone, "no lock");

    let read = status(&fx, &dir, &clones);

    let kept = named(&read, "kept");
    assert_eq!(kept["state"], "read", "{kept}");
    assert_eq!(kept["lock"], false);
    assert!(!kept["pins"].as_array().unwrap().is_empty());
}

#[test]
fn status_refuses_a_file_of_a_later_format_by_name_and_writes_nothing() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    let later = |text: &str| {
        format!("{text}\n[adopt]\nformat = 3\nsurprise = true\ncanon = \"u\"\nstandards = []\n")
    };
    let adopt_only = fx.elsewhere("adopt-only");
    std::fs::create_dir_all(&adopt_only).unwrap();
    std::fs::write(
        adopt_only.join("canon.toml"),
        "[adopt]\nformat = 3\ncanon = \"u\"\nstandards = []\n",
    )
    .unwrap();
    fx.git(&adopt_only, &["init", "-q"]);
    commit(&fx, &adopt_only, "adopt only");
    std::fs::write(dir.join("canon.toml"), later(&config)).unwrap();
    commit(&fx, &dir, "combined, adopt at format 3");

    for target in [&dir, &adopt_only] {
        let before = tree(target);
        let dir_arg = target.display().to_string();
        let clones_arg = clones.display().to_string();
        let out = fx.run(&["status", &dir_arg, "--clones", &clones_arg, "--json"]);

        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "format_unsupported", "{error}");
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains("[adopt] format 3 is not supported")
                && message.contains("reads formats 1 and 2"),
            "{message}"
        );
        assert_eq!(tree(target), before);
    }
}

/// STD-01 R35: a removed flag and removed keys stay accepted for one release,
/// each use naming the key on stderr and changing nothing else.
#[test]
fn a_retired_flag_and_retired_keys_are_accepted_ignored_and_named() {
    use support::CommandDeadline as _;

    let fx = Fixture::new();
    let (dir, _) = canon(&fx);
    let path = dir.to_str().unwrap();
    let destination = fx.elsewhere("report");
    let destination_arg = destination.to_str().unwrap();
    for log_filter in [None, Some("error")] {
        let mut plain_cmd = fx.cmd(&["status", path, "--json"]);
        let mut flagged_cmd = fx.cmd(&["status", path, "--report", destination_arg, "--json"]);
        if let Some(filter) = log_filter {
            plain_cmd.env("CANON_LOG", filter);
            flagged_cmd.env("CANON_LOG", filter);
        }
        let plain = plain_cmd.output_with_deadline().unwrap();
        let flagged = flagged_cmd.output_with_deadline().unwrap();
        assert_eq!(
            plain.status.code(),
            Some(0),
            "log={log_filter:?}: {}",
            text(&plain.stderr)
        );
        assert!(
            !text(&plain.stderr).contains("--report"),
            "log={log_filter:?}: {}",
            text(&plain.stderr)
        );
        assert_eq!(
            flagged.status.code(),
            Some(0),
            "log={log_filter:?}: {}",
            text(&flagged.stderr)
        );
        assert_eq!(
            text(&flagged.stdout),
            text(&plain.stdout),
            "log={log_filter:?}"
        );
        let warned = text(&flagged.stderr);
        let mentions: Vec<&str> = warned
            .lines()
            .filter(|line| line.contains("--report"))
            .collect();
        assert_eq!(mentions.len(), 1, "log={log_filter:?}: {warned}");
        assert!(
            mentions[0].starts_with("warning: ")
                && mentions[0].contains("--report is no longer used")
                && mentions[0].contains("--json"),
            "log={log_filter:?}: {warned}"
        );
        assert!(!destination.exists(), "log={log_filter:?}");
    }

    for log_filter in [None, Some("error")] {
        let mut plain_cmd = fx.cmd(&[
            "status",
            path,
            "--rev",
            "refs/heads/review-missing",
            "--json",
        ]);
        let mut flagged_cmd = fx.cmd(&[
            "status",
            path,
            "--report",
            destination_arg,
            "--rev",
            "refs/heads/review-missing",
            "--json",
        ]);
        if let Some(filter) = log_filter {
            plain_cmd.env("CANON_LOG", filter);
            flagged_cmd.env("CANON_LOG", filter);
        }
        let plain = plain_cmd.output_with_deadline().unwrap();
        let flagged = flagged_cmd.output_with_deadline().unwrap();
        assert_eq!(plain.status.code(), Some(1), "log={log_filter:?}");
        assert_eq!(
            flagged.status.code(),
            plain.status.code(),
            "log={log_filter:?}"
        );
        assert!(text(&plain.stdout).is_empty(), "log={log_filter:?}");
        assert!(text(&flagged.stdout).is_empty(), "log={log_filter:?}");
        let plain_err = text(&plain.stderr);
        let flagged_err = text(&flagged.stderr);
        let plain_json: Value = serde_json::from_str(plain_err.trim()).unwrap();
        assert_eq!(
            plain_json["code"], "rev_unknown",
            "log={log_filter:?}: {plain_err}"
        );
        let mut lines = flagged_err.lines();
        let first = lines.next().unwrap_or_default();
        assert!(
            first.starts_with("warning: ")
                && first.contains("--report is no longer used")
                && first.contains("--json"),
            "log={log_filter:?}: {flagged_err}"
        );
        let rest: Vec<&str> = lines.collect();
        assert_eq!(rest.len(), 1, "log={log_filter:?}: {flagged_err}");
        let flagged_json: Value = serde_json::from_str(rest[0]).unwrap();
        assert_eq!(flagged_json, plain_json, "log={log_filter:?}");
        assert!(!destination.exists(), "log={log_filter:?}");
    }

    let mut clean_payload = None;
    for log_filter in [None, Some("error")] {
        let mut cmd = fx.cmd(&["status", path, "--json"]);
        if let Some(filter) = log_filter {
            cmd.env("CANON_LOG", filter);
        }
        let out = cmd.output_with_deadline().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "clean log={log_filter:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        assert!(
            !stderr.contains("[canon.upkeep]") && !stderr.contains("is no longer used"),
            "clean log={log_filter:?}: {stderr}"
        );
        let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(payload["lint"]["ok"], true, "clean log={log_filter:?}");
        assert_eq!(
            payload["lint"]["error_count"], 0,
            "clean log={log_filter:?}"
        );
        assert_eq!(
            payload["lint"]["warning_count"], 0,
            "clean log={log_filter:?}"
        );
        if let Some(previous) = &clean_payload {
            assert_eq!(&payload, previous, "clean log={log_filter:?}");
        } else {
            clean_payload = Some(payload);
        }
    }
    let clean_payload = clean_payload.unwrap();

    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("{config}\n[canon.upkeep]\nevery = 10\n"),
    )
    .unwrap();
    commit(&fx, &dir, "a table Canon no longer uses");
    for log_filter in [None, Some("error")] {
        for args in [vec!["status", path, "--json"], vec!["status", path]] {
            let mut cmd = fx.cmd(&args);
            if let Some(filter) = log_filter {
                cmd.env("CANON_LOG", filter);
            }
            let out = cmd.output_with_deadline().unwrap();
            assert_eq!(
                out.status.code(),
                Some(0),
                "{args:?} log={log_filter:?}: {}",
                text(&out.stderr)
            );
            let warned = text(&out.stderr);
            let mentions: Vec<&str> = warned
                .lines()
                .filter(|line| line.contains("[canon.upkeep] is no longer used"))
                .collect();
            assert_eq!(mentions.len(), 1, "{args:?} log={log_filter:?}: {warned}");
            assert!(
                mentions[0].starts_with("warning: "),
                "{args:?} log={log_filter:?}: {warned}"
            );
            if args.contains(&"--json") {
                let mut payload: Value = serde_json::from_slice(&out.stdout).unwrap();
                assert_eq!(
                    payload["lint"]["warning_count"], 1,
                    "{args:?} log={log_filter:?}: {payload}"
                );
                assert_ne!(
                    payload["commit"], clean_payload["commit"],
                    "{args:?} log={log_filter:?}"
                );
                payload["commit"] = clean_payload["commit"].clone();
                payload["lint"]["warning_count"] = clean_payload["lint"]["warning_count"].clone();
                assert_eq!(payload, clean_payload, "{args:?} log={log_filter:?}");
            }
        }
    }
    let lint_out = fx.run(&["lint", path]);
    assert_eq!(
        lint_out.status.code(),
        Some(0),
        "{}",
        text(&lint_out.stderr)
    );
    let lint_warned = text(&lint_out.stderr);
    assert!(
        lint_warned.contains("WARN") && lint_warned.contains("[canon.upkeep] is no longer used"),
        "lint: {lint_warned}"
    );
}

#[test]
fn status_reports_an_adopter_whose_locked_commit_is_not_on_the_canons_origin() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    // The canon's origin has the commit both adopters were synced at.
    fx.git(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    // A fix committed in the canon repository and never pushed, which
    // `second` is then synced at.
    let why = dir.join("standards/STD-01-todo-comments/why.md");
    std::fs::write(&why, "# Why\n\nAn unpushed fix.\n").unwrap();
    let local = commit(&fx, &dir, "unpushed fix");
    let second = clones.join("second");
    let canon = dir.display().to_string();
    let mut cmd = fx.cmd(&["sync", "--canon", &canon]);
    cmd.current_dir(&second);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    publish(&fx, &second, "sync the unpushed fix");

    let dir_arg = dir.display().to_string();
    let clones_arg = clones.display().to_string();
    let out = fx.run(&["status", &dir_arg, "--clones", &clones_arg, "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let read: Value = serde_json::from_slice(&out.stdout).unwrap();
    let warnings = text(&out.stderr);

    let kept = named(&read, "kept");
    let second = named(&read, "second");
    assert_ne!(kept["locked_commit"], second["locked_commit"]);
    assert_eq!(second["locked_commit"], local.as_str());
    assert_eq!(kept["published"], true, "{kept}");
    assert_eq!(second["published"], false, "{second}");
    assert_eq!(named(&read, "absent")["published"], Value::Null);
    assert!(
        warnings.contains(&format!(
            "adopter second: canon.lock pins {local}, which is not reachable from the canon's local origin-tracking refs"
        )),
        "{warnings}"
    );
    assert!(!warnings.contains("adopter kept: canon.lock"), "{warnings}");
}

#[test]
fn tag_only_published_pin_is_reported_with_the_branch_audit_scope() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let source = fx.elsewhere("source.git");
    fx.git(
        &dir,
        &["clone", "--bare", "-q", ".", &source.display().to_string()],
    );
    fx.git(
        &dir,
        &["remote", "add", "origin", &source.display().to_string()],
    );
    fx.git(&dir, &["fetch", "-q", "origin"]);
    let why = dir.join("standards/STD-01-todo-comments/why.md");
    std::fs::write(&why, "# Why\n\nA tagged fix.\n").unwrap();
    let tagged = commit(&fx, &dir, "tagged fix");
    fx.git(&dir, &["tag", "-a", "release", "-m", "release"]);
    fx.git(&dir, &["push", "-q", "origin", "refs/tags/release"]);
    fx.git(&dir, &["tag", "-d", "release"]);
    fx.git(&dir, &["fetch", "-q", "--tags", "origin"]);
    let second = clones.join("second");
    let config = second.join("canon.toml");
    let content = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        content.replace(&dir.display().to_string(), &source.display().to_string()),
    )
    .unwrap();
    let canon = dir.display().to_string();
    let mut cmd = fx.cmd(&["sync", "--canon", &canon]);
    cmd.current_dir(&second);
    let synced = cmd.output().unwrap();
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    publish(&fx, &second, "sync tagged fix");

    let out = fx.run(&[
        "status",
        &canon,
        "--clones",
        &clones.display().to_string(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let read: Value = serde_json::from_slice(&out.stdout).unwrap();
    let adopter = named(&read, "second");
    assert_eq!(adopter["locked_commit"], tagged);
    assert_eq!(adopter["published"], false);
    let warning = text(&out.stderr);
    assert!(
        warning.contains("not reachable from the canon's local origin-tracking refs"),
        "{warning}"
    );
    assert!(!warning.contains("land the change"), "{warning}");
}

#[test]
fn a_clone_whose_origin_moved_reads_at_its_last_fetch_and_says_when_that_was() {
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    let kept = clones.join("kept");
    let remote = fx.elsewhere("remote");
    fx.git(
        &clones,
        &[
            "clone",
            "-q",
            &kept.display().to_string(),
            &remote.display().to_string(),
        ],
    );
    fx.git(
        &kept,
        &["remote", "add", "origin", &remote.display().to_string()],
    );
    fx.git(&kept, &["fetch", "-q", "origin"]);
    let fetched = commit_of(&fx, &kept, "refs/remotes/origin/main");
    // The remote moves; the clone has not fetched since.
    std::fs::write(remote.join("moved.txt"), "moved\n").unwrap();
    let moved = commit(&fx, &remote, "the remote moved");
    assert_ne!(moved, fetched);

    let before = status(&fx, &dir, &clones);

    let kept_before = named(&before, "kept");
    assert_eq!(kept_before["ref"], "origin/main", "{kept_before}");
    assert_eq!(kept_before["commit"], fetched.as_str(), "{kept_before}");
    assert_eq!(
        kept_before["pins"][0]["distance"], "current",
        "{kept_before}"
    );
    let stamp = kept_before["fetched"].as_str().expect("fetched is a time");
    assert!(
        stamp.len() == 20 && stamp.ends_with('Z') && stamp.as_bytes()[10] == b'T',
        "{kept_before}"
    );
    let canon_arg = dir.display().to_string();
    let clones_arg = clones.display().to_string();
    let human = fx.run(&["status", &canon_arg, "--clones", &clones_arg]);
    assert!(
        text(&human.stderr).contains("as of their clones' last fetch"),
        "{}",
        text(&human.stderr)
    );
    // `status` fetched nothing: the remote's new commit is still unknown to the clone.
    assert_eq!(commit_of(&fx, &kept, "refs/remotes/origin/main"), fetched);

    fx.git(&kept, &["fetch", "-q", "origin"]);
    let after = status(&fx, &dir, &clones);

    let kept_after = named(&after, "kept");
    assert_eq!(kept_after["commit"], moved.as_str(), "{kept_after}");
    assert!(kept_after["fetched"].is_string(), "{kept_after}");
}

/// The commit `rev` names in `dir`.
fn commit_of(fx: &Fixture, dir: &Path, rev: &str) -> String {
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", rev])
        .output()
        .unwrap();
    text(&out.stdout).trim().to_owned()
}

/// Run git in `dir` with the committer date `date`, which dates a commit it
/// makes and each reflog entry it writes, and require exit 0.
fn git_at(fx: &Fixture, dir: &Path, date: &str, args: &[&str]) {
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_DATE", date)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// The remote-tracking refs of the clone `dir`, loose and packed, as one
/// comparable value.
fn tracking(dir: &Path) -> String {
    format!(
        "{:?}{:?}",
        tree(&dir.join(".git/refs/remotes")),
        std::fs::read(dir.join(".git/packed-refs")).ok()
    )
}

#[test]
fn fetched_is_when_the_ref_was_updated_not_when_its_commit_was_made() {
    const COMMITTED: &str = "2020-01-01T00:00:00Z";
    const FETCHED: &str = "2021-01-01T00:00:00Z";
    const MOVED: &str = "2022-01-01T00:00:00Z";
    const LATER: &str = "2023-01-01T00:00:00Z";
    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    // `second` follows `origin/HEAD`.
    let declared = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    let declared = declared.replace(
        "url = \"https://example.invalid/second\"\nbranch = \"main\"\n",
        "url = \"https://example.invalid/second\"\n",
    );
    std::fs::write(dir.join("canon.toml"), declared).unwrap();
    commit(&fx, &dir, "second follows origin/HEAD");

    let kept = clones.join("kept");
    let remote = fx.elsewhere("remote");
    fx.git(
        &clones,
        &[
            "clone",
            "-q",
            &kept.display().to_string(),
            &remote.display().to_string(),
        ],
    );
    fx.git(
        &kept,
        &["remote", "add", "origin", &remote.display().to_string()],
    );
    // The remote's tip was committed long before the clone fetched it.
    git_at(
        &fx,
        &remote,
        COMMITTED,
        &["commit", "-q", "--amend", "--no-edit"],
    );
    git_at(&fx, &kept, FETCHED, &["fetch", "-q", "origin"]);
    let tip = commit_of(&fx, &kept, "refs/remotes/origin/main");
    assert_eq!(tip, commit_of(&fx, &remote, "HEAD"));
    let date = fx
        .command("git")
        .arg("-C")
        .arg(&kept)
        .args(["log", "-1", "--format=%cI", &tip])
        .output()
        .unwrap();
    // Older Git writes UTC as `+00:00`, newer Git as `Z`.
    let date = text(&date.stdout).trim().replace("+00:00", "Z");
    assert_eq!(date, "2020-01-01T00:00:00Z");

    let before = tracking(&kept);
    let read = status(&fx, &dir, &clones);
    let adopter = named(&read, "kept");
    assert_eq!(adopter["commit"], tip.as_str(), "{adopter}");
    assert_eq!(adopter["fetched"], FETCHED, "{adopter}");
    // Reading moves no remote-tracking ref and writes no reflog entry.
    assert_eq!(tracking(&kept), before);

    // A fetch that finds nothing new writes no entry: the time stays.
    git_at(&fx, &kept, LATER, &["fetch", "-q", "origin"]);
    let read = status(&fx, &dir, &clones);
    assert_eq!(named(&read, "kept")["fetched"], FETCHED);

    // A fetch that moves the ref advances it to that fetch, for the new commit.
    std::fs::write(remote.join("moved.txt"), "moved\n").unwrap();
    fx.git(&remote, &["add", "-A"]);
    git_at(&fx, &remote, COMMITTED, &["commit", "-q", "-m", "moved"]);
    git_at(&fx, &kept, MOVED, &["fetch", "-q", "origin"]);
    let moved = commit_of(&fx, &kept, "refs/remotes/origin/main");
    assert_ne!(moved, tip);
    let read = status(&fx, &dir, &clones);
    let adopter = named(&read, "kept");
    assert_eq!(adopter["commit"], moved.as_str(), "{adopter}");
    assert_eq!(adopter["fetched"], MOVED, "{adopter}");

    // `origin/HEAD` is followed to the branch it names.
    let second = clones.join("second");
    git_at(
        &fx,
        &second,
        COMMITTED,
        &["commit", "-q", "--amend", "--no-edit"],
    );
    git_at(
        &fx,
        &second,
        FETCHED,
        &[
            "update-ref",
            "-m",
            "fetch",
            "refs/remotes/origin/main",
            "HEAD",
        ],
    );
    fx.git(
        &second,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let head = commit_of(&fx, &second, "HEAD");
    let read = status(&fx, &dir, &clones);
    let adopter = named(&read, "second");
    assert_eq!(adopter["ref"], "origin/HEAD", "{adopter}");
    assert_eq!(adopter["commit"], head.as_str(), "{adopter}");
    assert_eq!(adopter["fetched"], FETCHED, "{adopter}");

    // A ref with no reflog entry is read, and its time is unknown.
    std::fs::remove_file(second.join(".git/logs/refs/remotes/origin/main")).unwrap();
    let read = status(&fx, &dir, &clones);
    let adopter = named(&read, "second");
    assert_eq!(adopter["commit"], head.as_str(), "{adopter}");
    assert!(adopter["fetched"].is_null(), "{adopter}");

    // An entry that set the ref to another commit is no time for this one.
    git_at(
        &fx,
        &second,
        LATER,
        &[
            "update-ref",
            "-m",
            "fetch",
            "refs/remotes/origin/main",
            "HEAD",
        ],
    );
    std::fs::write(second.join("extra.txt"), "extra\n").unwrap();
    let newer = commit(&fx, &second, "newer");
    std::fs::write(
        second.join(".git/refs/remotes/origin/main"),
        format!("{newer}\n"),
    )
    .unwrap();
    let read = status(&fx, &dir, &clones);
    let adopter = named(&read, "second");
    assert_eq!(adopter["commit"], newer.as_str(), "{adopter}");
    assert!(adopter["fetched"].is_null(), "{adopter}");
}

/// The `citation_forwarded` messages in `adopter`'s findings.
fn forwarded(adopter: &Value) -> Vec<String> {
    adopter["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|problem| problem["code"] == "citation_forwarded")
        .map(|problem| problem["message"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn status_notes_a_citation_of_a_retired_rule_outside_the_vendored_copy() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("canon");
    support::copy_dir(Path::new(CANON_TWO), &dir);
    fx.git(&dir, &["init", "-q"]);
    commit(&fx, &dir, "canon");
    let clones = fx.elsewhere("clones");
    let adopter = clones.join("example-app");
    std::fs::create_dir_all(adopter.join("docs/standards/STD-01-commit-messages")).unwrap();
    std::fs::write(
        adopter.join("canon.toml"),
        format!(
            "[adopt]\nformat = 2\ncanon = \"{}\"\nstandards = [\"STD-01\"]\n",
            dir.display()
        ),
    )
    .unwrap();
    std::fs::write(adopter.join("README.md"), "No citation here.\n").unwrap();
    // The retired id is cited only inside the vendored copy.
    std::fs::write(
        adopter.join("docs/standards/STD-01-commit-messages/STD-01.md"),
        "Once STD-03 §R1 said so.\n",
    )
    .unwrap();
    fx.git(&adopter, &["init", "-q"]);
    publish(&fx, &adopter, "adopt");
    let clean = status(&fx, &dir, &clones);
    let clean_adopter = named(&clean, "example-app");
    let findings = forwarded(clean_adopter);
    assert!(findings.is_empty(), "{findings:?}");
    assert!(
        clean_adopter["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|finding| finding["code"] != "citation_scan_incomplete")
    );

    std::fs::create_dir_all(adopter.join("docs")).unwrap();
    std::fs::write(
        adopter.join("docs/guide.md"),
        "Follow STD-03 §R1 and STD-01 §R1 here.\n",
    )
    .unwrap();
    publish(&fx, &adopter, "cite");
    let read = status(&fx, &dir, &clones);
    assert_eq!(
        forwarded(named(&read, "example-app")),
        ["docs/guide.md: STD-03 §R1 is retired; it ends in STD-01 §R1"]
    );

    // Each accepted spelling is the only citation in its own tracked file.
    // `§` on the next line, and a nonbreaking space before `§`, are citations
    // the line-based section-sign search used to drop.
    std::fs::write(adopter.join("docs/plain.md"), "STD-03 R1\n").unwrap();
    std::fs::write(adopter.join("docs/wrapped.md"), "STD-03\n§R1\n").unwrap();
    std::fs::write(adopter.join("docs/nbsp.md"), "STD-03\u{00a0}§R1\n").unwrap();
    publish(&fx, &adopter, "spellings");
    let read = status(&fx, &dir, &clones);
    let mut notes = forwarded(named(&read, "example-app"));
    notes.sort();
    assert_eq!(
        notes,
        [
            "docs/guide.md: STD-03 §R1 is retired; it ends in STD-01 §R1",
            "docs/nbsp.md: STD-03 §R1 is retired; it ends in STD-01 §R1",
            "docs/plain.md: STD-03 §R1 is retired; it ends in STD-01 §R1",
            "docs/wrapped.md: STD-03 §R1 is retired; it ends in STD-01 §R1",
        ]
    );
}

#[test]
fn status_reports_incomplete_citation_scan_for_missing_promised_blob() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("canon");
    support::copy_dir(Path::new(CANON_TWO), &dir);
    fx.git(&dir, &["init", "-q"]);
    commit(&fx, &dir, "canon");
    let source = fx.elsewhere("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("canon.toml"),
        format!(
            "[adopt]\nformat = 2\ncanon = \"{}\"\nstandards = [\"STD-01\"]\n",
            dir.display()
        ),
    )
    .unwrap();
    std::fs::write(source.join("guide.md"), "Follow STD-03 §R1.\n").unwrap();
    std::fs::write(source.join("available.md"), "Also follow STD-03 §R1.\n").unwrap();
    fx.git(&source, &["init", "-q", "-b", "main"]);
    commit(&fx, &source, "adopt and cite");
    fx.git(&source, &["config", "uploadpack.allowFilter", "true"]);
    let clones = fx.elsewhere("clones");
    std::fs::create_dir_all(&clones).unwrap();
    let adopter = clones.join("example-app");
    fx.git(
        &clones,
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "--no-checkout",
            &format!("file://{}", source.display()),
            &adopter.display().to_string(),
        ],
    );
    // Hydrate the adoption record and one citation, then take the promisor offline.
    fx.git(&adopter, &["cat-file", "-p", "HEAD:canon.toml"]);
    fx.git(&adopter, &["cat-file", "-p", "HEAD:available.md"]);
    fx.git(
        &adopter,
        &[
            "remote",
            "set-url",
            "origin",
            "/nonexistent/canon-test-remote",
        ],
    );
    let missing = fx
        .command("git")
        .arg("-C")
        .arg(&adopter)
        .args(["cat-file", "-e", "HEAD:guide.md"])
        .env("GIT_NO_LAZY_FETCH", "1")
        .output()
        .unwrap();
    assert!(!missing.status.success());
    let out = fx.run(&[
        "status",
        &dir.display().to_string(),
        "--clones",
        &clones.display().to_string(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let read: Value = serde_json::from_slice(&out.stdout).unwrap();
    let adopter = named(&read, "example-app");
    assert_eq!(adopter["state"], "read", "{adopter}");
    assert!(
        adopter["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["code"] == "citation_scan_incomplete"),
        "{adopter}"
    );
    assert!(text(&out.stderr).contains("citation scan"));
    assert_eq!(
        forwarded(adopter),
        ["available.md: STD-03 §R1 is retired; it ends in STD-01 §R1"]
    );
    let still_missing = fx
        .command("git")
        .arg("-C")
        .arg(clones.join("example-app"))
        .args(["cat-file", "-e", "HEAD:guide.md"])
        .env("GIT_NO_LAZY_FETCH", "1")
        .output()
        .unwrap();
    assert!(!still_missing.status.success());
}

#[test]
fn status_resolves_reissued_standard_versions_by_until() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("canon");
    support::copy_dir(Path::new(CANON_TWO), &dir);
    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    let updated = config.replace(
        "retired = [{ id = \"STD-03\", into = \"STD-01\", rules = { R1 = [\"STD-01 §R1\"], R2 = [\"CP-1\"] } }]",
        "retired = [{ id = \"STD-03\", into = \"STD-01\", until = 4, rules = { R1 = [\"STD-01 §R1\"], R2 = [] } }]\n\n\
         [canon.renumbering]\ndate = \"2027-01-14\"\nmap = { \"STD-04\" = \"STD-03\" }",
    );
    std::fs::write(dir.join("canon.toml"), updated).unwrap();
    let std03 = dir.join("standards/STD-03-reissued");
    std::fs::create_dir_all(&std03).unwrap();
    std::fs::write(
        std03.join("STD-03.md"),
        "---\nid: STD-03-reissued\ntitle: Reissued standard\nsummary: \"Reissued after renumbering.\"\n\
         tags: [standard]\nversion: 5\nstatus: active\nconcern: \"Does reissued STD-03 hold?\"\n\
         created_date: 2027-01-14\nupdated_date: 2027-01-14\nlast_validated: 2027-01-14\n\
         binds:\n  tags: [git]\n  globs: []\n---\n\n# Reissued\n\n## Rules\n\n### Core\n\n\
         - **R1.** First reissued rule MUST hold.\n\
         - **R2.** Second reissued rule MUST hold.\n\n## Applies to\n\n`universal`.\n",
    )
    .unwrap();
    let live_rules = "[R1]\nstate = \"live\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\norigin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [R2]\nstate = \"live\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\norigin = \"unrecorded\"\ncheck = \"review\"\n";
    std::fs::write(std03.join("rules.toml"), live_rules).unwrap();
    fx.git(&dir, &["init", "-q"]);
    commit(&fx, &dir, "canon reissued live");

    let clones = fx.elsewhere("clones");
    let adopter = clones.join("example-app");
    std::fs::create_dir_all(adopter.join("docs")).unwrap();
    std::fs::write(
        adopter.join("canon.toml"),
        format!(
            "[adopt]\nformat = 2\ncanon = \"{}\"\nstandards = [\"STD-01\", \"STD-03\"]\n\n\
             [[adopt.deviation]]\nrule = \"STD-03@2 §R1\"\ndecision = \"docs/d.md#a\"\n\n\
             [[adopt.deviation]]\nrule = \"STD-03@4 §R2\"\ndecision = \"docs/d.md#b\"\n\n\
             [[adopt.deviation]]\nrule = \"STD-03@5 §R1\"\ndecision = \"docs/d.md#c\"\n",
            dir.display()
        ),
    )
    .unwrap();
    std::fs::write(
        adopter.join("docs/guide.md"),
        "Cites STD-03@2 §R1, STD-03@4 §R2, STD-03@5 §R1 and STD-03 §R1.\n",
    )
    .unwrap();
    fx.git(&adopter, &["init", "-q"]);
    publish(&fx, &adopter, "adopt and cite");

    let deviation_findings = |read: &Value| -> Vec<(String, String)> {
        named(read, "example-app")["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|problem| {
                problem["code"]
                    .as_str()
                    .is_some_and(|code| code.starts_with("deviation_"))
            })
            .map(|problem| {
                (
                    problem["code"].as_str().unwrap().to_owned(),
                    problem["message"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };

    // When reissued STD-03 R1 and R2 are live:
    let read = status(&fx, &dir, &clones);
    assert_eq!(
        forwarded(named(&read, "example-app")),
        [
            "docs/guide.md: STD-03@4 §R1 is retired; it ends in STD-01 §R1",
            "docs/guide.md: STD-03@4 §R2 is retired; nothing took it over",
        ]
    );
    let devs = deviation_findings(&read);
    assert_eq!(devs.len(), 2, "{devs:?}");
    assert_eq!(devs[0].0, "deviation_forwarded");
    assert!(devs[0].1.contains("STD-03@2 §R1"), "{}", devs[0].1);
    assert!(devs[0].1.contains("STD-01 §R1"), "{}", devs[0].1);
    assert_eq!(devs[1].0, "deviation_lapsed");
    assert!(devs[1].1.contains("STD-03@4 §R2"), "{}", devs[1].1);

    // When reissued STD-03 retires R1 -> STD-01 §R4 and R2 -> STD-01 §R3:
    let retired_rules = "[R1]\nstate = \"retired\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\n\
        retired = { version = 6, date = \"2027-01-20\" }\n\
        moved_to = [\"STD-01 §R4\"]\norigin = \"unrecorded\"\ncheck = \"review\"\n\n\
        [R2]\nstate = \"retired\"\ncluster = \"Core\"\n\
        added = { version = 5, date = \"2027-01-14\" }\n\
        retired = { version = 6, date = \"2027-01-20\" }\n\
        moved_to = [\"STD-01 §R3\"]\norigin = \"unrecorded\"\ncheck = \"review\"\n";
    std::fs::write(std03.join("rules.toml"), retired_rules).unwrap();
    commit(&fx, &dir, "canon reissued retired");

    let read = status(&fx, &dir, &clones);
    assert_eq!(
        forwarded(named(&read, "example-app")),
        [
            "docs/guide.md: STD-03@4 §R1 is retired; it ends in STD-01 §R1",
            "docs/guide.md: STD-03@4 §R2 is retired; nothing took it over",
            "docs/guide.md: STD-03 §R1 is retired; it ends in STD-01 §R4",
            "docs/guide.md: STD-03 §R1 is retired; it ends in STD-01 §R4",
        ]
    );
    let devs = deviation_findings(&read);
    assert_eq!(devs.len(), 3, "{devs:?}");
    assert_eq!(devs[0].0, "deviation_forwarded");
    assert!(devs[0].1.contains("STD-03@2 §R1"), "{}", devs[0].1);
    assert!(devs[0].1.contains("STD-01 §R1"), "{}", devs[0].1);
    assert_eq!(devs[1].0, "deviation_lapsed");
    assert!(devs[1].1.contains("STD-03@4 §R2"), "{}", devs[1].1);
    assert_eq!(devs[2].0, "deviation_forwarded");
    assert!(devs[2].1.contains("STD-03@5 §R1"), "{}", devs[2].1);
    assert!(devs[2].1.contains("STD-01 §R4"), "{}", devs[2].1);
}

fn adopter_names(read: &Value) -> Vec<&str> {
    read["adopters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|adopter| adopter["name"].as_str().unwrap())
        .collect()
}

#[test]
fn adopter_filter_reads_only_matching_declared_adopters() {
    use support::CommandDeadline as _;
    use support::mcp::Session;

    let fx = Fixture::new();
    let (dir, clones) = canon(&fx);
    // Give `second` an unsupported format so reading it would emit a warning
    // and report `format_unsupported`.
    republish(&fx, &clones, "second", "canon.toml", |text| {
        text.replacen("[adopt]\n", "[adopt]\nformat = 3\n", 1)
    });
    let canon_arg = dir.display().to_string();
    let clones_arg = clones.display().to_string();

    // Single adopter: only `kept` is read, `second` is skipped silently.
    let single = fx
        .cmd(&[
            "status",
            &canon_arg,
            "--clones",
            &clones_arg,
            "--adopter",
            "kept",
            "--json",
        ])
        .output_with_deadline()
        .unwrap();
    assert_eq!(single.status.code(), Some(0), "{}", text(&single.stderr));
    let single_json: Value = serde_json::from_slice(&single.stdout).unwrap();
    assert_eq!(adopter_names(&single_json), ["kept"]);
    assert_eq!(named(&single_json, "kept")["state"], "read");
    let single_err = text(&single.stderr);
    assert!(
        single_err.contains("1 adopter(s) read, 0 unread"),
        "{single_err}"
    );
    assert!(!single_err.contains("adopter second"), "{single_err}");
    assert!(!single_err.contains("format_unsupported"), "{single_err}");

    // Repeatable in reverse flag order with a duplicate: declaration order,
    // deduplicated.
    let multi = fx
        .cmd(&[
            "status",
            &canon_arg,
            "--clones",
            &clones_arg,
            "--adopter",
            "plain",
            "--adopter",
            "kept",
            "--adopter",
            "kept",
            "--json",
        ])
        .output_with_deadline()
        .unwrap();
    assert_eq!(multi.status.code(), Some(0), "{}", text(&multi.stderr));
    let multi_json: Value = serde_json::from_slice(&multi.stdout).unwrap();
    assert_eq!(adopter_names(&multi_json), ["kept", "plain"]);
    assert_eq!(named(&multi_json, "kept")["state"], "read");
    assert_eq!(named(&multi_json, "plain")["reason"], "ref_unavailable");

    // Unknown name alone: exits 0 with an empty adopters list.
    let unknown = fx
        .cmd(&[
            "status",
            &canon_arg,
            "--clones",
            &clones_arg,
            "--adopter",
            "no-such-adopter",
            "--json",
        ])
        .output_with_deadline()
        .unwrap();
    assert_eq!(unknown.status.code(), Some(0), "{}", text(&unknown.stderr));
    let unknown_json: Value = serde_json::from_slice(&unknown.stdout).unwrap();
    assert!(adopter_names(&unknown_json).is_empty(), "{unknown_json}");
    assert!(
        text(&unknown.stderr).contains("0 adopter(s) read, 0 unread"),
        "{}",
        text(&unknown.stderr)
    );

    // Mixed known and unknown names: only the declared match is returned.
    let mixed = fx
        .cmd(&[
            "status",
            &canon_arg,
            "--clones",
            &clones_arg,
            "--adopter",
            "kept",
            "--adopter",
            "no-such-adopter",
            "--json",
        ])
        .output_with_deadline()
        .unwrap();
    assert_eq!(mixed.status.code(), Some(0), "{}", text(&mixed.stderr));
    let mixed_json: Value = serde_json::from_slice(&mixed.stdout).unwrap();
    assert_eq!(adopter_names(&mixed_json), ["kept"]);

    // Without `--clones`, filtering still limits the declared adopters listed.
    let no_clones = fx
        .cmd(&["status", &canon_arg, "--adopter", "kept", "--json"])
        .output_with_deadline()
        .unwrap();
    assert_eq!(
        no_clones.status.code(),
        Some(0),
        "{}",
        text(&no_clones.stderr)
    );
    let no_clones_json: Value = serde_json::from_slice(&no_clones.stdout).unwrap();
    assert_eq!(adopter_names(&no_clones_json), ["kept"]);
    assert_eq!(named(&no_clones_json, "kept")["reason"], "no_clones");

    // MCP `status` tool accepts the matching `adopters` array parameter.
    let mut session = Session::start(&fx);
    let reply = session.call(
        "status",
        &serde_json::json!({
            "dir": canon_arg,
            "clones": clones_arg,
            "adopters": ["plain", "kept"],
        }),
    );
    session.close();
    assert_eq!(reply["isError"], false, "{reply}");
    assert_eq!(
        adopter_names(&reply["structuredContent"]),
        ["kept", "plain"]
    );
}
