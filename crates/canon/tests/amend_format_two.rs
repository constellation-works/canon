//! The operations `canon amend` adds for a format 2 canon, through the
//! built binary, on a copy of the format 2 fixture canon committed in a
//! repository of its own: `convert`, `place`, `transfer`, `split`,
//! `subgroup`, `status`, `principle`, a standard's own principles,
//! `retire-standard` and the one `renumber`, with `resolve --as-of`.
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

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{CommandDeadline, Fixture, copy_dir, text, tree};

/// The format 2 fixture canon.
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../canon-core/tests/fixture/canon-two"
);

/// A format 1 standard whose *Applies to* gives one cluster to Rust.
const WITH_PROFILE: &str = "\
---
id: STD-05-error-handling
title: Error handling — how a failure is reported
summary: \"How a failure is reported in a repository of the example canon.\"
tags: [standard, code]
version: 1
created_date: 2026-04-01
updated_date: 2026-04-01
last_validated: 2026-04-01
related: []
---

# Error handling

This standard is a directory. This file holds the binding text.

## Rules

### Reporting

- **R1.** A failure MUST say what was being done.
- **R2.** A failure SHOULD say what to do next.

### Rust profile

- **R3.** A Rust library MUST return a typed error, never a string.

## Applies to

- `universal`: every rule but those a profile below names.
- `rs`: the rules in the `Rust profile` cluster.

## Deviations

An adopting repository records a decision, citing `STD-05@<version> §Rn`.
";

/// The same standard with no profile wording.
const UNIVERSAL: &str = "\
## Applies to

`universal`.
";

/// The concern a converted standard is given.
const CONCERN: &str = "Can a caller act on the failure?";

/// A format 2 canon on disk, committed, and the fixture around it.
struct Canon {
    fx: Fixture,
    dir: PathBuf,
}

impl Canon {
    /// The fixture canon, changed by `prepare` before its first commit.
    fn new(prepare: impl FnOnce(&Path)) -> Self {
        let fx = Fixture::new();
        let dir = fx.elsewhere("canon");
        copy_dir(Path::new(FIXTURE), &dir);
        prepare(&dir);
        fx.git(&dir, &["init", "-q"]);
        fx.serve("https://example.invalid/canon", &dir);
        let canon = Self { fx, dir };
        canon.commit();
        canon
    }

    fn commit(&self) {
        self.fx.git(&self.dir, &["add", "-A"]);
        self.fx.git(&self.dir, &["commit", "-qm", "canon"]);
    }

    fn run(&self, args: &[&str]) -> Output {
        self.fx.cmd(args).current_dir(&self.dir).output().unwrap()
    }

    fn amend_raw(&self, change: &Value) -> Output {
        let input = self.fx.elsewhere("change.json");
        std::fs::write(&input, change.to_string()).unwrap();
        self.run(&["amend", "--input", input.to_str().unwrap(), "--json"])
    }

    /// `amend` with `change`; it must succeed and leave a canon that lints.
    fn amend(&self, change: &Value) -> Value {
        let out = self.amend_raw(change);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{change}: {}",
            text(&out.stderr)
        );
        let lint = self.run(&["lint", "--json"]);
        let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
        let errors: Vec<&Value> = report["problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|problem| problem["severity"] == "error")
            .collect();
        assert!(errors.is_empty(), "{change} left lint errors: {errors:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// `change` refused with `code`, writing nothing; returns the error.
    fn refused(&self, code: &str, change: &Value) -> Value {
        let before = tree(&self.dir);
        let out = self.amend_raw(change);
        assert_ne!(out.status.code(), Some(0), "{change} was not refused");
        let error: Value = serde_json::from_slice(&out.stderr)
            .unwrap_or_else(|_| panic!("{change}: {}", text(&out.stderr)));
        assert_eq!(error["code"], code, "{change}: {error}");
        assert!(tree(&self.dir) == before, "{change}: a refusal wrote");
        error
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.dir.join("standards").join(file))
            .unwrap_or_else(|_| panic!("{file} is missing"))
    }

    fn has(&self, file: &str) -> bool {
        self.dir.join("standards").join(file).exists()
    }
}

/// The files a format 1 standard holds beside its rules file.
fn format_one(rules: &[u32]) -> Vec<(&'static str, String)> {
    let mut why = String::from("# Why: Error handling\n\n");
    let mut checks = String::from("# Checks: Error handling\n\n| Rule | Gate |\n|---|---|\n");
    let mut index = Vec::new();
    for number in rules {
        why.push_str(&format!(
            "- **R{number}.** The reader of R{number} needs it.\n"
        ));
        checks.push_str(&format!("| R{number} | review-only |\n"));
        let cluster = if *number == 3 {
            "Rust profile"
        } else {
            "Reporting"
        };
        index.push(format!(
            "[R{number}]\nstate = \"live\"\ncluster = \"{cluster}\"\nadded = {{ version = 1, date = \"2026-04-01\" }}\norigin = \"direction\"\ncheck = \"review\"\n"
        ));
    }
    vec![
        ("why.md", why),
        ("checks.md", checks),
        (
            "exemplars.md",
            "# Exemplars: Error handling\n\nNone yet.\n".to_owned(),
        ),
        (
            "CHANGELOG.md",
            "# Changelog: Error handling\n\n- v1 (2026-04-01): initial.\n".to_owned(),
        ),
        ("rules.toml", index.join("\n")),
    ]
}

/// Write the format 1 standard `STD-05` with `main` into the canon at `dir`.
fn add_format_one(dir: &Path, main: &str, rules: &[u32]) {
    let standard = dir.join("standards/STD-05-error-handling");
    std::fs::create_dir_all(&standard).unwrap();
    std::fs::write(standard.join("STD-05.md"), main).unwrap();
    for (name, content) in format_one(rules) {
        std::fs::write(standard.join(name), content).unwrap();
    }
}

fn edit(file: &Path, from: &str, to: &str) {
    let before = std::fs::read_to_string(file).unwrap();
    assert!(before.contains(from), "{file:?} lacks {from:?}");
    std::fs::write(file, before.replacen(from, to, 1)).unwrap();
}

fn convert() -> Value {
    json!({"op": "convert", "standard": "STD-05", "expect_version": 1,
        "concern": CONCERN, "changelog": "converted to format 2."})
}

#[test]
fn convert_splits_a_standard_along_its_applies_to_and_changes_no_rule() {
    let canon = Canon::new(|dir| {
        add_format_one(dir, WITH_PROFILE, &[1, 2, 3]);
    });
    let out = canon.amend(&convert());
    assert_eq!(out["from_version"], 1);
    assert_eq!(out["to_version"], 2);
    assert_eq!(out["rules"], json!(["R3"]));
    let main = canon.read("STD-05-error-handling/STD-05.md");
    assert!(
        main.contains(
            "version: 2\nstatus: active\nconcern: \"Can a caller act on the failure?\"\n"
        )
    );
    assert!(main.contains("- **R1.** A failure MUST say what was being done."));
    assert!(main.contains("- **R2.** A failure SHOULD say what to do next."));
    assert!(!main.contains("**R3.**") && !main.contains("### Rust profile"));
    let rust = canon.read("STD-05-error-handling/rust/rules.md");
    assert!(
        rust.starts_with("---\nsubgroup: rust\ntitle: Rust source\nstatus: active\ntags: [rust]\n")
    );
    assert!(rust.contains(
        "### Rust profile\n\n- **R3.** A Rust library MUST return a typed error, never a string.\n"
    ));
    assert!(
        canon
            .read("STD-05-error-handling/rust/why.md")
            .contains("- **R3.** The reader")
    );
    assert!(
        !canon
            .read("STD-05-error-handling/why.md")
            .contains("**R3.**")
    );
    assert!(
        canon
            .read("STD-05-error-handling/rust/checks.md")
            .contains("| R3 | review-only |")
    );
    assert!(
        !canon
            .read("STD-05-error-handling/checks.md")
            .contains("| R3 |")
    );
    let index = canon.read("STD-05-error-handling/rules.toml");
    assert!(!index.contains("changed"), "{index}");
    for number in 1..=3 {
        assert!(
            index.contains(&format!("[R{number}]\nstate = \"live\"")),
            "{index}"
        );
    }
    assert_eq!(index.matches("subgroup = \"rust\"").count(), 1);
    assert!(
        index
            .contains("[R3]\nstate = \"live\"\ncluster = \"Rust profile\"\nadded = { version = 1,")
    );
    assert!(canon.has("STD-05-error-handling/INDEX.md"));
    canon.refused("already_converted", &convert());
}

#[test]
fn convert_without_profile_wording_changes_only_the_frontmatter() {
    let plain = WITH_PROFILE
        .replace(
            "\n### Rust profile\n\n- **R3.** A Rust library MUST return a typed error, \
             never a string.\n",
            "",
        )
        .replace(
            "## Applies to\n\n- `universal`: every rule but those a profile below names.\n- `rs`: the rules in the `Rust profile` cluster.\n",
            UNIVERSAL,
        );
    let canon = Canon::new(|dir| add_format_one(dir, &plain, &[1, 2]));
    let before = tree(&canon.dir.join("standards/STD-05-error-handling"));
    canon.amend(&convert());
    let after = tree(&canon.dir.join("standards/STD-05-error-handling"));
    let changed: Vec<&String> = after
        .iter()
        .filter(|(name, bytes)| before.get(*name) != Some(*bytes))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(changed, ["CHANGELOG.md", "INDEX.md", "STD-05.md"]);
    let main = canon.read("STD-05-error-handling/STD-05.md");
    let old: Vec<&str> = plain.lines().collect();
    let differing: Vec<&str> = main.lines().filter(|line| !old.contains(line)).collect();
    assert_eq!(differing.len(), 4, "{differing:?}");
    assert!(differing[0] == "version: 2" && differing[1] == "status: active");
    assert!(differing[2].starts_with("concern: ") && differing[3].starts_with("updated_date: "));
    let body = |text: &str| text.split_once("\n---\n").unwrap().1.to_owned();
    assert_eq!(body(&main), body(&plain));
}

#[test]
fn transfer_retires_the_rule_and_adds_it_to_the_other_standard() {
    let canon = Canon::new(|_| {});
    let transfer = |to: &str| {
        json!({"op": "transfer", "standard": "STD-02", "expect_version": 2, "rule": "R2",
            "to": to, "cluster": "Body", "changelog": "R2 moved to commit messages."})
    };
    let error = canon.refused("unknown_standard", &transfer("STD-09"));
    assert!(error["error"].as_str().unwrap().contains("STD-09"));
    let out = canon.amend(&transfer("STD-01"));
    assert_eq!(out["to_version"], 3);
    assert_eq!(out["others"][0]["standard"], "STD-01");
    assert_eq!(out["others"][0]["from_version"], 3);
    assert_eq!(out["others"][0]["to_version"], 4);
    let source = canon.read("STD-02-todo-comments/STD-02.md");
    assert!(source.contains("version: 3\n"));
    assert!(source.contains("- **R2.** *Retired in v3.* Moved to STD-01 §R5.\n"));
    let left = canon.read("STD-02-todo-comments/rules.toml");
    assert!(left.contains("[R2]\nstate = \"retired\""), "{left}");
    assert!(left.contains("moved_to = [\"STD-01 §R5\"]"), "{left}");
    let target = canon.read("STD-01-commit-messages/STD-01.md");
    assert!(target.contains("version: 4\n"));
    assert!(target.contains("- **R5.** A TODO SHOULD say what is left in one sentence.\n"));
    let taken = canon.read("STD-01-commit-messages/rules.toml");
    assert!(taken.contains("[R5]\nstate = \"live\"\ncluster = \"Body\"\nadded = { version = 4,"));
    assert!(taken.contains("moved_from = [\"STD-02 §R2\"]"), "{taken}");
    assert!(
        canon
            .read("STD-01-commit-messages/why.md")
            .contains("- **R5.** A reader decides")
    );
    assert!(
        canon
            .read("STD-01-commit-messages/checks.md")
            .contains("| R5 | review-only |")
    );
}

#[test]
fn retire_standard_needs_every_number_the_standard_defined() {
    let canon = Canon::new(|_| {});
    let retire = |successors: Value| {
        json!({"op": "retire-standard", "standard": "STD-02", "expect_version": 2,
            "successors": successors, "relocated": {"R2": "docs/runbook.md, leaving a TODO"},
            "changelog": "took over a rule of the retired STD-02."})
    };
    let error = canon.refused(
        "rules_map_incomplete",
        &retire(json!({"R1": ["STD-01 §R3"], "R2": []})),
    );
    assert!(error["error"].as_str().unwrap().contains("misses R3"));
    let out = canon.amend(&retire(
        json!({"R1": ["STD-01 §R3"], "R2": [], "R3": ["CP-4"]}),
    ));
    assert!(!canon.has("STD-02-todo-comments"));
    assert!(canon.has("retired/STD-02-todo-comments/STD-02.md"));
    assert!(canon.has("retired/STD-02-todo-comments/rust/rules.md"));
    let config = std::fs::read_to_string(canon.dir.join("canon.toml")).unwrap();
    assert!(config.contains("id = \"STD-02\""), "{config}");
    assert!(config.contains("R1 = [\"STD-01 §R3\"]") && config.contains("R3 = [\"CP-4\"]"));
    assert!(config.contains("relocated = { R2 = \"docs/runbook.md, leaving a TODO\" }"));
    assert_eq!(out["others"][0]["standard"], "STD-01");
    assert_eq!(out["others"][0]["to_version"], 4);
    let taken = canon.read("STD-01-commit-messages/rules.toml");
    assert!(taken.contains("moved_from = [\"STD-02 §R1\"]"), "{taken}");
    assert!(!taken.contains("changed"), "{taken}");
}

/// The fixture with `STD-02` standing as `STD-11`, and a retired `STD-08`
/// whose last text, at version 4, is under `retired/`.
fn before_the_renumbering(dir: &Path) {
    let standards = dir.join("standards");
    let old = standards.join("STD-02-todo-comments");
    let new = standards.join("STD-11-todo-comments");
    std::fs::rename(&old, &new).unwrap();
    std::fs::rename(new.join("STD-02.md"), new.join("STD-11.md")).unwrap();
    for file in ["STD-11.md", "INDEX.md"] {
        let text = std::fs::read_to_string(new.join(file)).unwrap();
        std::fs::write(new.join(file), text.replace("STD-02", "STD-11")).unwrap();
    }
    edit(
        &standards.join("STD-01-commit-messages/STD-01.md"),
        "related: [STD-02-todo-comments]",
        "related: [STD-11-todo-comments]",
    );
    edit(
        &dir.join("canon.toml"),
        "retired = [",
        "retired = [{ id = \"STD-08\", rules = { R1 = [\"STD-01 §R1\"] } }, ",
    );
    let gone = standards.join("retired/STD-08-old-rules");
    std::fs::create_dir_all(&gone).unwrap();
    std::fs::write(
        gone.join("STD-08.md"),
        "---\nid: STD-08-old-rules\ntitle: Old rules\nversion: 4\n---\n\n# Old rules\n",
    )
    .unwrap();
}

fn renumber(clones: Option<&Path>) -> Value {
    let mut change = json!({"op": "renumber", "map": {"STD-11": "STD-08"},
        "changelog": "renumbered from STD-11."});
    if let Some(clones) = clones {
        change["clones"] = json!(clones.to_str().unwrap());
    }
    change
}

#[test]
fn renumber_checks_version_limits_for_moving_and_retired_standards() {
    for (source, version, pending, supplied_floor, expected) in [
        ("moving", u32::MAX, false, false, Some("version_exhausted")),
        (
            "moving",
            u32::MAX,
            true,
            false,
            Some("pending_version_invalid"),
        ),
        ("retired", u32::MAX, false, false, Some("version_exhausted")),
        ("retired", u32::MAX, false, true, Some("version_exhausted")),
        ("moving", u32::MAX - 1, false, false, None),
        ("retired", u32::MAX - 1, false, false, None),
        ("retired", u32::MAX - 1, false, true, None),
    ] {
        let canon = Canon::new(|dir| {
            before_the_renumbering(dir);
            if source == "moving" {
                let committed = if pending { version - 1 } else { version };
                edit(
                    &dir.join("standards/STD-11-todo-comments/STD-11.md"),
                    "version: 2",
                    &format!("version: {committed}"),
                );
            } else if supplied_floor {
                std::fs::remove_file(dir.join("standards/retired/STD-08-old-rules/STD-08.md"))
                    .unwrap();
            } else {
                edit(
                    &dir.join("standards/retired/STD-08-old-rules/STD-08.md"),
                    "version: 4",
                    &format!("version: {version}"),
                );
            }
        });
        if pending {
            edit(
                &canon.dir.join("standards/STD-11-todo-comments/STD-11.md"),
                &format!("version: {}", version - 1),
                &format!("version: {version}"),
            );
        }
        let mut change = renumber(None);
        if supplied_floor {
            change["until"] = json!({"STD-08": version});
        }
        if let Some(code) = expected {
            canon.refused(code, &change);
        } else {
            let out = canon.amend(&change);
            assert_eq!(out["others"][0]["to_version"], u32::MAX);
            assert!(
                canon
                    .read("STD-08-todo-comments/STD-08.md")
                    .contains(&format!("version: {}\n", u32::MAX))
            );
        }
    }
}

/// An adopter of the canon at `clones/example-app`, holding `notes`.
fn adopter(canon: &Canon, standards: &str, notes: &str) -> PathBuf {
    let dir = canon.fx.elsewhere("clones/example-app");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "[adopt]\nformat = 2\nprofile = [\"rust\"]\ncanon = \"https://example.invalid/canon\"\nstandards = {standards}\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("NOTES.md"), notes).unwrap();
    canon.fx.git(&dir, &["init", "-q"]);
    publish(canon, &dir);
    dir
}

/// Commit the adopter and move its `origin/main` to the commit.
fn publish(canon: &Canon, dir: &Path) {
    canon.fx.git(dir, &["add", "-A"]);
    canon.fx.git(dir, &["commit", "-qm", "adopter"]);
    canon
        .fx
        .git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
}

fn resolve(canon: &Canon, adopter: &Path, args: &[&str]) -> Value {
    let mut all = vec!["resolve"];
    all.extend(args);
    all.push("--json");
    let out = canon.fx.cmd(&all).current_dir(adopter).output().unwrap();
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{args:?}: {}", text(&out.stderr)))
}

#[test]
fn renumber_moves_a_standard_once_and_old_citations_keep_their_meaning() {
    let canon = Canon::new(before_the_renumbering);
    let out = canon.amend(&renumber(None));
    assert_eq!(out["standard"], "canon");
    assert_eq!(out["others"][0]["standard"], "STD-08");
    assert_eq!(out["others"][0]["from_version"], 2);
    assert_eq!(out["others"][0]["to_version"], 5);
    assert!(!canon.has("STD-11-todo-comments"));
    let main = canon.read("STD-08-todo-comments/STD-08.md");
    assert!(main.contains("id: STD-08-todo-comments\n") && main.contains("version: 5\n"));
    assert!(main.contains("citing `STD-08@<version> §Rn`"));
    assert!(
        !canon
            .read("STD-08-todo-comments/rules.toml")
            .contains("changed")
    );
    assert!(
        canon
            .read("STD-08-todo-comments/CHANGELOG.md")
            .contains("- v5 (")
    );
    assert!(
        canon
            .read("STD-08-todo-comments/INDEX.md")
            .contains("# STD-08 index")
    );
    assert!(
        canon
            .read("STD-01-commit-messages/STD-01.md")
            .contains("related: [STD-08-todo-comments]")
    );
    let config = std::fs::read_to_string(canon.dir.join("canon.toml")).unwrap();
    assert!(
        config.contains("[canon.renumbering]\ndate = \""),
        "{config}"
    );
    assert!(
        config.contains("map = { \"STD-11\" = \"STD-08\" }"),
        "{config}"
    );
    assert!(config.contains("id = \"STD-08\", rules = { R1 = [\"STD-01 §R1\"] }, until = 4"));
    canon.refused("renumber_done", &renumber(None));
    canon.commit();

    let adopter = adopter(&canon, "[\"STD-01\", \"STD-08\"]", "notes\n");
    let synced = canon
        .fx
        .cmd(&["sync", "--canon", canon.dir.to_str().unwrap(), "--json"])
        .current_dir(&adopter)
        .output()
        .unwrap();
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    let old = resolve(&canon, &adopter, &["--text", "STD-08@4 §R1"]);
    assert_eq!(old["errors"], json!([]), "{old}");
    assert_eq!(old["forwarded"][0]["successors"], json!(["STD-01 §R1"]));
    let new = resolve(&canon, &adopter, &["--text", "STD-08 §R1"]);
    assert_eq!(new["standards"][0]["id"], "STD-08", "{new}");
    assert!(new.get("forwarded").is_none(), "{new}");
    let written = resolve(
        &canon,
        &adopter,
        &["--as-of", "2026-01-01", "--text", "STD-11 §R3"],
    );
    assert_eq!(written["errors"], json!([]), "{written}");
    assert_eq!(written["standards"][0]["id"], "STD-08", "{written}");
    assert_eq!(written["citations"][0]["standard"], "STD-08", "{written}");
    assert_eq!(written["citations"][0]["rule"], "R3", "{written}");
    assert_eq!(written["citations"][0]["version"], 5, "{written}");
    let today = resolve(&canon, &adopter, &["--text", "STD-11 §R3"]);
    assert_eq!(today["errors"][0]["code"], "standard_renumbered", "{today}");
    let bad = canon
        .fx
        .cmd(&[
            "resolve",
            "--as-of",
            "yesterday",
            "--text",
            "STD-11 §R3",
            "--json",
        ])
        .current_dir(&adopter)
        .output()
        .unwrap();
    let bad: Value = serde_json::from_slice(&bad.stderr).unwrap();
    assert_eq!(bad["code"], "as_of_invalid", "{bad}");

    for date in [
        "2026-02-30",
        "2026-04-31",
        "2026-13-01",
        "2026-99-99",
        "0000-00-00",
        "2025-02-29",
    ] {
        let bad = canon
            .fx
            .cmd(&["resolve", "--as-of", date, "--text", "STD-11 §R3", "--json"])
            .current_dir(&adopter)
            .output_with_deadline()
            .unwrap();
        assert_eq!(bad.status.code(), Some(2), "{date}: {}", text(&bad.stderr));
        let error: Value = serde_json::from_slice(&bad.stderr).unwrap();
        assert_eq!(error["code"], "as_of_invalid", "{date}: {error}");
    }

    for date in ["2024-02-29", "2026-05-01", "2026-06-01", "2026-12-31"] {
        let answer = resolve(&canon, &adopter, &["--as-of", date, "--text", "STD-11 §R3"]);
        assert!(
            answer["errors"]
                .as_array()
                .unwrap()
                .iter()
                .all(|error| error["code"] != "as_of_invalid"),
            "{date}: {answer}"
        );
    }
}

#[test]
fn renumber_without_clones_checks_no_adopters_and_reports_unread() {
    let canon = Canon::new(before_the_renumbering);
    // Place the declared adopter beside the canon where a default clone
    // search would look; omitting `clones` must not read it.
    let sibling = canon.fx.elsewhere("example-app");
    std::fs::create_dir_all(&sibling).unwrap();
    std::fs::write(
        sibling.join("canon.toml"),
        "[adopt]\nformat = 2\nprofile = [\"rust\"]\n\
         canon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\", \"STD-11\"]\n",
    )
    .unwrap();
    std::fs::write(sibling.join("NOTES.md"), "We follow STD-08 §R1 here.\n").unwrap();
    canon.fx.git(&sibling, &["init", "-q"]);
    publish(&canon, &sibling);

    let out = canon.amend(&renumber(None));
    assert_eq!(out["others"][0]["to_version"], 5);
    let follow_up = out["follow_up"].as_array().unwrap();
    assert!(
        follow_up.iter().any(|line| {
            line.as_str().is_some_and(|text| {
                text.contains("Not read, so not checked") && text.contains("example-app")
            })
        }),
        "{follow_up:?}"
    );
}

#[test]
fn renumber_is_refused_while_an_adopter_cites_the_number_without_a_version() {
    let canon = Canon::new(before_the_renumbering);
    let clone = adopter(
        &canon,
        "[\"STD-01\", \"STD-11\"]",
        "First line.\nWe follow STD-08 §R1 here.\n",
    );
    let clones = clone.parent().unwrap().to_path_buf();
    let error = canon.refused("renumber_blocked", &renumber(Some(&clones)));
    let message = error["error"].as_str().unwrap();
    assert_eq!(
        message,
        "example-app cites STD-08 in NOTES.md without a version; \
         pin each citation to the version it meant, or drop it, then retry; \
         nothing was written"
    );
    std::fs::write(clone.join("NOTES.md"), "We followed STD-08@4 §R1 here.\n").unwrap();
    publish(&canon, &clone);
    let out = canon.amend(&renumber(Some(&clones)));
    assert_eq!(out["others"][0]["to_version"], 5);
}

#[test]
fn renumber_refuses_a_number_held_by_a_live_standard() {
    let canon = Canon::new(before_the_renumbering);
    let error = canon.refused(
        "renumber_taken",
        &json!({
            "op": "renumber",
            "map": {"STD-11": "STD-01"},
            "changelog": "taken number."
        }),
    );
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("STD-01 is a live standard"),
        "{error}"
    );
}

#[test]
fn renumber_pins_retired_citations_before_remapping_prose_and_rules_targets() {
    let canon = Canon::new(|dir| {
        before_the_renumbering(dir);
        let std01 = dir.join("standards/STD-01-commit-messages");
        edit(
            &std01.join("why.md"),
            "- **R1.** Longer subjects",
            "- **R1.** Replaces STD-08 §R1, keeps STD-08@2 §R1, and follows STD-11 §R1; longer subjects",
        );
        edit(
            &std01.join("rules.toml"),
            "check = \"local\"\n",
            "check = \"local\"\nmoved_from = [\"STD-08 §R1\", \"STD-11 §R2\"]\n",
        );
    });
    canon.amend(&renumber(None));
    let why = canon.read("STD-01-commit-messages/why.md");
    assert!(
        why.contains("Replaces STD-08@4 §R1, keeps STD-08@2 §R1, and follows STD-08 §R1"),
        "{why}"
    );
    let facts = canon.read("STD-01-commit-messages/rules.toml");
    assert!(
        facts.contains("moved_from = [\"STD-08@4 §R1\", \"STD-08 §R2\"]"),
        "{facts}"
    );
}

#[test]
fn sync_preserves_adopter_intent_when_a_reissued_number_is_pinned_to_its_former_holder() {
    let canon = Canon::new(|_| {});

    // Adopter syncs while STD-02 means TODO comments (v2), then skips the
    // retirement commit.
    let skipped = adopter(&canon, "[\"STD-02\"]", "notes\n");
    let sync_cmd = |dir: &Path, args: &[&str]| {
        let mut all = args.to_vec();
        all.push("--json");
        let out = canon.fx.cmd(&all).current_dir(dir).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{all:?}: {}", text(&out.stderr));
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let canon_arg = canon.dir.to_str().unwrap().to_owned();
    let initial = sync_cmd(&skipped, &["sync", "--canon", &canon_arg]);
    assert_eq!(initial["standards"][0]["id"], "STD-02");
    assert_eq!(initial["standards"][0]["version"], 2);
    assert!(skipped.join("docs/standards/STD-02-todo-comments").is_dir());

    // Canon retires STD-02 and renumbers STD-01 (commit messages) into STD-02.
    canon.amend(&json!({
        "op": "retire-standard",
        "standard": "STD-02",
        "expect_version": 2,
        "successors": {"R1": ["STD-01 §R3"], "R2": [], "R3": ["CP-4"]},
        "relocated": {"R2": "docs/runbook.md, leaving a TODO"},
        "changelog": "took over a rule of the retired STD-02."
    }));
    canon.commit();
    canon.amend(&json!({
        "op": "renumber",
        "map": {"STD-01": "STD-02"},
        "changelog": "renumbered STD-01 to STD-02."
    }));
    canon.commit();

    // Skipping the retirement commit must not silently swap to STD-02-commit-messages.
    let retired = sync_cmd(&skipped, &["sync", "--canon", &canon_arg]);
    assert_eq!(retired["standards"], json!([]), "{retired}");
    assert!(!skipped.join("docs/standards/STD-02-todo-comments").exists());
    assert!(
        !skipped
            .join("docs/standards/STD-02-commit-messages")
            .exists()
    );
    let retirements = retired["retirements"].as_array().unwrap();
    assert!(
        retirements
            .iter()
            .any(|line| line == "removed retired STD-02 from [adopt] standards"),
        "{retirements:?}"
    );
    assert!(
        retirements
            .iter()
            .any(|line| line.as_str().unwrap().contains("STD-02@2 §R1: STD-02 §R3")),
        "{retirements:?}"
    );
    let config = std::fs::read_to_string(skipped.join("canon.toml")).unwrap();
    assert!(config.contains("standards = []"), "{config}");

    // Deliberately adopting the new STD-02 afterwards installs commit-messages.
    std::fs::write(
        skipped.join("canon.toml"),
        config.replace("standards = []", "standards = [\"STD-02\"]"),
    )
    .unwrap();
    let resynced = sync_cmd(&skipped, &["sync", "--canon", &canon_arg]);
    assert_eq!(resynced["standards"][0]["id"], "STD-02");
    assert!(resynced["standards"][0]["version"].as_u64().unwrap() > 2);
    assert!(
        skipped
            .join("docs/standards/STD-02-commit-messages")
            .is_dir()
    );
    let repeat = sync_cmd(&skipped, &["sync", "--canon", &canon_arg]);
    assert_eq!(repeat["standards"][0]["id"], "STD-02");
    assert_eq!(repeat["written"], 0);

    // A fresh adopter using `canon adopt` (format 1 declaration) without a
    // former-holder pin also syncs the new STD-02.
    let fresh = canon.fx.elsewhere("clones/fresh-app");
    std::fs::create_dir_all(&fresh).unwrap();
    let adopted = sync_cmd(
        &fresh,
        &[
            "adopt",
            "--canon-url",
            "https://example.invalid/canon",
            "STD-02",
        ],
    );
    assert_eq!(adopted["standards"], json!(["STD-02"]));
    let fresh_sync = sync_cmd(&fresh, &["sync", "--canon", &canon_arg]);
    assert_eq!(fresh_sync["standards"][0]["id"], "STD-02");
    assert!(fresh.join("docs/standards/STD-02-commit-messages").is_dir());
}

#[test]
fn place_moves_a_rule_between_parts_and_takes_a_version_only_then() {
    // R2 moves into the subgroup and back; R3 is in it throughout.
    let canon = Canon::new(|_| {});
    let out = canon.amend(
        &json!({"op": "place", "standard": "STD-02", "expect_version": 2,
        "rule": "R2", "subgroup": "rust", "changelog": "R2 binds Rust source only."}),
    );
    assert_eq!(
        (out["from_version"].clone(), out["to_version"].clone()),
        (json!(2), json!(3))
    );
    assert!(
        !canon
            .read("STD-02-todo-comments/STD-02.md")
            .contains("**R2.**")
    );
    let rust = canon.read("STD-02-todo-comments/rust/rules.md");
    assert!(
        rust.contains("- **R2.** A TODO SHOULD say what is left in one sentence.\n"),
        "{rust}"
    );
    let index = canon.read("STD-02-todo-comments/rules.toml");
    assert_eq!(index.matches("subgroup = \"rust\"").count(), 2, "{index}");
    assert!(index.contains("changed = { version = 3,"), "{index}");
    canon.commit();

    let back = canon.amend(
        &json!({"op": "place", "standard": "STD-02", "expect_version": 3,
        "rule": "R2", "subgroup": "common", "cluster": "Form",
        "changelog": "R2 binds every source again."}),
    );
    assert_eq!(back["to_version"], 4);
    assert!(
        canon
            .read("STD-02-todo-comments/STD-02.md")
            .contains("- **R2.** A TODO SHOULD")
    );
    canon.commit();

    let filed = canon.amend(
        &json!({"op": "place", "standard": "STD-01", "expect_version": 3,
        "rule": "R3", "cluster": "Subject", "changelog": "files R3 under Subject."}),
    );
    assert_eq!(
        (filed["from_version"].clone(), filed["to_version"].clone()),
        (json!(3), json!(3))
    );
    let main = canon.read("STD-01-commit-messages/STD-01.md");
    assert!(
        main.contains("version: 3\n") && !main.contains("### Body"),
        "{main}"
    );
    assert!(
        canon
            .read("STD-01-commit-messages/rules.toml")
            .contains("[R3]\nstate = \"live\"\ncluster = \"Subject\"")
    );
    canon.refused(
        "no_change",
        &json!({"op": "place", "standard": "STD-01", "expect_version": 3,
            "rule": "R3", "cluster": "Subject", "changelog": "files R3 under Subject."}),
    );
    canon.refused(
        "unknown_subgroup",
        &json!({"op": "place", "standard": "STD-01", "expect_version": 3,
            "rule": "R3", "subgroup": "rust", "changelog": "R3 binds Rust."}),
    );
}

#[test]
fn split_keeps_the_number_and_records_where_the_new_rule_came_from() {
    let canon = Canon::new(|_| {});
    let out = canon.amend(
        &json!({"op": "split", "standard": "STD-02", "expect_version": 2,
        "rule": "R1", "text": "A TODO comment MUST name a tracked item.",
        "rules": [{"text": "A TODO's item MUST be written as `TODO(<id>)`.",
            "why": "One spelling can be searched for.", "check": "review-only",
            "kind": "review", "origin": "direction"}],
        "changelog": "R1 split: the spelling is R4."}),
    );
    assert_eq!(out["rules"], json!(["R1", "R4"]));
    assert_eq!(out["to_version"], 3);
    let main = canon.read("STD-02-todo-comments/STD-02.md");
    assert!(
        main.contains("- **R1.** A TODO comment MUST name a tracked item.\n"),
        "{main}"
    );
    assert!(
        main.contains("- **R4.** A TODO's item MUST be written as `TODO(<id>)`.\n"),
        "{main}"
    );
    let index = canon.read("STD-02-todo-comments/rules.toml");
    assert!(index.contains("split_from = [\"R1\"]"), "{index}");
    assert_eq!(
        index.matches("changed = { version = 3,").count(),
        1,
        "{index}"
    );
    assert!(
        canon
            .read("STD-02-todo-comments/why.md")
            .contains("- **R4.** One spelling can be searched for.")
    );
}

#[test]
fn subgroup_binds_preserve_task_tags_and_select_rules() {
    let canon = Canon::new(|_| {});
    canon.amend(
        &json!({"op": "subgroup", "standard": "STD-01", "expect_version": 3,
        "subgroup": "rust", "action": "create", "tags": ["rust"],
        "binds": {"tags": ["special"], "globs": ["src/**"]},
        "changelog": "creates the Rust subgroup."}),
    );
    let part = canon.read("STD-01-commit-messages/rust/rules.md");
    assert!(
        part.contains("tags: [rust]\nbinds:\n  tags: [special]\n  globs: [\"src/**\"]\n"),
        "{part}"
    );
    canon.amend(
        &json!({"op": "add", "standard": "STD-01", "expect_version": 3,
        "subgroup": "rust", "realizes": ["R1"], "cluster": "Subject",
        "text": "A Rust crate's commit subject MUST name the crate.",
        "why": "A workspace has many crates.", "check": "review-only", "kind": "review",
        "origin": "direction", "changelog": "adds R5 for Rust."}),
    );
    canon.commit();
    let adopter = adopter(&canon, "[\"STD-01\"]", "notes\n");
    let synced = canon
        .fx
        .cmd(&["sync", "--canon", canon.dir.to_str().unwrap(), "--json"])
        .current_dir(&adopter)
        .output()
        .unwrap();
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    let out = resolve(&canon, &adopter, &["--tags", "special"]);
    assert_eq!(out["errors"], json!([]), "{out}");
    let clusters = out["standards"][0]["index"]["clusters"].as_array().unwrap();
    assert!(
        clusters.iter().any(|cluster| cluster["subgroup"] == "rust"
            && cluster["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|rule| rule["id"] == "R5")),
        "{out}"
    );
}

#[test]
fn subgroup_with_only_task_tag_binds_writes_the_mapping() {
    let canon = Canon::new(|_| {});
    canon.amend(
        &json!({"op": "subgroup", "standard": "STD-01", "expect_version": 3,
        "subgroup": "rust", "action": "create", "binds": {"tags": ["special"]},
        "changelog": "creates the Rust subgroup."}),
    );
    let part = canon.read("STD-01-commit-messages/rust/rules.md");
    assert!(
        part.contains("tags: [rust]\nbinds:\n  tags: [special]\n"),
        "{part}"
    );
}

#[test]
fn a_subgroup_is_created_filled_and_retired_and_a_standard_moves_forward() {
    let canon = Canon::new(|_| {});
    let subgroup = |action: &str, version: u32| {
        json!({"op": "subgroup", "standard": "STD-01", "expect_version": version,
            "subgroup": "rust", "action": action,
            "changelog": format!("{action}s the Rust subgroup.")})
    };
    let made = canon.amend(&subgroup("create", 3));
    assert_eq!(made["to_version"], 3);
    let part = canon.read("STD-01-commit-messages/rust/rules.md");
    assert!(
        part.starts_with("---\nsubgroup: rust\ntitle: Rust source\nstatus: active\ntags: [rust]\n"),
        "{part}"
    );
    for file in ["why.md", "checks.md", "exemplars.md"] {
        assert!(canon.has(&format!("STD-01-commit-messages/rust/{file}")));
    }
    canon.refused("subgroup_exists", &subgroup("create", 3));
    canon.refused(
        "unknown_subgroup",
        &json!({"op": "subgroup", "standard": "STD-01", "expect_version": 3,
            "subgroup": "python", "action": "create", "changelog": "creates it."}),
    );

    let added = canon.amend(
        &json!({"op": "add", "standard": "STD-01", "expect_version": 3,
        "subgroup": "rust", "realizes": ["R1"], "cluster": "Subject",
        "text": "A Rust crate's commit subject MUST name the crate.",
        "why": "A workspace has many crates.", "check": "review-only", "kind": "review",
        "origin": "direction", "changelog": "adds R5 for Rust."}),
    );
    assert_eq!(added["rules"], json!(["R5"]));
    assert_eq!(added["to_version"], 4);
    let part = canon.read("STD-01-commit-messages/rust/rules.md");
    assert!(
        part.contains(
            "### Subject\n\n- **R5.** A Rust crate's commit subject MUST name the crate.\n"
        ),
        "{part}"
    );
    let index = canon.read("STD-01-commit-messages/rules.toml");
    assert!(
        index.contains("subgroup = \"rust\"\nrealizes = [\"R1\"]"),
        "{index}"
    );
    assert!(
        canon
            .read("STD-01-commit-messages/rust/why.md")
            .contains("- **R5.** A workspace has many crates.")
    );
    assert!(
        !canon
            .read("STD-01-commit-messages/why.md")
            .contains("**R5.**")
    );
    canon.commit();

    canon.refused("subgroup_not_empty", &subgroup("retire", 4));
    canon.amend(&subgroup("deprecate", 4));
    assert!(
        canon
            .read("STD-01-commit-messages/rust/rules.md")
            .contains("status: deprecated\n")
    );
    canon.refused("status_backward", &subgroup("activate", 4));

    let status = |status: &str| {
        json!({"op": "status", "standard": "STD-02", "expect_version": 2, "status": status,
            "successor": "STD-01", "changelog": "STD-01 takes over."})
    };
    let moved = canon.amend(&status("deprecated"));
    assert_eq!(moved["to_version"], 2);
    let main = canon.read("STD-02-todo-comments/STD-02.md");
    assert!(
        main.contains("status: deprecated\nsuccessor: STD-01\n"),
        "{main}"
    );
    canon.refused(
        "status_backward",
        &json!({"op": "status", "standard": "STD-02", "expect_version": 2, "status": "active",
            "changelog": "back again."}),
    );
}

#[test]
fn canon_principles_and_a_standards_own_take_a_version_and_never_reuse_an_id() {
    let canon = Canon::new(|_| {});
    let added = canon.amend(
        &json!({"op": "principle", "action": "add", "expect_version": 2,
        "title": "Name the reader", "text": "A rule says who reads what it governs.",
        "why": "A rule with no reader is checked by nobody.", "changelog": "adds CP-5."}),
    );
    assert_eq!(added["standard"], "principles");
    assert_eq!(added["rules"], json!(["CP-5"]));
    assert_eq!(added["to_version"], 3);
    let text = canon.read("principles/principles.md");
    assert!(text.contains("version: 3\n"));
    assert!(
        text.contains("- **CP-5. Name the reader.** A rule says who reads what it governs.\n"),
        "{text}"
    );
    assert!(canon.read("principles/why.md").contains("CP-5"));
    canon.commit();
    canon.amend(
        &json!({"op": "principle", "action": "retire", "expect_version": 3,
        "principle": "CP-5", "replaced_by": ["CP-1"], "changelog": "retires CP-5."}),
    );
    let text = canon.read("principles/principles.md");
    assert!(
        text.contains("- **CP-5. Name the reader.** *Retired in v4.* Replaced by CP-1.\n"),
        "{text}"
    );
    canon.commit();
    let again = canon.amend(
        &json!({"op": "principle", "action": "add", "expect_version": 4,
        "title": "Keep it findable", "text": "What is written is written where it is looked for.",
        "changelog": "adds CP-6."}),
    );
    assert_eq!(again["rules"], json!(["CP-6"]));
    canon.commit();
    canon.refused(
        "principle_retired",
        &json!({"op": "principle", "action": "reword", "expect_version": 5,
            "principle": "CP-5", "text": "Other words.", "changelog": "rewords CP-5."}),
    );

    let own = canon.amend(
        &json!({"op": "add", "standard": "STD-01", "expect_version": 3,
        "principle": "next", "text": "A commit is one change a reader can revert.",
        "refines": ["CP-1"], "changelog": "adds P2."}),
    );
    assert_eq!(own["rules"], json!(["P2"]));
    assert_eq!(own["to_version"], 4);
    let main = canon.read("STD-01-commit-messages/STD-01.md");
    assert!(
        main.contains("- **P2.** A commit is one change a reader can revert.\n"),
        "{main}"
    );
    let index = canon.read("STD-01-commit-messages/rules.toml");
    assert!(
        index.contains("[P2]\nstate = \"live\"\nadded = { version = 4,"),
        "{index}"
    );
    assert!(index.contains("refines = [\"CP-1\"]"));
    canon.commit();
    canon.amend(
        &json!({"op": "change", "standard": "STD-01", "expect_version": 4,
        "principle": "P2", "text": "A commit is one change a reader can revert alone.",
        "changelog": "rewords P2."}),
    );
    canon.commit();
    canon.amend(
        &json!({"op": "retire", "standard": "STD-01", "expect_version": 5,
        "principle": "P2", "changelog": "retires P2."}),
    );
    let main = canon.read("STD-01-commit-messages/STD-01.md");
    assert!(main.contains("- **P2.** *Retired in v6.*"), "{main}");
    canon.commit();
    canon.refused(
        "principle_retired",
        &json!({"op": "change", "standard": "STD-01", "expect_version": 6,
            "principle": "P2", "text": "Words.", "changelog": "rewords P2."}),
    );

    let gave = canon.amend(
        &json!({"op": "retire", "standard": "STD-01", "expect_version": 6,
        "rule": "R3", "to": "CP-1", "changelog": "R3 gave way to CP-1."}),
    );
    assert_eq!(gave["to_version"], 7);
    let main = canon.read("STD-01-commit-messages/STD-01.md");
    assert!(
        main.contains("- **R3.** *Retired in v7.* Gave way to CP-1.\n"),
        "{main}"
    );
    assert!(
        canon
            .read("STD-01-commit-messages/rules.toml")
            .contains("moved_to = [\"CP-1\"]")
    );
    canon.commit();
    canon.refused(
        "unknown_principle",
        &json!({"op": "retire", "standard": "STD-01", "expect_version": 7,
            "rule": "R1", "to": "CP-2", "changelog": "R1 gave way to CP-2."}),
    );
}

#[test]
fn the_notice_names_every_standard_a_change_wrote() {
    let canon = Canon::new(|_| {});
    let input = canon.fx.elsewhere("change.json");
    let change = json!({"op": "transfer", "standard": "STD-02", "expect_version": 2, "rule": "R2",
        "to": "STD-01", "cluster": "Body", "changelog": "R2 moved to commit messages."});
    std::fs::write(&input, change.to_string()).unwrap();
    let out = canon.run(&[
        "amend",
        "--input",
        input.to_str().unwrap(),
        "--format",
        "table",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stderr),
        "STD-02: transfer R2, v2 to v3; STD-01 v3 to v4; 11 file(s) written, nothing committed\n"
    );
}

#[test]
fn the_format_two_operations_need_a_format_two_canon_and_create_a_format_one() {
    let canon = Canon::new(|dir| {
        std::fs::write(
            dir.join("canon.toml"),
            "[canon]\nformat = 1\nname = \"example\"\npath = \"standards\"\n",
        )
        .unwrap();
    });
    let error = canon.refused("format_unsupported", &convert());
    assert!(
        error["error"].as_str().unwrap().contains("format 2"),
        "{error}"
    );
    let canon = Canon::new(|_| {});
    let error = canon.refused(
        "format_unsupported",
        &json!({"op": "create", "slug": "new-rules", "title": "New rules — what they are",
            "summary": "What the new rules are.", "applies_to": ["universal"],
            "changelog": "initial.",
            "rules": [{"text": "A rule MUST hold.", "why": "It must.", "check": "review-only",
                "kind": "review", "origin": "direction"}]}),
    );
    assert!(
        error["error"].as_str().unwrap().contains("format 1"),
        "{error}"
    );
}

fn prepare_portable_transfer(dir: &Path, target_script: Option<&[u8]>) {
    edit(
        &dir.join("standards/STD-02-todo-comments/rules.toml"),
        "subgroup = \"rust\"\nrealizes = [\"R1\"]",
        "subgroup = \"rust\"",
    );
    let Some(script_bytes) = target_script else {
        return;
    };
    let std01 = dir.join("standards/STD-01-commit-messages");
    let checks = std01.join("checks");
    std::fs::create_dir_all(&checks).unwrap();
    std::fs::write(checks.join("todo-item.sh"), script_bytes).unwrap();
    edit(
        &std01.join("checks.md"),
        "| R3 | review-only |",
        "| R3 | `checks/todo-item.sh` |",
    );
    edit(
        &std01.join("rules.toml"),
        "[R3]\nstate = \"live\"\ncluster = \"Body\"\nadded = { version = 2, \
         date = \"2026-02-01\" }\norigin = \"unrecorded\"\ncheck = \"review\"",
        "[R3]\nstate = \"live\"\ncluster = \"Body\"\nadded = { version = 2, \
         date = \"2026-02-01\" }\norigin = \"unrecorded\"\ncheck = \"portable\"\n\
         script = \"checks/todo-item.sh\"",
    );
}

#[test]
fn transfer_portable_rule_copies_absent_accepts_identical_and_refuses_different_script() {
    let transfer = json!({
        "op": "transfer", "standard": "STD-02", "expect_version": 2, "rule": "R1",
        "to": "STD-01", "cluster": "Body", "changelog": "R1 moved to commit messages."
    });

    // Absent in target: copies the script.
    let copied = Canon::new(|dir| prepare_portable_transfer(dir, None));
    let script_bytes = std::fs::read(
        copied
            .dir
            .join("standards/STD-02-todo-comments/checks/todo-item.sh"),
    )
    .unwrap();
    copied.amend(&transfer);
    assert_eq!(
        std::fs::read(
            copied
                .dir
                .join("standards/STD-01-commit-messages/checks/todo-item.sh")
        )
        .unwrap(),
        script_bytes
    );

    // Byte-identical in target: succeeds and keeps the script.
    let identical = Canon::new(|dir| prepare_portable_transfer(dir, Some(&script_bytes)));
    let out = identical.amend(&transfer);
    assert_eq!(out["others"][0]["to_version"], 4);
    assert_eq!(
        std::fs::read(
            identical
                .dir
                .join("standards/STD-01-commit-messages/checks/todo-item.sh")
        )
        .unwrap(),
        script_bytes
    );

    // Different contents in target: refused as script_conflict, writing nothing.
    let different = Canon::new(|dir| prepare_portable_transfer(dir, Some(b"#!/bin/sh\nexit 0\n")));
    let error = different.refused("script_conflict", &transfer);
    let message = error["error"].as_str().unwrap();
    assert!(
        message.contains("STD-01 already holds a different checks/todo-item.sh"),
        "{error}"
    );
    assert!(
        message.contains("rename one script (op change) before the transfer"),
        "{error}"
    );
    assert!(!message.contains("op editorial"), "{error}");
}

#[test]
fn crlf_add_preserves_crlf_in_companion_files() {
    const EDITED: [&str; 6] = [
        "STD-02-todo-comments/STD-02.md",
        "STD-02-todo-comments/rust/rules.md",
        "STD-02-todo-comments/rust/why.md",
        "STD-02-todo-comments/rust/checks.md",
        "STD-02-todo-comments/rust/exemplars.md",
        "STD-02-todo-comments/CHANGELOG.md",
    ];
    fn to_crlf(dir: &Path, file: &str) {
        let path = dir.join("standards").join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains('\r'), "{file} fixture is not LF");
        std::fs::write(&path, text.replace('\n', "\r\n")).unwrap();
    }
    fn assert_crlf(text: &str, file: &str) {
        assert!(
            !text.replace("\r\n", "").contains('\n'),
            "{file} holds a bare LF line ending"
        );
        assert!(text.contains("\r\n"), "{file} holds no CRLF line ending");
    }
    fn assert_lf(text: &str, file: &str) {
        assert!(!text.contains('\r'), "{file} holds a CR line ending");
    }
    fn without_line_containing(text: &str, needle: &str) -> String {
        let start = text
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle:?}"));
        let line_start = text[..start].rfind("\r\n").map_or(0, |at| at + 2);
        let tail = &text[start..];
        let line_end = tail.find("\r\n").map_or(text.len(), |at| start + at + 2);
        format!("{}{}", &text[..line_start], &text[line_end..])
    }
    fn add() -> Value {
        json!({"op": "add", "standard": "STD-02", "expect_version": 2,
        "subgroup": "rust", "realizes": ["R1"], "cluster": "Form",
        "text": "A Rust TODO MUST name its item as `TODO(<id>)`.",
        "why": "One spelling can be searched for.",
        "check": "review-only", "kind": "review", "origin": "direction",
        "exemplar": "`// TODO(item-99): drop this once done.`",
        "changelog": "adds R4 for Rust."})
    }

    let canon = Canon::new(|dir| {
        for file in EDITED {
            to_crlf(dir, file);
        }
    });
    let before: Vec<String> = EDITED.iter().map(|file| canon.read(file)).collect();
    for (file, text) in EDITED.iter().zip(&before) {
        assert_crlf(text, file);
    }
    let out = canon.amend(&add());
    assert_eq!(out["rules"], json!(["R4"]));
    assert_eq!(out["to_version"], 3);
    let after: Vec<String> = EDITED.iter().map(|file| canon.read(file)).collect();
    for (file, text) in EDITED.iter().zip(&after) {
        assert_crlf(text, file);
    }
    let by_name = |file: &str| after[EDITED.iter().position(|name| *name == file).unwrap()].clone();
    assert!(
        by_name("STD-02-todo-comments/rust/why.md")
            .contains("- **R4.** One spelling can be searched for.\r\n")
    );
    assert!(by_name("STD-02-todo-comments/rust/checks.md").contains("| R4 | review-only |\r\n"));
    assert!(
        by_name("STD-02-todo-comments/rust/exemplars.md")
            .contains("- R4 — `// TODO(item-99): drop this once done.`\r\n")
    );
    assert!(by_name("STD-02-todo-comments/CHANGELOG.md").contains("adds R4 for Rust.\r\n"));
    assert!(
        by_name("STD-02-todo-comments/rust/rules.md")
            .contains("- **R4.** A Rust TODO MUST name its item as `TODO(<id>)`.\r\n")
    );
    assert!(by_name("STD-02-todo-comments/STD-02.md").contains("version: 3\r\n"));
    let pairs = [
        (
            "STD-02-todo-comments/rust/why.md",
            "- **R4.** One spelling can be searched for.",
        ),
        (
            "STD-02-todo-comments/rust/checks.md",
            "| R4 | review-only |",
        ),
        (
            "STD-02-todo-comments/rust/exemplars.md",
            "- R4 — `// TODO(item-99): drop this once done.`",
        ),
        (
            "STD-02-todo-comments/rust/rules.md",
            "- **R4.** A Rust TODO MUST name its item as `TODO(<id>)`.",
        ),
        ("STD-02-todo-comments/CHANGELOG.md", "adds R4 for Rust."),
    ];
    for (file, needle) in pairs {
        let at = EDITED.iter().position(|name| *name == file).unwrap();
        assert_eq!(
            without_line_containing(&after[at], needle),
            before[at],
            "{file} changed beyond its new line"
        );
    }

    let plain = Canon::new(|_| {});
    let mut bad = add();
    bad.as_object_mut().unwrap().remove("origin");
    plain.refused("origin_required", &bad);
    let out = plain.amend(&add());
    assert_eq!(out["rules"], json!(["R4"]));
    for file in EDITED {
        assert_lf(&plain.read(file), file);
    }
    assert!(
        plain
            .read("STD-02-todo-comments/rust/why.md")
            .contains("- **R4.** One spelling can be searched for.\n")
    );
}

#[test]
fn provenance_survives_rule_lifecycle_transitions() {
    for target in ["R3", "R5"] {
        for op in ["retire", "merge", "transfer"] {
            let canon = Canon::new(|_| {});
            canon.amend(
                &json!({"op":"split", "standard":"STD-01", "expect_version":3,
                "rule":"R3", "text":"A commit body MUST wrap at 72 columns.",
                "rules":[{"cluster":"Body", "text":"A commit body MUST explain why.",
                    "why":"Readers need intent.", "check":"review-only", "kind":"review",
                    "origin":"direction"}],
                "changelog":"Splits R3."}),
            );
            canon.commit();
            let change = match op {
                "retire" => {
                    json!({"op":op,
                    "standard":"STD-01",
                    "expect_version":4,
                    "rule":target,
                    "text":"No longer needed.",
                    "changelog":"Retires a rule."})
                }
                "merge" => {
                    json!({"op":op,
                    "standard":"STD-01",
                    "expect_version":4,
                    "rule":if target == "R3" {"R5"} else {"R3"},
                    "absorbs":[target],
                    "text":"Combined.",
                    "changelog":"Merges a rule."})
                }
                _ => {
                    json!({"op":op,
                    "standard":"STD-01",
                    "expect_version":4,
                    "rule":target,
                    "to":"STD-02",
                    "cluster":"Form",
                    "changelog":"Transfers a rule."})
                }
            };
            canon.amend(&change);
        }
    }
    for op in ["retire", "merge", "transfer"] {
        let canon = Canon::new(|_| {});
        canon.amend(&json!({"op":"transfer",
                    "standard":"STD-01",
                    "expect_version":3,
                    "rule":"R1",
                    "to":"STD-02",
                    "cluster":"Form",
                    "changelog":"Transfers R1."}));
        canon.commit();
        let change = match op {
            "retire" => {
                json!({"op":op,
                    "standard":"STD-02",
                    "expect_version":3,
                    "rule":"R4",
                    "text":"No longer needed.",
                    "changelog":"Retires R4."})
            }
            "merge" => {
                json!({"op":op,
                    "standard":"STD-02",
                    "expect_version":3,
                    "rule":"R1",
                    "absorbs":["R4"],
                    "text":"Combined.",
                    "changelog":"Merges R4."})
            }
            _ => {
                json!({"op":op,
                    "standard":"STD-02",
                    "expect_version":3,
                    "rule":"R4",
                    "to":"STD-01",
                    "cluster":"Subject",
                    "changelog":"Transfers R4."})
            }
        };
        canon.amend(&change);
    }
}

#[test]
fn place_moves_change_appended_why_addendum_with_its_rule() {
    let canon = Canon::new(|_| {});
    canon.amend(&json!({
        "op": "subgroup",
        "standard": "STD-01",
        "expect_version": 3,
        "subgroup": "rust",
        "action": "create",
        "changelog": "creates the rust subgroup."
    }));
    canon.commit();

    let first_addendum = "#123 exposed this problem.";
    let first_cited = "#123 exposed this problem (qa-addendum-1).";
    canon.amend(&json!({
        "op": "change",
        "standard": "STD-01",
        "expect_version": 3,
        "rule": "R3",
        "text": "A commit body MUST wrap at 72 columns and explain why.",
        "why": first_addendum,
        "refs": ["qa-addendum-1"],
        "changelog": "clarifies R3."
    }));
    canon.commit();

    canon.amend(&json!({
        "op": "place",
        "standard": "STD-01",
        "expect_version": 4,
        "rule": "R3",
        "subgroup": "rust",
        "cluster": "Body",
        "changelog": "moves R3 to rust subgroup."
    }));
    let common_why = canon.read("STD-01-commit-messages/why.md");
    assert!(!common_why.contains("**R3.**"), "{common_why}");
    assert!(
        !common_why.contains("#123 exposed this problem"),
        "{common_why}"
    );
    assert!(!common_why.contains("qa-addendum-1"), "{common_why}");
    assert!(
        common_why.contains("# Why: commit messages"),
        "{common_why}"
    );
    assert!(common_why.contains("- **R1.**"), "{common_why}");
    assert!(common_why.contains("- **R2.**"), "{common_why}");
    assert!(common_why.contains("- **R4.**"), "{common_why}");
    let rust_why = canon.read("STD-01-commit-messages/rust/why.md");
    assert!(rust_why.contains("- **R3.**"), "{rust_why}");
    assert!(rust_why.contains(first_cited), "{rust_why}");
    assert_eq!(
        rust_why.matches("#123 exposed this problem").count(),
        1,
        "{rust_why}"
    );
    assert!(rust_why.contains("# Why:"), "{rust_why}");
    assert!(!rust_why.contains("- **R1.**"), "{rust_why}");
    assert!(!rust_why.contains("- **R2.**"), "{rust_why}");
    assert!(!rust_why.contains("- **R4.**"), "{rust_why}");
    canon.commit();

    let second_addendum = "Second addendum added inside the subgroup.";
    canon.amend(&json!({
        "op": "change",
        "standard": "STD-01",
        "expect_version": 5,
        "rule": "R3",
        "text": "A commit body MUST wrap at 72 columns and explain why it matters.",
        "why": second_addendum,
        "changelog": "clarifies R3 again."
    }));
    canon.commit();

    canon.amend(&json!({
        "op": "place",
        "standard": "STD-01",
        "expect_version": 6,
        "rule": "R3",
        "subgroup": "common",
        "cluster": "Body",
        "changelog": "moves R3 back to common."
    }));
    let rust_why = canon.read("STD-01-commit-messages/rust/why.md");
    assert!(!rust_why.contains("**R3.**"), "{rust_why}");
    assert!(
        !rust_why.contains("#123 exposed this problem"),
        "{rust_why}"
    );
    assert!(!rust_why.contains(second_addendum), "{rust_why}");
    assert!(rust_why.contains("# Why:"), "{rust_why}");
    let common_why = canon.read("STD-01-commit-messages/why.md");
    assert!(common_why.contains("- **R3.**"), "{common_why}");
    assert!(common_why.contains(first_cited), "{common_why}");
    assert_eq!(
        common_why.matches("#123 exposed this problem").count(),
        1,
        "{common_why}"
    );
    assert!(common_why.contains(second_addendum), "{common_why}");
    assert_eq!(
        common_why.matches(second_addendum).count(),
        1,
        "{common_why}"
    );
    assert!(
        common_why.contains("# Why: commit messages"),
        "{common_why}"
    );
    assert!(common_why.contains("- **R1.**"), "{common_why}");
    assert!(common_why.contains("- **R2.**"), "{common_why}");
    assert!(common_why.contains("- **R4.**"), "{common_why}");
}

#[test]
fn convert_moves_change_appended_why_addendum_with_its_rule() {
    let format_one = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../canon-core/tests/fixture/canon"
    );
    let fx = Fixture::new();
    let legacy = fx.elsewhere("legacy-canon");
    copy_dir(Path::new(format_one), &legacy);
    add_format_one(&legacy, WITH_PROFILE, &[1, 2, 3]);
    fx.git(&legacy, &["init", "-q"]);
    fx.git(&legacy, &["add", "-A"]);
    fx.git(&legacy, &["commit", "-qm", "legacy"]);

    let addendum = "Unprefixed addendum for R3.";
    let change = json!({
        "op": "change",
        "standard": "STD-05",
        "expect_version": 1,
        "rule": "R3",
        "text": "A Rust library MUST return a typed error, never a string, and attach context.",
        "why": addendum,
        "refs": ["qa-convert-1"],
        "changelog": "clarifies R3."
    });
    let input = fx.elsewhere("legacy-change.json");
    std::fs::write(&input, change.to_string()).unwrap();
    let amended = fx
        .cmd(&["amend", "--input", input.to_str().unwrap(), "--json"])
        .current_dir(&legacy)
        .output_with_deadline()
        .unwrap();
    assert_eq!(amended.status.code(), Some(0), "{}", text(&amended.stderr));

    let canon = Canon::new(|dir| {
        copy_dir(
            &legacy.join("standards/STD-05-error-handling"),
            &dir.join("standards/STD-05-error-handling"),
        );
    });
    canon.amend(&json!({
        "op": "convert",
        "standard": "STD-05",
        "expect_version": 2,
        "concern": CONCERN,
        "changelog": "converted to format 2."
    }));
    let common_why = canon.read("STD-05-error-handling/why.md");
    assert!(!common_why.contains("**R3.**"), "{common_why}");
    assert!(!common_why.contains(addendum), "{common_why}");
    assert!(!common_why.contains("qa-convert-1"), "{common_why}");
    let rust_why = canon.read("STD-05-error-handling/rust/why.md");
    assert!(rust_why.contains("- **R3.**"), "{rust_why}");
    assert!(
        rust_why.contains("Unprefixed addendum for R3 (qa-convert-1)."),
        "{rust_why}"
    );
}

#[test]
fn editorial_reword_keeps_paragraph_issue_addendum_with_its_rule() {
    let canon = Canon::new(|dir| {
        let why = dir.join("standards/STD-01-commit-messages/why.md");
        std::fs::write(
            &why,
            "# Why: commit messages\n\n\
             **R1.** Longer subjects are cut off by the tools that list history (incident `task-a`).\n\n\
             **R2.** Retired: R4 states it together with the mood.\n\n\
             **R3.** The diff shows what changed; only the message can say why.\n\n\
             **R4.** One form makes history read as a list of instructions (direction `note-b`).\n",
        )
        .unwrap();
    });

    canon.amend(&json!({
        "op": "change",
        "standard": "STD-01",
        "expect_version": 3,
        "rule": "R3",
        "text": "A commit body MUST wrap at 72 columns and explain why.",
        "why": "#123 exposed this problem.",
        "changelog": "clarifies R3."
    }));
    canon.commit();

    let reworded = "The message carries the reason the diff cannot show.";
    canon.amend(&json!({
        "op": "editorial",
        "standard": "STD-01",
        "expect_version": 4,
        "rule": "R3",
        "why": reworded,
        "changelog": "rewords R3."
    }));
    let why = canon.read("STD-01-commit-messages/why.md");
    assert!(why.contains(reworded), "{why}");
    assert!(
        !why.contains("The diff shows what changed; only the message can say why."),
        "{why}"
    );
    assert_eq!(why.matches("#123 exposed this problem").count(), 1, "{why}");
    assert!(why.contains("\n\n#123 exposed this problem."), "{why}");
    assert!(why.contains("**R1.**"), "{why}");
    assert!(why.contains("**R2.**"), "{why}");
    assert!(why.contains("**R4.**"), "{why}");
}

#[test]
fn format_two_books_share_expectation_and_pending_version_checks() {
    let canon = Canon::new(|_| {});

    // HEAD and one pending bump on a format 2 book (`place` twice after creating subgroup).
    canon.amend(&json!({
        "op": "subgroup",
        "standard": "STD-01",
        "expect_version": 3,
        "subgroup": "rust",
        "action": "create",
        "tags": ["rust"],
        "changelog": "creates rust subgroup."
    }));

    let first = canon.amend(&json!({
        "op": "place",
        "standard": "STD-01",
        "expect_version": 3,
        "rule": "R3",
        "subgroup": "rust",
        "cluster": "Body",
        "changelog": "places R3 into rust."
    }));
    assert_eq!(first["from_version"], 3);
    assert_eq!(first["to_version"], 4);
    assert_eq!(first["pending"], false);

    let second = canon.amend(&json!({
        "op": "place",
        "standard": "STD-01",
        "expect_version": 3,
        "rule": "R1",
        "subgroup": "rust",
        "cluster": "Subject",
        "changelog": "places R1 into rust."
    }));
    assert_eq!(second["from_version"], 3);
    assert_eq!(second["to_version"], 4);
    assert_eq!(second["pending"], true);

    // Secondary book skips expectation comparison (`None`) while still
    // joining its uncommitted pending bump.
    let transferred = canon.amend(&json!({
        "op": "transfer",
        "standard": "STD-02",
        "expect_version": 2,
        "rule": "R2",
        "to": "STD-01",
        "cluster": "Subject",
        "changelog": "transfers R2 to STD-01."
    }));
    assert_eq!(transferred["from_version"], 2);
    assert_eq!(transferred["to_version"], 3);
    assert_eq!(transferred["pending"], false);
    assert_eq!(transferred["others"][0]["standard"], "STD-01");
    assert_eq!(transferred["others"][0]["from_version"], 3);
    assert_eq!(transferred["others"][0]["to_version"], 4);
    canon.commit();

    // After commit, STD-02 is at HEAD 3 and STD-01 is at HEAD 4.
    let std02_path = canon.dir.join("standards/STD-02-todo-comments/STD-02.md");
    let std02_head = std::fs::read_to_string(&std02_path).unwrap();

    // Stale expectation is refused with `version_conflict`.
    let stale = canon.refused(
        "version_conflict",
        &json!({
            "op": "place",
            "standard": "STD-02",
            "expect_version": 2,
            "rule": "R1",
            "subgroup": "rust",
            "cluster": "Comments",
            "changelog": "stale."
        }),
    );
    assert!(
        stale["error"]
            .as_str()
            .unwrap()
            .contains("STD-02 is at version 3 at HEAD, not 2"),
        "{stale}"
    );

    // Invalid working versions (`head + 2` and `none`) are refused intact.
    std::fs::write(
        &std02_path,
        std02_head.replacen("version: 3", "version: 5", 1),
    )
    .unwrap();
    let ahead_err = canon.refused(
        "pending_version_invalid",
        &json!({
            "op": "place",
            "standard": "STD-02",
            "expect_version": 3,
            "rule": "R1",
            "subgroup": "rust",
            "cluster": "Comments",
            "changelog": "two ahead."
        }),
    );
    assert!(
        ahead_err["error"]
            .as_str()
            .unwrap()
            .contains("at version 5 over 3 at HEAD"),
        "{ahead_err}"
    );

    // `version_conflict` precedes working-version validation.
    canon.refused(
        "version_conflict",
        &json!({
            "op": "place",
            "standard": "STD-02",
            "expect_version": 2,
            "rule": "R1",
            "subgroup": "rust",
            "cluster": "Comments",
            "changelog": "stale beats ahead."
        }),
    );

    // Secondary book still checks pending working version when expectation is skipped.
    canon.refused(
        "pending_version_invalid",
        &json!({
            "op": "transfer",
            "standard": "STD-01",
            "expect_version": 4,
            "rule": "R1",
            "to": "STD-02",
            "cluster": "Comments",
            "changelog": "secondary invalid working version."
        }),
    );

    // Working version `none` is reported with exact spelling.
    std::fs::write(
        &std02_path,
        std02_head.replacen("version: 3", "version: 0", 1),
    )
    .unwrap();
    let none_err = canon.refused(
        "pending_version_invalid",
        &json!({
            "op": "place",
            "standard": "STD-02",
            "expect_version": 3,
            "rule": "R1",
            "subgroup": "rust",
            "cluster": "Comments",
            "changelog": "none version."
        }),
    );
    assert!(
        none_err["error"]
            .as_str()
            .unwrap()
            .contains("at version none over 3 at HEAD"),
        "{none_err}"
    );

    // Missing working-tree file is refused after expectation check.
    std::fs::remove_file(&std02_path).unwrap();
    canon.refused(
        "version_conflict",
        &json!({
            "op": "place",
            "standard": "STD-02",
            "expect_version": 2,
            "rule": "R1",
            "subgroup": "rust",
            "cluster": "Comments",
            "changelog": "stale beats missing file."
        }),
    );
    canon.refused(
        "canon_invalid",
        &json!({
            "op": "place",
            "standard": "STD-02",
            "expect_version": 3,
            "rule": "R1",
            "subgroup": "rust",
            "cluster": "Comments",
            "changelog": "missing file after expectation."
        }),
    );
}

#[test]
fn exhausted_book_rejects_mismatched_working_version() {
    let canon = Canon::new(|dir| {
        edit(
            &dir.join("standards/STD-02-todo-comments/STD-02.md"),
            "version: 2",
            &format!("version: {}", u32::MAX),
        );
    });
    let main = canon.dir.join("standards/STD-02-todo-comments/STD-02.md");
    edit(&main, &format!("version: {}", u32::MAX), "version: 2");
    canon.refused(
        "pending_version_invalid",
        &json!({"op": "place", "standard": "STD-02",
        "expect_version": u32::MAX, "rule": "R2", "subgroup": "rust", "changelog": "moves R2."}),
    );
}

#[test]
fn book_version_limit_refuses_bumps_but_allows_reclassifying() {
    let canon = Canon::new(|dir| {
        edit(
            &dir.join("standards/STD-02-todo-comments/STD-02.md"),
            "version: 2",
            &format!("version: {}", u32::MAX - 1),
        );
    });
    let mut change = json!({"op": "place", "standard": "STD-02", "expect_version": u32::MAX - 1,
        "rule": "R2", "subgroup": "rust", "changelog": "moves R2."});
    let out = canon.amend(&change);
    assert_eq!(out["to_version"], u32::MAX);
    let joined = canon.amend(&json!({"op": "place", "standard": "STD-02",
        "expect_version": u32::MAX - 1, "rule": "R2", "subgroup": "common",
        "changelog": "moves R2 back."}));
    assert_eq!(joined["to_version"], u32::MAX);
    assert_eq!(joined["pending"], true);
    canon.commit();
    change["expect_version"] = json!(u32::MAX);
    change["subgroup"] = json!("rust");
    change["cluster"] = json!("Form");
    canon.refused("version_exhausted", &change);
    canon.refused(
        "version_exhausted",
        &json!({"op": "transfer", "standard": "STD-01",
        "expect_version": 3, "rule": "R1", "to": "STD-02", "cluster": "Form",
        "changelog": "transfers R1."}),
    );
    let out = canon.amend(
        &json!({"op": "place", "standard": "STD-02", "expect_version": u32::MAX,
        "rule": "R2", "cluster": "Comments", "changelog": "files R2."}),
    );
    assert_eq!(out["to_version"], u32::MAX);
}

#[test]
fn exhausted_principles_rejects_mismatched_working_version() {
    let canon = Canon::new(|dir| {
        edit(
            &dir.join("standards/principles/principles.md"),
            "version: 2",
            &format!("version: {}", u32::MAX),
        );
    });
    let file = canon.dir.join("standards/principles/principles.md");
    edit(&file, &format!("version: {}", u32::MAX), "version: 2");
    let change = json!({
        "op": "principle",
        "action": "add",
        "expect_version": u32::MAX,
        "title": "Say less",
        "text": "Keep rules short.",
        "changelog": "adds CP-5."
    });
    canon.refused("pending_version_invalid", &change);
    edit(&file, "version: 2", "version: 0");
    canon.refused("pending_version_invalid", &change);
}

#[test]
fn principles_version_limit_joins_pending_and_refuses_when_exhausted() {
    let canon = Canon::new(|dir| {
        edit(
            &dir.join("standards/principles/principles.md"),
            "version: 2",
            &format!("version: {}", u32::MAX - 1),
        );
    });
    let out = canon.amend(&json!({
        "op": "principle",
        "action": "add",
        "expect_version": u32::MAX - 1,
        "title": "Say less",
        "text": "Keep rules short.",
        "changelog": "adds CP-5."
    }));
    assert_eq!(out["to_version"], u32::MAX);
    assert_eq!(out["pending"], false);

    let joined = canon.amend(&json!({
        "op": "principle",
        "action": "reword",
        "expect_version": u32::MAX - 1,
        "principle": "CP-5",
        "text": "Keep rules concise.",
        "changelog": "rewords CP-5."
    }));
    assert_eq!(joined["to_version"], u32::MAX);
    assert_eq!(joined["pending"], true);

    canon.commit();
    canon.refused(
        "version_exhausted",
        &json!({
            "op": "principle",
            "action": "add",
            "expect_version": u32::MAX,
            "title": "Be clear",
            "text": "Write plainly.",
            "changelog": "adds CP-6."
        }),
    );
    canon.refused(
        "version_exhausted",
        &json!({
            "op": "principle",
            "action": "reword",
            "expect_version": u32::MAX,
            "principle": "CP-5",
            "text": "Keep rules brief.",
            "changelog": "rewords CP-5 again."
        }),
    );
}

#[test]
fn principle_add_refuses_when_the_largest_id_is_used() {
    let add = || {
        json!({"op": "principle", "action": "add", "expect_version": 2,
            "title": "New principle", "text": "New text.",
            "changelog": "Adds a principle."})
    };
    let live = Canon::new(|dir| {
        edit(
            &dir.join("standards/principles/principles.md"),
            "- **CP-4.",
            "- **CP-4294967295.",
        );
    });
    let error = live.refused("principle_ids_exhausted", &add());
    assert!(
        error["error"].as_str().unwrap().contains("CP-4294967295"),
        "{error}"
    );
    let mut named = add();
    named["principle"] = json!("CP-5");
    let error = live.refused("principle_ids_exhausted", &named);
    assert!(
        !error["error"].as_str().unwrap().contains("CP-0"),
        "{error}"
    );
    let out = live.amend(&json!({"op": "principle", "action": "reword",
        "expect_version": 2, "principle": "CP-1",
        "text": "A change says why it is made, plainly.",
        "changelog": "rewords CP-1."}));
    assert_eq!(out["rules"], json!(["CP-1"]));
    assert_eq!(out["to_version"], 3);

    let retired = Canon::new(|dir| {
        edit(
            &dir.join("standards/principles/principles.md"),
            "- **CP-2. Short subjects.**",
            "- **CP-4294967295. Short subjects.**",
        );
    });
    let error = retired.refused("principle_ids_exhausted", &add());
    assert!(
        error["error"].as_str().unwrap().contains("CP-4294967295"),
        "{error}"
    );
}

#[test]
fn stale_index_lint_names_editorial_amend_and_editorial_amend_repairs_it() {
    let stale_cases = [
        ("changed line", "- R1 · ", "- R1 · stale · ", "at line "),
        (
            "missing header",
            "<!-- canon index generator 4:",
            "not an index <!-- ",
            "at line 1:",
        ),
    ];
    for (label, from, to, location) in stale_cases {
        let canon = Canon::new(|dir| {
            let path = dir.join("standards/STD-02-todo-comments/INDEX.md");
            let fresh = std::fs::read_to_string(&path).unwrap();
            let stale = fresh.replacen(from, to, 1);
            assert_ne!(stale, fresh, "{label}");
            std::fs::write(&path, stale).unwrap();
        });
        let fresh_index = Canon::new(|_| {}).read("STD-02-todo-comments/INDEX.md");
        let lint = canon.run(&["lint", "--json"]);
        let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
        let problems: Vec<&str> = report["problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|problem| problem["code"] == "index_stale")
            .map(|problem| problem["message"].as_str().unwrap())
            .collect();
        assert_eq!(problems.len(), 1, "{label}: {problems:?}");
        assert!(problems[0].contains(location), "{label}: {problems:?}");
        assert!(
            problems[0].contains("canon amend --input <FILE>"),
            "{label}: {problems:?}"
        );
        assert!(!problems[0].contains("reindex"), "{label}: {problems:?}");

        let amended = canon.amend(&json!({
            "op": "editorial",
            "standard": "STD-02",
            "expect_version": 2,
            "binds": { "tags": [], "globs": ["src/**"] },
            "changelog": "Regenerate stale INDEX.md."
        }));
        assert_eq!(amended["from_version"], 2, "{label}: {amended}");
        assert_eq!(amended["to_version"], 2, "{label}: {amended}");
        assert_eq!(
            canon.read("STD-02-todo-comments/INDEX.md"),
            fresh_index,
            "{label}"
        );
    }

    let missing_newline = Canon::new(|dir| {
        let path = dir.join("standards/STD-02-todo-comments/INDEX.md");
        let fresh = std::fs::read_to_string(&path).unwrap();
        let bare = fresh.strip_suffix('\n').unwrap().to_owned();
        std::fs::write(&path, bare).unwrap();
    });
    let lint = missing_newline.run(&["lint", "--json"]);
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let problems: Vec<&str> = report["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|problem| problem["code"] == "index_stale")
        .map(|problem| problem["message"].as_str().unwrap())
        .collect();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("followed by a line break")
            && problems[0].contains("with no line break"),
        "{problems:?}"
    );
    assert!(
        problems[0].contains("canon amend --input <FILE>"),
        "{problems:?}"
    );
    missing_newline.refused(
        "invalid_input",
        &json!({
            "op": "editorial",
            "standard": "STD-02",
            "expect_version": 2,
            "changelog": "Regenerate stale INDEX.md."
        }),
    );
    missing_newline.amend(&json!({
        "op": "editorial",
        "standard": "STD-02",
        "expect_version": 2,
        "binds": { "tags": [], "globs": ["src/**"] },
        "changelog": "Regenerate stale INDEX.md."
    }));
}

/// Give `STD-01` of the fixture canon `number` in place of `from`, in its
/// text and its `rules.toml`.
fn renumber_by_hand(dir: &Path, from: &str, number: u32) {
    let standard = dir.join("standards/STD-01-commit-messages");
    let letter = &from[..1];
    edit(
        &standard.join("STD-01.md"),
        &format!("**{from}.**"),
        &format!("**{letter}{number}.**"),
    );
    edit(
        &standard.join("rules.toml"),
        &format!("[{from}]"),
        &format!("[{letter}{number}]"),
    );
}

/// Reserve `number` in `rules.toml` while removing its prose bullet.
fn reserve_index_number_without_bullet(dir: &Path, from: &str, number: u32) {
    let standard = dir.join("standards/STD-01-commit-messages");
    edit(
        &standard.join("STD-01.md"),
        "- **R4.** The subject line MUST be in the imperative mood and MUST NOT end with a period.\n",
        "",
    );
    edit(
        &standard.join("rules.toml"),
        &format!("[{from}]"),
        &format!("[R{number}]"),
    );
}

#[test]
fn a_new_rule_is_refused_when_the_largest_number_is_used() {
    let canon = Canon::new(|dir| renumber_by_hand(dir, "R4", u32::MAX));
    let add = json!({"op": "add", "standard": "STD-01", "expect_version": 3,
        "cluster": "Body", "text": "A body MUST wrap.", "why": "It is read in a terminal.",
        "check": "review-only", "kind": "review", "origin": "direction",
        "changelog": "adds a rule."});
    let split = json!({"op": "split", "standard": "STD-01", "expect_version": 3,
        "rule": "R1", "text": "A subject MUST be short.",
        "rules": [{"text": "A subject MUST be one line.", "why": "Logs show one line.",
            "check": "review-only", "kind": "review", "origin": "direction"}],
        "changelog": "R1 split."});
    let transfer = json!({"op": "transfer", "standard": "STD-02", "expect_version": 2,
        "rule": "R2", "to": "STD-01", "cluster": "Body", "changelog": "R2 moved."});
    for change in [&add, &split, &transfer] {
        let error = canon.refused("rule_number_exhausted", change);
        let message = error["error"].as_str().unwrap();
        assert!(message.contains("R4294967295"), "{error}");
    }

    // An explicit number keeps the refusal it has below the limit; R2 is
    // retired and no rule holds R4.
    for (rule, code) in [
        ("R1", "rule_exists"),
        ("R2", "rule_retired"),
        ("R4", "rule_number_used"),
    ] {
        let mut named = add.clone();
        named["rule"] = json!(rule);
        let error = canon.refused(code, &named);
        let message = error["error"].as_str().unwrap();
        assert!(!message.contains("R0"), "{error}");
        assert!(!message.contains("next free"), "{error}");
    }
}

#[test]
fn an_index_only_maximum_rule_number_exhausts_add_split_and_transfer() {
    let canon = Canon::new(|dir| reserve_index_number_without_bullet(dir, "R4", u32::MAX));
    let lint = canon.run(&["lint", "--json"]);
    let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let missing_bullet: Vec<&Value> = report["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|problem| {
            problem["code"] == "index_extra"
                && problem["message"].as_str().unwrap().contains("R4294967295")
        })
        .collect();
    assert_eq!(missing_bullet.len(), 1, "{missing_bullet:?}");

    let add = json!({"op": "add", "standard": "STD-01", "expect_version": 3,
        "cluster": "Body", "text": "A body MUST wrap.", "why": "It is read in a terminal.",
        "check": "review-only", "kind": "review", "origin": "direction",
        "changelog": "adds a rule."});
    let split = json!({"op": "split", "standard": "STD-01", "expect_version": 3,
        "rule": "R1", "text": "A subject MUST be short.",
        "rules": [{"text": "A subject MUST be one line.", "why": "Logs show one line.",
            "check": "review-only", "kind": "review", "origin": "direction"}],
        "changelog": "R1 split."});
    let transfer = json!({"op": "transfer", "standard": "STD-02", "expect_version": 2,
        "rule": "R2", "to": "STD-01", "cluster": "Body", "changelog": "R2 moved."});
    for change in [&add, &split, &transfer] {
        let error = canon.refused("rule_number_exhausted", change);
        assert!(
            error["error"].as_str().unwrap().contains("R4294967295"),
            "{error}"
        );
    }

    for (rule, code) in [
        ("R1", "rule_exists"),
        ("R2", "rule_retired"),
        ("R4", "rule_number_used"),
    ] {
        let mut named = add.clone();
        named["rule"] = json!(rule);
        let error = canon.refused(code, &named);
        let message = error["error"].as_str().unwrap();
        assert!(!message.contains("R0"), "{error}");
        assert!(!message.contains("next free"), "{error}");
    }
}

#[test]
fn an_index_only_rule_number_below_the_limit_cannot_be_reused() {
    let canon = Canon::new(|dir| reserve_index_number_without_bullet(dir, "R4", 4));
    let add = json!({"op": "add", "standard": "STD-01", "expect_version": 3,
        "rule": "R4", "cluster": "Subject", "text": "A subject MUST stay clear.",
        "why": "Readers need a clear subject.", "check": "review-only",
        "kind": "review", "origin": "direction", "changelog": "adds a rule."});
    canon.refused("rule_number_used", &add);
}

#[test]
fn a_standards_own_principle_limit_refuses_only_a_new_number() {
    let canon = Canon::new(|dir| renumber_by_hand(dir, "P1", u32::MAX));
    for principle in ["next", "P1", "P4294967295"] {
        let error = canon.refused(
            "principle_number_exhausted",
            &json!({"op": "add", "standard": "STD-01", "expect_version": 3,
                "principle": principle, "text": "A commit is one change.",
                "changelog": "adds a principle."}),
        );
        let message = error["error"].as_str().unwrap();
        assert!(message.contains("P4294967295"), "{error}");
        assert!(!message.contains("P0"), "{error}");
    }

    // Changing and retiring allocate no number. The gap below the largest
    // number stands, so the canon is not lint-clean before or after.
    let file = "STD-01-commit-messages/STD-01.md";
    let amend = |change: Value| -> Value {
        let out = canon.amend_raw(&change);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let lint = canon.run(&["lint", "--json"]);
        let report: Value = serde_json::from_slice(&lint.stdout).unwrap();
        let problems = report["problems"].as_array().unwrap();
        assert!(
            problems.iter().all(|problem| problem["code"] == "rule_gap"),
            "{problems:?}"
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let out = amend(
        json!({"op": "change", "standard": "STD-01", "expect_version": 3,
        "principle": "P4294967295", "text": "History is read often.",
        "changelog": "rewords a principle."}),
    );
    assert_eq!(out["rules"], json!(["P4294967295"]));
    assert!(
        canon
            .read(file)
            .contains("- **P4294967295.** History is read often.\n")
    );
    canon.commit();
    let out = amend(
        json!({"op": "retire", "standard": "STD-01", "expect_version": 4,
        "principle": "P4294967295", "changelog": "retires a principle."}),
    );
    assert_eq!(out["rules"], json!(["P4294967295"]));
    assert!(
        canon
            .read(file)
            .contains("- **P4294967295.** *Retired in v5.*")
    );
}

#[test]
fn a_principle_gap_below_the_limit_still_refuses_a_change() {
    let canon = Canon::new(|dir| renumber_by_hand(dir, "P1", 5));
    for op in ["change", "retire"] {
        canon.refused(
            "canon_invalid",
            &json!({"op": op, "standard": "STD-01", "expect_version": 3,
                "principle": "P5", "text": "History is read often.",
                "changelog": "rewords a principle."}),
        );
    }
}

/// Move rule `from` to `number` in the text, the index and the prose, so the
/// missing number is a rule gap and the new number still has its entries.
fn renumber_rule(dir: &Path, from: &str, number: u32) {
    let standard = dir.join("standards/STD-01-commit-messages");
    let letter = &from[..1];
    let next = format!("{letter}{number}");
    edit(
        &standard.join("STD-01.md"),
        &format!("**{from}.**"),
        &format!("**{next}.**"),
    );
    edit(
        &standard.join("rules.toml"),
        &format!("[{from}]"),
        &format!("[{next}]"),
    );
    edit(
        &standard.join("why.md"),
        &format!("**{from}.**"),
        &format!("**{next}.**"),
    );
    edit(
        &standard.join("checks.md"),
        &format!("| {from} |"),
        &format!("| {next} |"),
    );
}

#[test]
fn an_existing_rule_gap_refuses_a_principle_change_at_the_number_limit() {
    let canon = Canon::new(|dir| {
        renumber_by_hand(dir, "P1", u32::MAX);
        renumber_rule(dir, "R1", 5);
    });
    let error = canon.refused(
        "canon_invalid",
        &json!({"op": "change", "standard": "STD-01", "expect_version": 3,
            "principle": "P4294967295", "text": "History is read often.",
            "changelog": "rewords a principle."}),
    );
    let message = error["error"].as_str().unwrap();
    assert!(message.contains("R1 is not defined"), "{error}");
    assert!(
        !canon
            .read("STD-01-commit-messages/STD-01.md")
            .contains("History is read often."),
        "a refused change wrote"
    );
}

#[test]
fn principle_initial_v1_joins_pending_and_refuses_missing_or_invalid_version() {
    let canon = Canon::new(|dir| {
        std::fs::remove_dir_all(dir.join("standards/principles")).unwrap();
    });
    let first = canon.amend(&json!({
        "op": "principle", "action": "add", "expect_version": 0,
        "title": "State intent", "text": "Each rule states its intent.",
        "changelog": "adds CP-1."
    }));
    assert_eq!(first["from_version"], 0);
    assert_eq!(first["to_version"], 1);
    assert_eq!(first["pending"], false);
    assert_eq!(first["rules"], json!(["CP-1"]));

    let second = canon.amend(&json!({
        "op": "principle", "action": "add", "expect_version": 0,
        "title": "Stay small", "text": "Each rule stays focused.",
        "changelog": "adds CP-2."
    }));
    assert_eq!(second["from_version"], 0);
    assert_eq!(second["to_version"], 1);
    assert_eq!(second["pending"], true);
    assert_eq!(second["rules"], json!(["CP-2"]));

    let reword = canon.amend(&json!({
        "op": "principle", "action": "reword", "expect_version": 0,
        "principle": "CP-1", "text": "Each rule states its intent clearly.",
        "changelog": "rewords CP-1."
    }));
    assert_eq!(reword["from_version"], 0);
    assert_eq!(reword["to_version"], 1);
    assert_eq!(reword["pending"], true);
    let log = canon.read("principles/CHANGELOG.md");
    assert_eq!(log.matches("- **v1 (").count(), 1, "{log}");
    assert!(log.contains("  - adds CP-2."), "{log}");
    assert!(log.contains("  - rewords CP-1."), "{log}");

    for bad_version in ["", "version: 0\n", "version: abc\n"] {
        let broken = Canon::new(|dir| {
            std::fs::remove_dir_all(dir.join("standards/principles")).unwrap();
        });
        let dir = broken.dir.join("standards/principles");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("principles.md"),
            format!(
                "---\ntitle: Canon principles\n{bad_version}status: active\n---\n\n\
                 # Canon principles\n\n## Principles\n"
            ),
        )
        .unwrap();
        broken.refused(
            "pending_version_invalid",
            &json!({
                "op": "principle", "action": "add", "expect_version": 0,
                "title": "State intent", "text": "Each rule states its intent.",
                "changelog": "adds CP-1."
            }),
        );
    }
}

#[test]
fn renumber_refuses_pending_and_zero_until_and_rewrites_quoted_crlf_successor() {
    let pending = Canon::new(before_the_renumbering);
    pending.amend(&json!({
        "op": "change", "standard": "STD-11", "expect_version": 2, "rule": "R1",
        "text": "A TODO MUST name its owner.", "changelog": "pending edit."
    }));
    let error = pending.refused("pending_version_invalid", &renumber(None));
    // The refusal names the renumber condition the amend reference's
    // general entry and Renumber section describe.
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|message| message.contains("holds an uncommitted bump")
                && message.contains("commit or revert it before renumbering")),
        "{error}"
    );

    let zero_until = Canon::new(before_the_renumbering);
    let mut bad = renumber(None);
    bad["until"] = json!({"STD-08": 0});
    zero_until.refused("invalid_input", &bad);

    for quote in ['"', '\''] {
        let canon = Canon::new(|dir| {
            before_the_renumbering(dir);
            let main = dir.join("standards/STD-01-commit-messages/STD-01.md");
            let text = std::fs::read_to_string(&main)
                .unwrap()
                .replace(
                    "status: active\n",
                    &format!("status: deprecated\nsuccessor: {quote}STD-11{quote}\n"),
                )
                .replace('\n', "\r\n");
            std::fs::write(&main, text).unwrap();
        });
        let out = canon.amend(&renumber(None));
        assert_eq!(out["others"][0]["from_version"], 2);
        assert_eq!(out["others"][0]["to_version"], 5);
        let main = canon.read("STD-01-commit-messages/STD-01.md");
        assert!(
            main.contains(&format!("successor: {quote}STD-08{quote}\r\n")),
            "{main:?}"
        );
    }
}

#[test]
fn subgroup_create_refuses_multiline_and_padded_tags() {
    let canon = Canon::new(|_| {});
    for tags in [json!(["rust\nfoo:bar"]), json!([" rust "])] {
        canon.refused(
            "invalid_input",
            &json!({
                "op": "subgroup", "standard": "STD-01", "expect_version": 3,
                "subgroup": "rust", "action": "create", "tags": tags,
                "changelog": "creates rust subgroup."
            }),
        );
    }
}

#[test]
fn transfer_portable_rule_refuses_non_utf8_and_non_regular_destination_script() {
    let transfer = json!({
        "op": "transfer", "standard": "STD-02", "expect_version": 2, "rule": "R1",
        "to": "STD-01", "cluster": "Body", "changelog": "R1 moved to commit messages."
    });

    let non_utf8 = Canon::new(|dir| prepare_portable_transfer(dir, Some(b"\xff\xfe\x00")));
    non_utf8.refused("script_conflict", &transfer);
    assert_eq!(
        std::fs::read(
            non_utf8
                .dir
                .join("standards/STD-01-commit-messages/checks/todo-item.sh")
        )
        .unwrap(),
        b"\xff\xfe\x00"
    );

    let symlinked = Canon::new(|dir| {
        prepare_portable_transfer(dir, None);
        let checks = dir.join("standards/STD-01-commit-messages/checks");
        std::fs::create_dir_all(&checks).unwrap();
        let target = dir.join("other.sh");
        std::fs::write(&target, b"#!/bin/sh\nexit 0\n").unwrap();
        std::os::unix::fs::symlink(&target, checks.join("todo-item.sh")).unwrap();
    });
    symlinked.refused("script_conflict", &transfer);
    assert!(
        std::fs::symlink_metadata(
            symlinked
                .dir
                .join("standards/STD-01-commit-messages/checks/todo-item.sh")
        )
        .unwrap()
        .file_type()
        .is_symlink()
    );
}

#[test]
fn inbox_draft_enforces_amend_shape_checks() {
    let canon = Canon::new(|_| {});
    let gap = canon.run(&[
        "gap",
        "--miss",
        "--rule",
        "STD-01@1 R1",
        "--text",
        "shape check",
        "--json",
    ]);
    assert_eq!(gap.status.code(), Some(0), "{}", text(&gap.stderr));

    for change in [
        json!({
            "op": "create", "slug": "bad-tags", "title": "Bad tags",
            "summary": "Bad tags.", "changelog": "c.", "tags": ["rust\nfoo:bar"],
            "rules": [{"text": "A.", "why": "W.", "check": "review-only",
                "kind": "review", "origin": "direction"}]
        }),
        json!({
            "op": "create", "slug": "bad-field", "title": "Bad field",
            "summary": "Bad field.", "changelog": "c.", "subgroup": "rust",
            "rules": [{"text": "A.", "why": "W.", "check": "review-only",
                "kind": "review", "origin": "direction"}]
        }),
        json!({
            "op": "subgroup", "standard": "STD-01", "expect_version": 3,
            "subgroup": "rust", "action": "create", "tags": [" rust "],
            "changelog": "c."
        }),
        json!({
            "op": "split", "standard": "STD-01", "expect_version": 3,
            "rule": "R1", "text": "Original.", "changelog": "c.",
            "rules": [{"text": "Split.", "why": "W.", "check": "review-only",
                "kind": "review", "origin": "direction", "script": "checks/a.sh\nbad"}]
        }),
        json!({
            "op": "split", "standard": "STD-01", "expect_version": 3,
            "rule": "R1", "text": "Original.", "changelog": "c.",
            "rules": [{"text": "Split.", "why": "W.", "check": "review-only",
                "kind": "review", "origin": "direction", "refs": [" ref "]}]
        }),
        json!({
            "op": "add", "standard": "bad-id", "expect_version": 3,
            "principle": "next", "text": "Principle.", "changelog": "c."
        }),
        json!({
            "op": "add", "standard": "STD-01", "expect_version": 3,
            "subgroup": "common", "principle": "next", "text": "Principle.", "changelog": "c."
        }),
        json!({
            "op": "renumber", "map": {"STD-02": "STD-08"}, "until": {"STD-08": 0},
            "changelog": "c."
        }),
    ] {
        let input = canon.fx.elsewhere("draft.json");
        std::fs::write(&input, change.to_string()).unwrap();
        let out = canon.run(&[
            "inbox",
            "draft",
            "1",
            "--input",
            input.to_str().unwrap(),
            "--json",
        ]);
        assert_ne!(out.status.code(), Some(0), "{change} was accepted");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "invalid_input", "{change}: {error}");
    }
}
