//! `canon amend` through the built binary, on a frozen format 1 copy of
//! ten standards (`tests/fixture/amend/`, never this repository's
//! `docs/standards`, which a sync re-vendors in a newer layout), committed:
//! STD-01 (a newest-first changelog, a three-column `checks.md`), STD-03 (paragraph
//! reasons in `why.md`) and STD-11 (an oldest-first changelog, `##` cluster
//! sections in `why.md`), plus the format's `_template/`. Each test builds
//! its own copy. Versions are read from the copy, never hard-coded.
//!
//! The cases port the fixtures of the Python `standards.amend` tests, except
//! where docs/design/0-canon/2_design.md §4 names a change: `add` and `create`
//! need an origin and a check kind, `refs` replace the task, friction and
//! scribe citations, and `source` is written into the changelog entry.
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
    reason = "a test builds a canon on disk and reads what the binary wrote"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{Fixture, copy_dir, text};

/// The frozen standards, each with its `rules.toml`, the canon is built from.
/// They do not follow `docs/standards`: a sync of the canon re-vendors that
/// in the newest layout.
const STANDARDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/amend/standards");

/// The declaration that names them.
const DECLARATION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixture/amend/canon.toml"
);

/// The format's template, as `canon init` writes it.
const TEMPLATE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../canon-core/tests/fixture/canon/standards/_template"
);

/// The three standards whose files take the three forms.
const FORMS: [&str; 3] = ["STD-11", "STD-01", "STD-03"];

/// The four files every rule op changes.
const FOUR: [&str; 4] = ["main", "why.md", "checks.md", "CHANGELOG.md"];

/// A canon on disk, committed, and the fixture around it.
struct Canon {
    fx: Fixture,
    dir: PathBuf,
}

impl Canon {
    /// The frozen standards and the template under `docs/standards/`, with
    /// the declaration, committed.
    fn new() -> Self {
        let fx = Fixture::new();
        let dir = fx.elsewhere("umbrella");
        let standards = dir.join("docs/standards");
        std::fs::create_dir_all(&standards).unwrap();
        copy_dir(Path::new(STANDARDS), &standards);
        std::fs::copy(DECLARATION, dir.join("canon.toml")).unwrap();
        let canon = Self { fx, dir };
        copy_dir(Path::new(TEMPLATE), &standards.join("_template"));
        canon.fx.git(&canon.dir, &["init", "-q"]);
        canon.fx.serve("https://example.invalid/canon", &canon.dir);
        canon.commit("canon");
        canon
    }

    /// The binary with `args`, run in the canon's root.
    fn run(&self, args: &[&str]) -> Output {
        let mut cmd = self.fx.cmd(args);
        cmd.current_dir(&self.dir);
        cmd.output().unwrap()
    }

    /// `amend` with `change` as its input file, `--json`.
    fn amend_raw(&self, change: &Value) -> Output {
        let input = self.fx.elsewhere("change.json");
        std::fs::write(&input, change.to_string()).unwrap();
        self.run(&["amend", "--input", input.to_str().unwrap(), "--json"])
    }

    /// `amend` with `change`, `expect_version` filled from `HEAD` when the
    /// change names a standard and leaves it out; it must succeed.
    fn amend(&self, change: Value) -> Value {
        let change = self.expecting(change);
        let out = self.amend_raw(&change);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{change}: {}",
            text(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// `change` refused with `code`, leaving the working tree, `HEAD` and
    /// the index as they were; returns the error object.
    fn refused(&self, code: &str, change: Value) -> Value {
        let change = self.expecting(change);
        let before = (self.files(), self.git_state());
        let out = self.amend_raw(&change);
        assert_ne!(out.status.code(), Some(0), "{change} was not refused");
        let error: Value = serde_json::from_slice(&out.stderr)
            .unwrap_or_else(|_| panic!("{change}: {}", text(&out.stderr)));
        assert_eq!(error["code"], code, "{change}: {error}");
        assert!(
            (self.files(), self.git_state()) == before,
            "{change}: a refusal wrote to the tree"
        );
        error
    }

    /// `change` with `expect_version` from `HEAD`, unless it has one, is a
    /// `create`, or names no standard.
    fn expecting(&self, change: Value) -> Value {
        let mut change = change;
        let wanted = change["standard"].as_str().map(str::to_owned);
        if change.get("expect_version").is_none()
            && change["op"] != "create"
            && let Some(id) = wanted
        {
            let version = self.head_version(&id).unwrap_or(0);
            change["expect_version"] = json!(version);
        }
        change
    }

    /// The directory of standard `id`.
    fn standard_dir(&self, id: &str) -> PathBuf {
        let standards = self.dir.join("docs/standards");
        std::fs::read_dir(&standards)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("{id}-"))
            })
            .unwrap_or_else(|| panic!("no directory for {id}"))
    }

    /// A file of standard `id`; `main` for `STD-nn.md`.
    fn read(&self, id: &str, file: &str) -> String {
        let file = if file == "main" {
            format!("{id}.md")
        } else {
            file.to_owned()
        };
        std::fs::read_to_string(self.standard_dir(id).join(file)).unwrap()
    }

    /// Overwrite a file of standard `id`; `main` for `STD-nn.md`.
    fn write(&self, id: &str, file: &str, content: &str) {
        let file = if file == "main" {
            format!("{id}.md")
        } else {
            file.to_owned()
        };
        std::fs::write(self.standard_dir(id).join(file), content).unwrap();
    }

    /// The working tree's version of `id`.
    fn version(&self, id: &str) -> u32 {
        field(&self.read(id, "main"), "version").parse().unwrap()
    }

    /// The version of `id` at `HEAD`, `None` when it is not committed.
    fn head_version(&self, id: &str) -> Option<u32> {
        let dir = self.standard_dir(id);
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let out = self
            .fx
            .command("git")
            .arg("-C")
            .arg(&self.dir)
            .args(["show", &format!("HEAD:docs/standards/{name}/{id}.md")])
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| field(&text(&out.stdout), "version").parse().unwrap())
    }

    /// Commit everything.
    fn commit(&self, message: &str) {
        self.fx.git(&self.dir, &["add", "-A"]);
        self.fx.git(&self.dir, &["commit", "-qm", message]);
    }

    /// Discard every uncommitted change.
    fn reset(&self) {
        self.fx.git(&self.dir, &["reset", "-q", "--hard"]);
        self.fx.git(&self.dir, &["clean", "-qfd"]);
    }

    /// The highest rule number of `id`.
    fn max_rule(&self, id: &str) -> u32 {
        rules(&self.read(id, "main"))
            .iter()
            .map(|(number, _)| *number)
            .max()
            .unwrap()
    }

    /// The cluster of rule `number` of `id`.
    fn cluster_of(&self, id: &str, number: u32) -> Option<String> {
        rules(&self.read(id, "main"))
            .into_iter()
            .find(|(found, _)| *found == number)
            .unwrap()
            .1
    }

    /// The canon lints clean.
    fn assert_lints(&self) {
        let out = self.run(&["lint"]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stdout));
    }

    /// Every file under the root but `.git`, with its bytes.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut pending = vec![self.dir.clone()];
        while let Some(next) = pending.pop() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.file_name().unwrap() == ".git" {
                    continue;
                }
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let rel = path.strip_prefix(&self.dir).unwrap();
                    found.insert(rel.display().to_string(), std::fs::read(&path).unwrap());
                }
            }
        }
        found
    }

    /// `HEAD`, the index's bytes and what is staged.
    fn git_state(&self) -> (String, Vec<u8>) {
        let head = self
            .fx
            .command("git")
            .arg("-C")
            .arg(&self.dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let index = std::fs::read(self.dir.join(".git/index")).unwrap();
        (text(&head.stdout), index)
    }
}

/// A frontmatter field's value, quotes stripped.
fn field(text: &str, key: &str) -> String {
    text.lines()
        .take_while(|line| *line != "---" || text.starts_with(line))
        .find_map(|line| line.strip_prefix(&format!("{key}:")))
        .map(|value| value.trim().trim_matches('"').to_owned())
        .unwrap_or_default()
}

/// Each rule bullet of `## Rules`, with its `###` cluster.
fn rules(main: &str) -> Vec<(u32, Option<String>)> {
    let mut found = Vec::new();
    let mut inside = false;
    let mut cluster = None;
    for line in main.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            inside = heading.trim() == "Rules";
        } else if let Some(heading) = line.strip_prefix("### ").filter(|_| inside) {
            cluster = Some(heading.trim().to_owned());
        } else if let Some(rest) = line.strip_prefix("- **R").filter(|_| inside) {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            found.push((digits.parse().unwrap(), cluster.clone()));
        }
    }
    found
}

/// Today in UTC, as the binary dates what it writes.
fn today() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let days = i64::try_from(seconds / 86_400).unwrap();
    // Howard Hinnant's days-to-civil.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// An `add` to `id` under `cluster` with every field a new rule needs.
fn add(id: &str, cluster: Option<&str>, words: &str) -> Value {
    let mut change = json!({
        "op": "add", "standard": id, "text": words, "why": "Seen twice in review.",
        "check": "review-only", "kind": "review", "origin": "incident",
        "changelog": "adds a rule.",
    });
    if let Some(cluster) = cluster {
        change["cluster"] = json!(cluster);
    }
    change
}

#[test]
fn add_writes_every_file_bumps_once_and_lints_clean() {
    let canon = Canon::new();
    for id in FORMS {
        let before: Vec<String> = FOUR.iter().map(|file| canon.read(id, file)).collect();
        let head = canon.head_version(id).unwrap();
        let number = canon.max_rule(id) + 1;
        let cluster = canon.cluster_of(id, number - 1);
        let words = format!(
            "A **new** rule for {id} MUST keep `this` wording — exactly, with 50% and \\| marks."
        );
        let mut change = add(id, cluster.as_deref(), &words);
        change["check"] = json!("review-only | a grep");
        change["exemplar"] = json!("`src/new.rs#thing`");
        change["refs"] = json!(["task-a", "friction-b"]);
        change["source"] = json!("inbox-7");
        change["changelog"] = json!(format!("adds R{number} (a new rule)."));
        let out = canon.amend(change);
        assert_eq!(out["rules"], json!([format!("R{number}")]), "{id}");
        assert_eq!(
            (out["from_version"].as_u64(), out["to_version"].as_u64()),
            (Some(head.into()), Some((head + 1).into()))
        );
        assert_eq!(out["pending"], false);
        for (file, was) in FOUR.iter().zip(&before) {
            assert_ne!(&canon.read(id, file), was, "{id} {file} did not change");
        }
        let main = canon.read(id, "main");
        assert!(main.contains(&words), "{id}: text not verbatim");
        assert_eq!(canon.version(id), head + 1);
        assert_eq!(field(&main, "updated_date"), today());
        assert_eq!(canon.cluster_of(id, number), cluster, "{id}");
        assert!(
            canon.read(id, "why.md").contains("task-a, friction-b"),
            "{id}"
        );
        let log = canon.read(id, "CHANGELOG.md");
        assert!(log.contains("(task-a, friction-b)"), "{id}: {log}");
        assert!(log.contains("(source: inbox-7)"), "{id}");
        assert!(
            canon
                .read(id, "checks.md")
                .contains(&format!("| R{number} | review-only \\| a grep |")),
            "{id}"
        );
        assert!(
            canon
                .read(id, "exemplars.md")
                .contains(&format!("- R{number} — `src/new.rs#thing`"))
        );
        let index = canon.read(id, "rules.toml");
        let entry = format!(
            concat!(
                "[R{}]\nstate = \"live\"\n{}added = {{ version = {}, date = \"{}\" }}\n",
                "origin = \"incident\"\nrefs = [\"task-a\", \"friction-b\"]\ncheck = \"review\"\n",
            ),
            number,
            cluster
                .as_ref()
                .map_or_else(String::new, |cluster| format!("cluster = \"{cluster}\"\n")),
            head + 1,
            today()
        );
        assert!(index.contains(&entry), "{id}: {index}");
        assert_eq!(out["follow_up"].as_array().unwrap().len(), 2);
        canon.assert_lints();
    }
}

#[test]
fn change_appends_its_reason_and_records_the_version() {
    let canon = Canon::new();
    for id in FORMS {
        let head = canon.head_version(id).unwrap();
        let rules_before = rules(&canon.read(id, "main"));
        let words = format!("Rule one of {id} now says this, verbatim: MUST *not* drift.");
        let out = canon.amend(json!({
            "op": "change", "standard": id, "rule": "R1", "text": words,
            "why": "The owner narrowed it.", "check": "`ui.new-gate`", "changelog": "R1 narrowed.",
        }));
        assert_eq!(out["to_version"], head + 1);
        let main = canon.read(id, "main");
        assert!(main.contains(&words));
        assert_eq!(rules(&main), rules_before, "{id}: a number moved");
        assert!(canon.read(id, "why.md").contains("The owner narrowed it."));
        assert!(canon.read(id, "checks.md").contains("`ui.new-gate`"));
        assert!(canon.read(id, "rules.toml").contains(&format!(
            "changed = {{ version = {}, date = \"{}\" }}",
            head + 1,
            today()
        )));
        canon.assert_lints();
        canon.reset();
    }
}

#[test]
fn retire_keeps_the_number_and_marks_every_file() {
    let canon = Canon::new();
    for id in FORMS {
        let head = canon.head_version(id).unwrap();
        let rules_before = rules(&canon.read(id, "main"));
        canon.amend(json!({
            "op": "retire", "standard": id, "rule": "R1", "text": format!("Folded into R2 ({id})."),
            "why": "Covered by R2 now.", "changelog": "retires R1.",
        }));
        let to = head + 1;
        let main = canon.read(id, "main");
        assert!(
            main.contains(&format!(
                "- **R1.** *Retired in v{to}.* Folded into R2 ({id})."
            )),
            "{id}"
        );
        assert_eq!(rules(&main), rules_before, "{id}: a number moved");
        assert!(
            canon
                .read(id, "checks.md")
                .contains(&format!("| R1 | retired in v{to} |")),
            "{id}"
        );
        let index = canon.read(id, "rules.toml");
        assert!(index.contains("[R1]\nstate = \"retired\""), "{id}");
        assert!(index.contains(&format!(
            "retired = {{ version = {to}, date = \"{}\" }}",
            today()
        )));
        canon.assert_lints();
        canon.reset();
    }
}

#[test]
fn the_changelog_keeps_each_files_order() {
    let canon = Canon::new();
    let newest = canon.amend(json!({"op": "change", "standard": "STD-01", "rule": "R1",
        "text": "T.", "changelog": "newest on top."}));
    let log = canon.read("STD-01", "CHANGELOG.md");
    let first = log.lines().find(|line| line.starts_with("- ")).unwrap();
    assert_eq!(
        first,
        format!(
            "- **v{} ({}):** newest on top.",
            newest["to_version"],
            today()
        )
    );
    let oldest = canon.amend(json!({"op": "change", "standard": "STD-11", "rule": "R1",
        "text": "T.", "changelog": "newest at the end."}));
    let log = canon.read("STD-11", "CHANGELOG.md");
    let last = log.lines().rfind(|line| line.starts_with("- ")).unwrap();
    assert_eq!(
        last,
        format!(
            "- **v{} ({}):** newest at the end.",
            oldest["to_version"],
            today()
        )
    );
}

#[test]
fn two_normative_changes_before_a_commit_make_one_bump_and_one_entry() {
    let canon = Canon::new();
    let head = canon.head_version("STD-11").unwrap();
    let entries = |canon: &Canon| {
        canon
            .read("STD-11", "CHANGELOG.md")
            .lines()
            .filter(|line| line.starts_with("- **v"))
            .count()
    };
    let before = entries(&canon);
    let cluster = canon.cluster_of("STD-11", 1);
    let first = canon.amend(add(
        "STD-11",
        cluster.as_deref(),
        "First new rule MUST hold.",
    ));
    let second = canon.amend(json!({
        "op": "change", "standard": "STD-11", "rule": "R2", "text": "Second change MUST hold.",
        "why": "Second why.", "changelog": "R2 changed too.", "expect_version": head,
    }));
    assert_eq!(
        (first["pending"].clone(), second["pending"].clone()),
        (json!(false), json!(true))
    );
    assert_eq!(
        (first["to_version"].clone(), second["to_version"].clone()),
        (json!(head + 1), json!(head + 1))
    );
    assert_eq!(canon.version("STD-11"), head + 1);
    assert_eq!(entries(&canon), before + 1);
    let log = canon.read("STD-11", "CHANGELOG.md");
    assert!(log.contains("adds a rule.\n  - R2 changed too."), "{log}");
    canon.assert_lints();
    canon.commit("v+1");
    let third = canon.amend(json!({"op": "change", "standard": "STD-11", "rule": "R3",
        "text": "Three.", "changelog": "three."}));
    assert_eq!(
        (third["to_version"].clone(), third["pending"].clone()),
        (json!(head + 2), json!(false))
    );
}

#[test]
fn a_working_tree_two_versions_ahead_is_refused() {
    let canon = Canon::new();
    let head = canon.head_version("STD-08").unwrap();
    let main = canon.read("STD-08", "main");
    let ahead = main.replacen(
        &format!("version: {head}"),
        &format!("version: {}", head + 2),
        1,
    );
    canon.write("STD-08", "STD-08.md", &ahead);
    canon.refused(
        "pending_version_invalid",
        json!({"op": "change", "standard": "STD-08",
        "rule": "R1", "text": "X.", "changelog": "x."}),
    );

    // A stale expectation is refused before checking the working tree's
    // version, and an invalid/missing version reports "none".
    canon.refused(
        "version_conflict",
        json!({"op": "change", "standard": "STD-08", "expect_version": head - 1,
        "rule": "R1", "text": "X.", "changelog": "x."}),
    );

    let missing_version = main.replacen(&format!("version: {head}"), "version: 0", 1);
    canon.write("STD-08", "STD-08.md", &missing_version);
    let none_err = canon.refused(
        "pending_version_invalid",
        json!({"op": "change", "standard": "STD-08",
        "rule": "R1", "text": "X.", "changelog": "x."}),
    );
    assert!(
        none_err["error"]
            .as_str()
            .unwrap()
            .contains(&format!("at version none over {head} at HEAD")),
        "{none_err}"
    );
}

#[test]
fn exhausted_head_rejects_mismatched_working_version() {
    let canon = Canon::new();
    let head = canon.head_version("STD-11").unwrap();
    let main = canon.read("STD-11", "main");
    let max = main.replacen(
        &format!("version: {head}"),
        &format!("version: {}", u32::MAX),
        1,
    );
    canon.write("STD-11", "main", &max);
    canon.commit("exhausted version");
    canon.write("STD-11", "main", &main);
    canon.refused(
        "pending_version_invalid",
        json!({"op": "change", "standard": "STD-11",
        "rule": "R1", "text": "Updated.", "changelog": "changed."}),
    );
}

#[test]
fn version_limit_refuses_bumps_but_allows_editorial() {
    let canon = Canon::new();
    let head = canon.head_version("STD-11").unwrap();
    let main = canon.read("STD-11", "main").replacen(
        &format!("version: {head}"),
        &format!("version: {}", u32::MAX - 1),
        1,
    );
    canon.write("STD-11", "main", &main);
    canon.commit("near version limit");
    let change = json!({"op": "change", "standard": "STD-11", "rule": "R1",
        "text": "Updated.", "changelog": "changed."});
    let out = canon.amend(change.clone());
    assert_eq!(out["to_version"], u32::MAX);
    let joined = canon.amend(json!({"op": "change", "standard": "STD-11", "rule": "R3",
        "text": "Another update.", "changelog": "changed another rule."}));
    assert_eq!(joined["to_version"], u32::MAX);
    assert_eq!(joined["pending"], true);
    canon.commit("last version");
    canon.refused("version_exhausted", change);
    let out = canon.amend(
        json!({"op": "editorial", "standard": "STD-11", "rule": "R2",
        "text": "Reworded, same meaning.", "why": "Plainer words.", "changelog": "reworded."}),
    );
    assert_eq!(out["to_version"], u32::MAX);
}

#[test]
fn editorial_keeps_the_version_and_adds_an_editorial_entry() {
    let canon = Canon::new();
    for id in ["STD-11", "STD-05"] {
        let main_before = canon.read(id, "main");
        let head = canon.head_version(id).unwrap();
        let out = canon.amend(json!({
            "op": "editorial", "standard": id, "rule": "R2", "text": "Reworded, same meaning.",
            "why": "Plainer words.", "changelog": "reworded R2.",
        }));
        assert_eq!(out["to_version"], head);
        let main = canon.read(id, "main");
        assert!(main.contains("- **R2.** Reworded, same meaning."), "{id}");
        assert_eq!(field(&main, "version"), field(&main_before, "version"));
        assert_eq!(
            field(&main, "updated_date"),
            field(&main_before, "updated_date")
        );
        assert!(canon.read(id, "CHANGELOG.md").contains(&format!(
            "- **Editorial ({}, version unchanged):** reworded R2.",
            today()
        )));
        assert!(canon.read(id, "why.md").contains("Plainer words."));
        canon.assert_lints();
    }
    canon.refused(
        "invalid_input",
        json!({"op": "editorial", "standard": "STD-11", "rule": "R2", "changelog": "nothing."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "editorial", "standard": "STD-11", "changelog": "nothing."}),
    );
}

#[test]
fn editorial_sets_updates_and_clears_binds() {
    let canon = Canon::new();
    let out = canon.amend(json!({
        "op": "editorial", "standard": "STD-12",
        "binds": {"tags": ["ui"], "globs": ["**/*.css", "**/*.html"]}, "changelog": "sets binds.",
    }));
    assert_eq!(out["rules"], json!([]));
    assert!(
        canon
            .read("STD-12", "main")
            .contains("binds:\n  tags: [ui]\n  globs: [\"**/*.css\", \"**/*.html\"]\n")
    );
    canon.assert_lints();
    canon.amend(json!({"op": "editorial", "standard": "STD-12",
        "binds": {"globs": ["**/assets/**"]}, "changelog": "narrows binds."}));
    assert!(
        canon
            .read("STD-12", "main")
            .contains("binds:\n  globs: [\"**/assets/**\"]\n---")
    );
    canon.amend(
        json!({"op": "editorial", "standard": "STD-12", "binds": {"tags": [], "globs": []},
        "changelog": "clears binds."}),
    );
    assert!(!canon.read("STD-12", "main").contains("\nbinds:"));
    canon.assert_lints();
    canon.refused(
        "invalid_input",
        json!({"op": "change", "standard": "STD-12", "rule": "R1",
        "text": "T.", "binds": {"tags": ["ui"]}, "changelog": "bad."}),
    );
}

#[test]
fn crlf_standard_accepts_normative_and_binds_amendments_without_normalizing_lines() {
    let canon = Canon::new();
    let main = canon.read("STD-11", "main");
    let crlf = main.replace('\n', "\r\n");
    canon.write("STD-11", "main", &crlf);
    canon.commit("CRLF standard");
    canon.assert_lints();

    canon.amend(json!({
        "op": "change", "standard": "STD-11", "rule": "R1",
        "text": "The CRLF rule remains normative.",
        "why": "The owner clarified the wording.",
        "check": "review-only", "changelog": "clarifies R1.",
    }));
    let normative = canon.read("STD-11", "main");
    assert_crlf(&normative);
    assert!(normative.contains("## Rules\r\n"));
    assert!(normative.contains("- **R1.** The CRLF rule remains normative.\r\n"));
    let changed = changed_lines(&crlf, &normative);
    assert_eq!(changed.len(), 3, "{changed:?}");
    assert!(changed.iter().any(|line| line.starts_with("- **R1.**")));
    assert!(changed.iter().any(|line| line.starts_with("version:")));
    assert!(changed.iter().any(|line| line.starts_with("updated_date:")));
    canon.assert_lints();
    canon.commit("normative amendment");

    canon.amend(json!({
        "op": "editorial", "standard": "STD-11",
        "binds": {"tags": ["docs"], "globs": ["docs/**/*.md"]},
        "changelog": "sets binds.",
    }));
    let edited = canon.read("STD-11", "main");
    assert_crlf(&edited);
    assert!(edited.contains("## Rules\r\n"));
    assert!(edited.contains("binds:\r\n  tags: [docs]\r\n  globs: [\"docs/**/*.md\"]\r\n---\r\n"));
    assert_eq!(without_binds(&edited), without_binds(&normative));
    canon.assert_lints();
}

/// Assert that each line ending in `text` is CRLF.
fn assert_crlf(text: &str) {
    assert!(
        !text.replace("\r\n", "").contains('\n'),
        "text contains an LF line ending: {text:?}"
    );
}

/// The lines of `before` that `after` changes, compared line for line; the
/// two must hold the same number of lines.
fn changed_lines<'a>(before: &'a str, after: &str) -> Vec<&'a str> {
    let before: Vec<&str> = before.split_inclusive('\n').collect();
    let after: Vec<&str> = after.split_inclusive('\n').collect();
    assert_eq!(
        before.len(),
        after.len(),
        "the amendment added or removed a line"
    );
    before
        .into_iter()
        .zip(after)
        .filter(|(old, new)| old != new)
        .map(|(old, _)| old)
        .collect()
}

/// `text` without its `binds` block, from `binds:` up to the closing `---`.
fn without_binds(text: &str) -> String {
    let start = text.find("binds:\r\n").unwrap();
    let close = start + text[start..].find("---\r\n").unwrap();
    format!("{}{}", &text[..start], &text[close..])
}

#[test]
fn a_new_rule_must_say_its_origin_and_check_kind() {
    let canon = Canon::new();
    let cluster = canon.cluster_of("STD-11", 1);
    let mut change = add("STD-11", cluster.as_deref(), "New.");
    change.as_object_mut().unwrap().remove("origin");
    canon.refused("origin_required", change);
    let mut change = add("STD-11", cluster.as_deref(), "New.");
    change.as_object_mut().unwrap().remove("kind");
    canon.refused("check_required", change);
    for missing in ["why", "check"] {
        let mut change = add("STD-11", cluster.as_deref(), "New.");
        change.as_object_mut().unwrap().remove(missing);
        canon.refused("rule_incomplete", change);
    }
}

/// The `rules.toml` table of `rule` in `toml`: its `[Rn]` header and keys.
fn rule_table(toml: &str, rule: &str) -> String {
    let header = format!("[{rule}]");
    let start = toml.find(&header).expect("the rule has a table");
    let rest = &toml[start + header.len()..];
    let end = rest.find("\n[").unwrap_or(rest.len());
    rest[..end].to_owned()
}

#[test]
fn editorial_kind_and_script_require_a_versioned_amend() {
    let canon = Canon::new();
    let id = "STD-11";
    let cluster = canon.cluster_of(id, 1).unwrap();
    // A local rule with `partial`, the one kind that holds it.
    let mut local = add(id, Some(&cluster), "Local.");
    local["kind"] = json!("local");
    local["check"] = json!("`cargo test`");
    local["partial"] = json!(true);
    canon.amend(local);
    let rule = format!("R{}", canon.max_rule(id));
    let facts = |canon: &Canon| rule_table(&canon.read(id, "rules.toml"), &rule);
    assert!(facts(&canon).contains("partial = true"));

    // An omitted compatible field is kept.
    canon.amend(json!({
        "op": "change", "standard": id, "rule": rule, "text": "Local, narrower.",
        "changelog": "narrows the local rule.",
    }));
    assert!(
        facts(&canon).contains("partial = true"),
        "an omitted partial is kept"
    );

    // Editorial kind and script changes need a versioned amend.
    let error = canon.refused(
        "invalid_input",
        json!({"op": "editorial", "standard": id, "rule": rule, "kind": "review",
        "script": "checks/todo-item.sh", "changelog": "x."}),
    );
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|message| message.contains("op change for a versioned amend")),
        "{error}"
    );

    // A versioned change still reaches lint's kind/partial compatibility check.
    let error = canon.refused(
        "canon_invalid",
        json!({"op": "change", "standard": id, "rule": rule, "text": "A versioned change.",
        "kind": "review", "partial": true, "changelog": "x."}),
    );
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|message| message.contains("partial is only for a local check")),
        "{error}"
    );
    canon.refused(
        "invalid_input",
        json!({"op": "editorial", "standard": id, "rule": rule, "kind": "local",
        "script": "checks/todo-item.sh", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "editorial", "standard": id, "rule": rule,
        "script": "checks/todo-item.sh", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "editorial", "standard": id, "rule": rule, "kind": "portable",
        "script": "checks/todo-item.sh", "partial": true, "changelog": "x."}),
    );
    assert!(facts(&canon).contains("partial = true"));

    // An explicit compatible field replaces what is there.
    canon.amend(json!({
        "op": "editorial", "standard": id, "rule": rule, "partial": false,
        "changelog": "drops the partial.",
    }));
    assert!(
        !facts(&canon).contains("partial = true"),
        "an explicit partial replaces the one there"
    );
    canon.assert_lints();
}

#[test]
fn refusals_write_nothing() {
    let canon = Canon::new();
    let id = "STD-11";
    let cluster = canon.cluster_of(id, 1).unwrap();
    let head = canon.head_version(id).unwrap();
    let error = canon.refused(
        "version_conflict",
        json!({"op": "change", "standard": id,
        "expect_version": head - 1, "rule": "R1", "text": "X.", "changelog": "x."}),
    );
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains(&format!("expect_version {head}"))
    );
    let mut taken = add(id, Some(&cluster), "New.");
    taken["rule"] = json!("R1");
    canon.refused("rule_exists", taken);
    canon.refused("cluster_required", add(id, None, "New."));
    canon.refused("unknown_cluster", add(id, Some("Nope"), "New."));
    let mut gap = add(id, Some(&cluster), "New.");
    gap["rule"] = json!(format!("R{}", canon.max_rule(id) + 2));
    let error = canon.refused("canon_invalid", gap);
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|message| message.contains("would fail the canon lint")),
        "{error}"
    );
    let hint = error["hint"]
        .as_str()
        .expect("canon_invalid carries a hint");
    assert!(hint.contains("canon amend --input <FILE>"), "{hint}");
    assert!(
        hint.contains("fix the reported lint problem in the change"),
        "{hint}"
    );
    assert!(!hint.contains("--to"), "{hint}");
    canon.refused(
        "unknown_rule",
        json!({"op": "change", "standard": id, "rule": "R999", "text": "X.", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "change", "standard": id, "text": "X.", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "change", "standard": id, "rule": "R1",
        "cluster": cluster, "text": "X.", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "change", "standard": id, "rule": "R1",
        "text": "- **R1.** X.", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "change", "standard": id, "rule": "R1",
        "text": "One.\nTwo.", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "change", "standard": id, "rule": "R1",
        "text": "X.", "changelog": "x.", "commit": true}),
    );
    canon.refused(
        "unknown_standard",
        json!({"op": "change", "standard": "STD-99",
        "expect_version": 1, "rule": "R1", "text": "X.", "changelog": "x."}),
    );
    assert_eq!(canon.version(id), head);
}

#[test]
fn a_retired_number_is_never_reused() {
    let canon = Canon::new();
    canon.amend(
        json!({"op": "retire", "standard": "STD-11", "rule": "R5", "text": "Gone.",
        "changelog": "retires R5."}),
    );
    canon.commit("retire R5");
    let cluster = canon.cluster_of("STD-11", 5);
    let mut reuse = add("STD-11", cluster.as_deref(), "Reuse.");
    reuse["rule"] = json!("R5");
    canon.refused("rule_retired", reuse);
    canon.refused(
        "rule_retired",
        json!({"op": "change", "standard": "STD-11", "rule": "R5",
        "text": "Back.", "changelog": "unretire."}),
    );
    canon.refused(
        "rule_retired",
        json!({"op": "retire", "standard": "STD-11", "rule": "R5",
        "text": "Again.", "changelog": "again."}),
    );
}

#[test]
fn explicit_add_after_an_uncommitted_retire_is_refused_as_retired() {
    let canon = Canon::new();
    let cluster = canon.cluster_of("STD-11", 5);
    canon.amend(
        json!({"op": "retire", "standard": "STD-11", "rule": "R5", "text": "Gone.",
        "changelog": "retires R5."}),
    );
    // No commit: R5 is still live at HEAD, but the retired working-tree
    // bullet is checked before the live one.
    let mut reuse = add("STD-11", cluster.as_deref(), "Reuse.");
    reuse["rule"] = json!("R5");
    canon.refused("rule_retired", reuse);
}

#[test]
fn add_takes_the_next_free_number_past_a_retired_or_pending_one() {
    let canon = Canon::new();
    let top = canon.max_rule("STD-08");
    canon.amend(
        json!({"op": "retire", "standard": "STD-08", "rule": format!("R{top}"),
        "text": "Gone.", "changelog": "retires it."}),
    );
    canon.commit("retire top");
    let cluster = canon.cluster_of("STD-08", top);
    let first = canon.amend(add("STD-08", cluster.as_deref(), "A."));
    let second = canon.amend(add("STD-08", cluster.as_deref(), "B."));
    assert_eq!(
        (first["rules"].clone(), second["rules"].clone()),
        (
            json!([format!("R{}", top + 1)]),
            json!([format!("R{}", top + 2)])
        )
    );
    canon.assert_lints();
}

#[test]
fn amend_commits_nothing_and_leaves_the_index_alone() {
    let canon = Canon::new();
    let before = canon.git_state();
    let cluster = canon.cluster_of("STD-11", 1);
    canon.amend(add("STD-11", cluster.as_deref(), "New."));
    canon.amend(
        json!({"op": "editorial", "standard": "STD-01", "rule": "R1", "text": "Reworded.",
        "changelog": "rewords R1."}),
    );
    assert_eq!(canon.git_state(), before);
    let leftovers: Vec<String> = std::fs::read_dir(canon.dir.join("docs/standards"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn passing_the_budget_warns_and_still_writes() {
    let canon = Canon::new();
    let live = rules(&canon.read("STD-08", "main")).len();
    let config = std::fs::read_to_string(canon.dir.join("canon.toml")).unwrap();
    std::fs::write(
        canon.dir.join("canon.toml"),
        format!("{config}\n[canon.budget]\n\"STD-08\" = {{ rules = {live} }}\n"),
    )
    .unwrap();
    canon.commit("budget");
    let cluster = canon.cluster_of("STD-08", 1);
    let out = canon.amend(add(
        "STD-08",
        cluster.as_deref(),
        "One past the line MUST still be written.",
    ));
    assert_eq!(
        out["warnings"],
        json!([{"code": "over_budget", "live": live + 1, "line": live}])
    );
    assert!(
        canon
            .read("STD-08", "main")
            .contains("One past the line MUST still be written.")
    );
}

#[test]
fn create_refuses_aggregate_read_cap_at_the_standards_root() {
    let canon = Canon::new();
    let used: u64 = canon
        .files()
        .iter()
        .filter(|(path, _)| path.starts_with("docs/standards/"))
        .map(|(_, bytes)| u64::try_from(bytes.len()).unwrap())
        .sum();
    let mut remaining = canon_core::worktree::TREE_CAP - used - 1;
    let mut index = 0;
    while remaining > 0 {
        let size = remaining.min(canon_core::worktree::FILE_CAP);
        let path = canon
            .standard_dir("STD-01")
            .join(format!("padding-{index}"));
        std::fs::write(path, vec![0; usize::try_from(size).unwrap()]).unwrap();
        remaining -= size;
        index += 1;
    }
    let error = canon.refused(
        "file_too_large",
        json!({
            "op": "create", "slug": "new-rule-set", "title": "New rule set",
            "summary": "Rules for one surface.", "applies_to": ["universal"],
            "rules": [{"text": "A rule MUST hold.", "why": "A reason.",
                "check": "review-only", "kind": "review", "origin": "direction"}],
            "changelog": "Initial publication."
        }),
    );
    let message = error["error"].as_str().unwrap();
    assert!(message.contains("docs/standards: "), "{message}");
    assert!(message.contains("aggregate"), "{message}");
    assert!(
        message.contains(&canon_core::worktree::TREE_CAP.to_string()),
        "{message}"
    );
    assert!(
        !canon
            .dir
            .join("docs/standards/STD-13-new-rule-set")
            .exists()
    );
}

#[test]
fn create_with_missing_template_file_reports_a_repair() {
    let canon = Canon::new();
    std::fs::remove_file(canon.dir.join("docs/standards/_template/why.md")).unwrap();
    let error = canon.refused(
        "canon_invalid",
        json!({
            "op": "create", "expect_version": 0, "slug": "plain-rules", "title": "Plain rules",
            "summary": "A minimal standard.", "changelog": "initial publication, R1.",
            "rules": [{"text": "Keep it simple MUST hold.", "why": "Clarity.",
                "check": "review-only", "kind": "review", "origin": "direction"}],
        }),
    );
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("_template/why.md"),
        "{error}"
    );
    let hint = error["hint"].as_str().unwrap();
    assert!(
        hint.contains("repair") && hint.contains("template"),
        "{hint}"
    );
}

#[test]
fn create_writes_a_standard_from_the_template_under_the_next_free_id() {
    let canon = Canon::new();
    let out = canon.amend(json!({
        "op": "create", "slug": "new-rule-set", "title": "New rule set — scope of the rules",
        "summary": "Normative rules for one surface: its layout and its words.",
        "applies_to": ["universal", "rust: profile rules"], "tags": ["style"],
        "rules": [
            {"cluster": "Core", "text": "First rule MUST hold.", "why": "First reason.",
            "check": "review-only", "kind": "review", "origin": "direction", "refs": ["note-a"]},
            {"cluster": "Rust profile", "text": "Second rule MUST hold.", "why": "Second reason.",
            "check": "`cargo test`", "kind": "local", "origin": "incident",
            "exemplar": "`src/lib.rs#main`"},
            {"cluster": "Core", "text": "Third rule SHOULD hold.", "why": "Third reason.",
            "check": "review-only", "kind": "review", "origin": "foresight"},
        ],
        "changelog": "initial publication, R1–R3.", "source": "inbox-3",
    }));
    assert_eq!(out["standard"], "STD-13");
    assert_eq!(out["rules"], json!(["R1", "R2", "R3"]));
    assert_eq!(out["directory"], "docs/standards/STD-13-new-rule-set");
    assert_eq!(
        (out["from_version"].clone(), out["to_version"].clone()),
        (json!(0), json!(1))
    );
    assert_eq!(out["files"].as_array().unwrap().len(), 6);
    assert_eq!(
        out["follow_up"],
        json!([
            "Show the diff of docs/standards/STD-13-new-rule-set/ to the owner, then commit it as STD-13 v1; amend commits nothing.",
            "Adopters that want STD-13 add it to their declaration and pick it up with canon sync once the commit is on the canon's branch.",
        ])
    );
    let main = canon.read("STD-13", "main");
    assert_eq!(field(&main, "id"), "STD-13-new-rule-set");
    assert_eq!(field(&main, "created_date"), today());
    assert!(
        main.contains(
            "\nsummary: \"Normative rules for one surface: its layout and its words.\"\n"
        )
    );
    assert!(main.contains("\ntags: [standard, style]\n"));
    assert!(main.contains("# New rule set\n"));
    assert!(!main.contains("<!--"));
    assert_eq!(
        rules(&main),
        [
            (1, Some("Core".to_owned())),
            (2, Some("Core".to_owned())),
            (3, Some("Rust profile".to_owned()))
        ]
    );
    assert!(main.contains("- **R2.** Third rule SHOULD hold."));
    assert!(main.contains("- `universal`\n- `rust`: profile rules"));
    assert!(
        canon
            .read("STD-13", "why.md")
            .contains("- **R1.** First reason (note-a).")
    );
    assert!(
        canon
            .read("STD-13", "checks.md")
            .contains("| R3 | `cargo test` |")
    );
    assert!(
        canon
            .read("STD-13", "exemplars.md")
            .contains("- R3 — `src/lib.rs#main`")
    );
    assert!(canon.read("STD-13", "CHANGELOG.md").contains(&format!(
        "- **v1 ({}):** initial publication, R1–R3 (source: inbox-3).",
        today()
    )));
    assert!(
        canon
            .read("STD-13", "rules.toml")
            .contains("[R3]\nstate = \"live\"\ncluster = \"Rust profile\"")
    );
    canon.assert_lints();

    let pending = canon.amend(json!({
        "op": "add", "standard": "STD-13", "expect_version": 0, "cluster": "Core",
        "text": "Rule four MUST hold.",
        "why": "Because four.", "check": "review-only", "kind": "review", "origin": "direction",
        "changelog": "adds R4.",
    }));
    assert_eq!(pending["rules"], json!(["R4"]));
    assert_eq!(
        (
            pending["from_version"].clone(),
            pending["to_version"].clone(),
            pending["pending"].clone()
        ),
        (json!(0), json!(1), json!(true))
    );
    canon.assert_lints();
    canon.commit("STD-13 v1");
    let committed = canon.amend(json!({
        "op": "add", "standard": "STD-13", "cluster": "Core", "text": "Rule five MUST hold.",
        "why": "Because five.",
        "check": "review-only", "kind": "review", "origin": "direction",
        "exemplar": "`src/ex.py#fn`", "changelog": "adds R5.",
    }));
    assert_eq!(
        (
            committed["to_version"].clone(),
            committed["pending"].clone()
        ),
        (json!(2), json!(false))
    );
    assert!(
        canon
            .read("STD-13", "exemplars.md")
            .contains("- R5 — `src/ex.py#fn`")
    );
    canon.assert_lints();
}

#[test]
fn create_without_clusters_and_create_refusals() {
    let canon = Canon::new();
    let plain = json!({
        "op": "create", "expect_version": 0, "slug": "plain-rules", "title": "Plain rules",
        "summary": "A minimal unclustered standard.", "changelog": "initial publication, R1.",
        "rules": [{"text": "Keep it simple MUST hold.", "why": "Clarity.", "check": "review-only",
        "kind": "review", "origin": "direction"}],
    });
    let out = canon.amend(plain.clone());
    let id = out["standard"].as_str().unwrap().to_owned();
    assert!(!canon.read(&id, "main").contains("### "));
    assert!(canon.read(&id, "exemplars.md").contains("None yet."));
    canon.assert_lints();
    let with = |key: &str, value: Value| {
        let mut change = plain.clone();
        change[key] = value;
        change
    };
    canon.refused("standard_exists", with("standard", json!("STD-11")));
    canon.refused("slug_exists", with("slug", json!("source-style")));
    canon.refused("slug_exists", with("slug", json!("plain-rules")));
    canon.refused("standard_exists", with("standard", json!(id)));
    canon.refused("invalid_input", with("expect_version", json!(1)));
    canon.refused("invalid_input", with("rules", json!([
        {"cluster": "Core", "text": "A.", "why": "W.", "check": "review-only", "kind": "review",
        "origin": "direction"},
        {"text": "B.", "why": "W.", "check": "review-only", "kind": "review",
        "origin": "direction"},
    ])));
    canon.refused(
        "origin_required",
        with(
            "rules",
            json!([{"text": "A.", "why": "W.", "check": "review-only", "kind": "review"}]),
        ),
    );
    canon.refused(
        "check_required",
        with(
            "rules",
            json!([{"text": "A.", "why": "W.", "check": "review-only", "origin": "direction"}]),
        ),
    );
    for (field, value) in [
        ("tags", json!(["rust\nfoo:bar"])),
        ("tags", json!([" rust "])),
        ("related", json!(["STD-01\nfoo:bar"])),
        ("related", json!([" STD-01 "])),
        ("subgroup", json!("rust")),
        ("realizes", json!(["R1"])),
        ("to", json!("STD-01")),
        ("principle", json!("P1")),
        ("refines", json!(["CP-1"])),
    ] {
        canon.refused("invalid_input", with(field, value));
    }
    // The unsupported-field refusals point at the amend command reference
    // that lists each op's fields, not the docs/reference.md index.
    let error = canon.refused("invalid_input", with("subgroup", json!("rust")));
    assert!(
        error["error"].as_str().is_some_and(|message| message
            .contains("subgroup does not apply to create")
            && message.contains("docs/reference/amend.md")),
        "{error}"
    );
    let error = canon.refused("invalid_input", with("map", json!({"STD-11": "STD-08"})));
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|message| message.contains("map does not apply to this op")
                && message.contains("docs/reference/amend.md")),
        "{error}"
    );
    let quoted = canon.amend(json!({
        "op": "create", "expect_version": 0, "slug": "quoted-lists",
        "title": r"Copy C:\work [notes]",
        "summary": r"Keep C:\work, including notes.", "changelog": "initial publication, R1.",
        "tags": ["a,b", "c[0]"], "related": ["STD-01{x}"],
        "rules": [{"text": "Keep it quoted MUST hold.", "why": "Valid YAML.",
        "check": "review-only", "kind": "review", "origin": "direction"}],
    }));
    let quoted_id = quoted["standard"].as_str().unwrap();
    let quoted_main = canon.read(quoted_id, "main");
    let fields = canon_core::format::frontmatter::fields(&quoted_main);
    assert_eq!(fields["title"], r"Copy C:\work [notes]");
    assert_eq!(fields["summary"], r"Keep C:\work, including notes.");
    let tagged = canon.amend(json!({
        "op": "create", "expect_version": 0, "slug": "quoted-scalars",
        "title": r#"[notes] C:\work "quoted""#,
        "summary": r"Notes: C:\work, owner's copy.",
        "changelog": "initial publication, R1.",
        "rules": [{"text": "Keep it quoted MUST hold.", "why": "Valid YAML.",
        "check": "review-only", "kind": "review", "origin": "direction"}],
    }));
    let tagged_main = canon.read(tagged["standard"].as_str().unwrap(), "main");
    let tagged_fields = canon_core::format::frontmatter::fields(&tagged_main);
    assert_eq!(tagged_fields["title"], r#"[notes] C:\work "quoted""#);
    assert_eq!(tagged_fields["summary"], r"Notes: C:\work, owner's copy.");
    assert_eq!(
        canon_core::format::frontmatter::items(&quoted_main, "tags").unwrap(),
        ["standard", "a,b", "c[0]"]
    );
    assert_eq!(
        canon_core::format::frontmatter::items(&quoted_main, "related").unwrap(),
        ["STD-01{x}"]
    );
    let legacy = canon_core::format::frontmatter::fields(
        "---\nplain: C:\\work\nsingle: 'C:\\work'\ndouble: \"C:\\work\"\n---\n",
    );
    for key in ["plain", "single", "double"] {
        assert_eq!(legacy[key], r"C:\work");
    }
    assert!(
        quoted_main.contains("\ntags: [standard, \"a,b\", \"c[0]\"]\n"),
        "{quoted_main}"
    );
    assert!(
        quoted_main.contains("\nrelated: [\"STD-01{x}\"]\n"),
        "{quoted_main}"
    );
    canon.assert_lints();
}

#[test]
fn quoted_titles_and_summaries_without_backslashes_round_trip() {
    let canon = Canon::new();
    let made = canon.amend(json!({
        "op": "create", "expect_version": 0, "slug": "quoted-round-trip",
        "title": "API: \"strict\" mode",
        "summary": "Notes:\tkeep it.",
        "changelog": "initial publication, R1.",
        "rules": [{"text": "Keep it quoted MUST hold.", "why": "Round trip.",
        "check": "review-only", "kind": "review", "origin": "direction"}],
    }));
    let main = canon.read(made["standard"].as_str().unwrap(), "main");
    let fields = canon_core::format::frontmatter::fields(&main);
    assert_eq!(fields["title"], "API: \"strict\" mode", "{main}");
    assert_eq!(fields["summary"], "Notes:\tkeep it.", "{main}");
    let second = canon.amend(json!({
        "op": "create", "expect_version": 0, "slug": "quoted-title",
        "title": "\"Quoted\" title",
        "summary": "[notes] \"quoted\" summary.",
        "changelog": "initial publication, R1.",
        "rules": [{"text": "Keep it quoted MUST hold.", "why": "Round trip.",
        "check": "review-only", "kind": "review", "origin": "direction"}],
    }));
    let main = canon.read(second["standard"].as_str().unwrap(), "main");
    let fields = canon_core::format::frontmatter::fields(&main);
    assert_eq!(fields["title"], "\"Quoted\" title", "{main}");
    assert_eq!(fields["summary"], "[notes] \"quoted\" summary.", "{main}");
    canon.assert_lints();
}

#[test]
fn create_never_takes_a_retired_id() {
    let canon = Canon::new();
    let config = std::fs::read_to_string(canon.dir.join("canon.toml")).unwrap();
    let config = config.replacen(
        "path = \"docs/standards\"\n",
        "path = \"docs/standards\"\nretired = [{ id = \"STD-13\" }]\n",
        1,
    );
    std::fs::write(canon.dir.join("canon.toml"), config).unwrap();
    canon.commit("retire STD-13");
    let change = json!({
        "op": "create", "slug": "skips-thirteen", "title": "Skips", "summary": "S.",
        "changelog": "initial.",
        "rules": [{"text": "A MUST hold.", "why": "W.", "check": "review-only", "kind": "review",
        "origin": "direction"}],
    });
    let out = canon.amend(change.clone());
    assert_eq!(out["standard"], "STD-14");
    let mut wanted = change;
    wanted["standard"] = json!("STD-13");
    wanted["slug"] = json!("other");
    canon.refused("standard_retired", wanted);
}

#[test]
fn create_with_the_largest_id_retired_refuses_automatic_ids_but_takes_a_lower_one() {
    let canon = Canon::new();
    let config = std::fs::read_to_string(canon.dir.join("canon.toml")).unwrap();
    let config = config.replacen(
        "path = \"docs/standards\"\n",
        "path = \"docs/standards\"\nretired = [{ id = \"STD-4294967295\" }]\n",
        1,
    );
    std::fs::write(canon.dir.join("canon.toml"), config).unwrap();
    canon.commit("retire the largest id");
    let change = json!({
        "op": "create", "slug": "lower-id", "title": "Lower", "summary": "S.",
        "changelog": "initial.",
        "rules": [{"text": "A MUST hold.", "why": "W.", "check": "review-only", "kind": "review",
        "origin": "direction"}],
    });
    let error = canon.refused("standard_ids_exhausted", change.clone());
    assert!(!canon.files().keys().any(|path| path.contains("STD-00")));
    assert!(error["error"].as_str().unwrap().contains("STD-4294967295"));
    let mut largest = change.clone();
    largest["standard"] = json!("STD-4294967295");
    canon.refused("standard_retired", largest);
    let mut wanted = change;
    wanted["standard"] = json!("STD-40");
    let out = canon.amend(wanted);
    assert_eq!(out["standard"], "STD-40");
    canon.assert_lints();
}

#[test]
fn create_with_the_largest_id_used_refuses_automatic_ids() {
    let canon = Canon::new();
    let largest = json!({
        "op": "create", "slug": "largest", "title": "Largest", "summary": "S.",
        "changelog": "initial.", "standard": "STD-4294967295",
        "rules": [{"text": "A MUST hold.", "why": "W.", "check": "review-only", "kind": "review",
        "origin": "direction"}],
    });
    assert_eq!(canon.amend(largest)["standard"], "STD-4294967295");
    canon.commit("add the largest id");
    let too_large = json!({
        "op": "create", "slug": "too-large", "title": "Too large", "summary": "S.",
        "changelog": "initial.", "standard": "STD-4294967296",
        "rules": [{"text": "A MUST hold.", "why": "W.", "check": "review-only", "kind": "review",
        "origin": "direction"}],
    });
    let error = canon.refused("invalid_input", too_large);
    assert!(error["error"].as_str().unwrap().contains("STD-4294967295"));
    let change = json!({
        "op": "create", "slug": "next", "title": "Next", "summary": "S.",
        "changelog": "initial.",
        "rules": [{"text": "A MUST hold.", "why": "W.", "check": "review-only", "kind": "review",
        "origin": "direction"}],
    });
    canon.refused("standard_ids_exhausted", change);
}

#[test]
fn create_never_removes_a_directory_already_at_its_staging_name() {
    let canon = Canon::new();
    let standards = canon.dir.join("docs/standards");
    let highest = std::fs::read_dir(&standards)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().ok()?;
            name.strip_prefix("STD-")?
                .split('-')
                .next()?
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap();
    let id = format!("STD-{:02}", highest + 1);
    let staging = standards.join(format!(".{id}-held.amend"));
    std::fs::create_dir_all(staging.join("nested")).unwrap();
    std::fs::write(staging.join("draft.md"), "an unfinished draft").unwrap();
    std::fs::write(staging.join("nested/notes.md"), "notes kept").unwrap();
    let change = json!({
        "op": "create", "slug": "held", "title": "Held", "summary": "Held rules.",
        "changelog": "initial publication, R1.",
        "rules": [{"text": "A name MUST hold.", "why": "Seen in review.",
        "check": "review-only", "kind": "review", "origin": "direction"}],
    });
    // The refusal leaves the tree as it was: the staging directory and its
    // contents are compared with every other file.
    canon.refused("path_exists", change.clone());
    assert_eq!(
        std::fs::read_to_string(staging.join("draft.md")).unwrap(),
        "an unfinished draft"
    );
    assert_eq!(
        std::fs::read_to_string(staging.join("nested/notes.md")).unwrap(),
        "notes kept"
    );
    // Moved aside, the same change creates the standard: nothing was left
    // behind by the refusal.
    std::fs::rename(&staging, standards.join("held-aside")).unwrap();
    let out = canon.amend(change);
    assert_eq!(out["standard"], json!(id));
    assert_eq!(
        std::fs::read_to_string(standards.join("held-aside/draft.md")).unwrap(),
        "an unfinished draft"
    );
}

#[test]
fn a_canon_amend_cannot_read_is_refused() {
    let canon = Canon::new();
    let change = json!({"op": "change", "standard": "STD-11", "rule": "R1", "text": "X.",
        "changelog": "x."});
    let config = std::fs::read_to_string(canon.dir.join("canon.toml")).unwrap();
    std::fs::write(
        canon.dir.join("canon.toml"),
        config.replacen("format = 1", "format = 9", 1),
    )
    .unwrap();
    canon.refused("format_unsupported", change.clone());
    std::fs::write(
        canon.dir.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-11\"]\n",
    )
    .unwrap();
    canon.refused("vendored_copy", change.clone());
    std::fs::write(canon.dir.join("canon.toml"), config).unwrap();
    let change = canon.expecting(change);
    std::fs::rename(canon.dir.join(".git"), canon.fx.elsewhere("git.moved")).unwrap();
    let before = canon.files();
    let out = canon.amend_raw(&change);
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "workspace_not_a_checkout", "{error}");
    let hint = error["hint"]
        .as_str()
        .expect("workspace_not_a_checkout carries a hint");
    assert!(
        hint.contains("git init") && hint.contains("git add") && hint.contains("git commit"),
        "{hint}"
    );
    assert!(canon.files() == before, "a refusal wrote to the tree");
}

#[test]
fn amend_reads_its_change_from_standard_input() {
    let canon = Canon::new();
    let head = canon.head_version("STD-11").unwrap();
    let change = json!({"op": "change", "standard": "STD-11", "expect_version": head, "rule": "R1",
        "text": "Through stdin.", "changelog": "stdin."});
    let mut cmd = canon.fx.cmd(&["amend", "--input", "-"]);
    cmd.current_dir(&canon.dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), change.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(canon.read("STD-11", "main").contains("Through stdin."));
}

#[test]
fn amend_bounds_standard_input_to_the_file_cap() {
    let canon = Canon::new();
    let head = canon.head_version("STD-11").unwrap();
    let cap = usize::try_from(canon_core::worktree::FILE_CAP).unwrap();
    let run_stdin = |bytes: &[u8]| {
        use support::CommandDeadline as _;
        let file_path = canon.fx.elsewhere("stdin-change.json");
        std::fs::write(&file_path, bytes).unwrap();
        let mut cmd = canon.fx.cmd(&["amend", "--input", "-", "--json"]);
        cmd.current_dir(&canon.dir);
        cmd.output_with_stdin(&file_path).unwrap()
    };

    let mut at_cap = json!({
        "op": "change",
        "standard": "STD-11",
        "expect_version": head,
        "rule": "R1",
        "text": "At the cap.",
        "changelog": "at the cap.",
    })
    .to_string()
    .into_bytes();
    assert!(at_cap.len() < cap);
    at_cap.resize(cap, b' ');
    let accepted = run_stdin(&at_cap);
    assert_eq!(
        accepted.status.code(),
        Some(0),
        "{}",
        text(&accepted.stderr)
    );
    assert!(canon.read("STD-11", "main").contains("At the cap."));

    canon.reset();
    let before = (canon.files(), canon.git_state());
    let mut over_cap = at_cap;
    over_cap.push(b' ');
    let refused = run_stdin(&over_cap);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stderr));
    let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "file_too_large", "{error}");
    assert!(error["error"].as_str().unwrap().contains('-'), "{error}");
    assert!(
        (canon.files(), canon.git_state()) == before,
        "an oversized stdin read wrote to the tree"
    );
}

#[test]
fn amend_output_matches_goldens_and_is_audited() {
    let fx = Fixture::new();
    let dir = fx.canon("example");
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-qm", "canon"]);
    let input = fx.elsewhere("change.json");
    let change = json!({
        "op": "add", "standard": "STD-01", "expect_version": 1, "cluster": "Form",
        "text": "A TODO MUST NOT outlive its item.", "why": "A stale TODO points nowhere.",
        "check": "review-only", "kind": "review", "origin": "direction", "refs": ["note-a"],
        "changelog": "adds R3.",
    });
    std::fs::write(&input, change.to_string()).unwrap();
    let run = |args: &[&str]| {
        let mut cmd = fx.cmd(args);
        cmd.current_dir(&dir);
        cmd.output().unwrap()
    };
    let out = run(&["amend", "--input", input.to_str().unwrap(), "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    goldens().assert("output/amend.json", &text(&out.stdout));
    fx.git(&dir, &["checkout", "-q", "--", "."]);
    let table = run(&[
        "amend",
        "--input",
        input.to_str().unwrap(),
        "--format",
        "table",
    ]);
    assert_eq!(table.status.code(), Some(0), "{}", text(&table.stderr));
    goldens().assert("output/amend.table.txt", &text(&table.stdout));
    assert_eq!(
        text(&table.stderr),
        "STD-01: add R3, v1 to v2; 5 file(s) written, nothing committed\n"
    );
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let outcomes = audit
        .lines()
        .filter(|line| {
            line.contains("\"phase\":\"outcome\"") && line.contains("\"command\":\"amend\"")
        })
        .count();
    assert_eq!(outcomes, 2, "{audit}");
}

#[test]
fn refs_without_a_reason_are_cited_in_the_entry_already_there() {
    let canon = Canon::new();
    for id in FORMS {
        canon.amend(json!({
            "op": "change", "standard": id, "rule": "R1", "text": "Narrower.",
            "refs": ["note-change"], "changelog": "narrows R1.",
        }));
        canon.amend(json!({
            "op": "editorial", "standard": id, "rule": "R2", "refs": ["note-editorial"],
            "changelog": "cites R2's record.",
        }));
        // The lint reads each rule's refs from its why.md entry's lead
        // line, so it passing shows both were cited where it looks.
        let why = canon.read(id, "why.md");
        assert!(
            why.contains("note-change") && why.contains("note-editorial"),
            "{id}"
        );
        assert!(
            canon.read(id, "rules.toml").contains("\"note-editorial\""),
            "{id}"
        );
        canon.assert_lints();
    }
}

#[test]
fn a_reworded_reason_keeps_the_refs_it_records() {
    let canon = Canon::new();
    for id in FORMS {
        canon.amend(json!({
            "op": "change", "standard": id, "rule": "R1", "text": "Narrower.",
            "refs": ["task-a"], "changelog": "narrows R1.",
        }));
        // A wording-only edit does not restate task-a, which the rule's
        // entry records, so the reason that replaces the entry keeps it.
        canon.amend(json!({
            "op": "editorial", "standard": id, "rule": "R1", "why": "Plainer reason.",
            "changelog": "rewords R1's reason.",
        }));
        let why = canon.read(id, "why.md");
        assert!(
            why.contains("Plainer reason") && why.contains("task-a"),
            "{id}"
        );
        // A ref given with the rewording is cited beside the one it keeps.
        canon.amend(json!({
            "op": "editorial", "standard": id, "rule": "R1", "why": "Plainest reason.",
            "refs": ["friction-b"], "changelog": "rewords R1's reason again.",
        }));
        let why = canon.read(id, "why.md");
        assert!(
            why.contains("Plainest reason") && why.contains("task-a") && why.contains("friction-b"),
            "{id}"
        );
        assert!(canon.read(id, "rules.toml").contains("\"task-a\""), "{id}");
        canon.assert_lints();
    }
}

#[test]
fn an_explicit_number_at_or_below_the_highest_used_is_refused() {
    let canon = Canon::new();
    let id = "STD-01";
    let top = canon.max_rule(id);
    let cluster = canon.cluster_of(id, top - 1);
    // An owner removed R(top - 1) by hand and committed it: the number is
    // free in every file, below the highest used.
    let gone = top - 1;
    let starts = |line: &str, prefixes: &[String]| prefixes.iter().any(|at| line.starts_with(at));
    for (file, prefixes) in [
        ("main", vec![format!("- **R{gone}.**")]),
        (
            "why.md",
            vec![format!("- **R{gone}.**"), format!("- **R{gone} (")],
        ),
        ("checks.md", vec![format!("| R{gone} |")]),
    ] {
        let content = canon.read(id, file);
        let kept: Vec<&str> = content
            .lines()
            .filter(|line| !starts(line, &prefixes))
            .collect();
        canon.write(id, file, &format!("{}\n", kept.join("\n")));
    }
    let index = canon.read(id, "rules.toml");
    let table = format!("[R{gone}]\n");
    let from = index.find(&table).unwrap();
    let to = index[from + table.len()..]
        .find("\n[")
        .map_or(index.len(), |end| from + table.len() + end + 1);
    canon.write(
        id,
        "rules.toml",
        &format!("{}{}", &index[..from], &index[to..]),
    );
    canon.commit("remove a rule by hand");
    let mut gap = add(id, cluster.as_deref(), "Fills the gap.");
    gap["rule"] = json!(format!("R{gone}"));
    let error = canon.refused("rule_number_used", gap);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains(&format!("next free: R{}", top + 1)),
        "{error}"
    );
}

/// Add two rules to `id` under the cluster of its highest rule and commit
/// them: the survivor and the absorbed rule a merge test starts from.
fn two_new_rules(canon: &Canon, id: &str) -> (u32, u32) {
    let top = canon.max_rule(id);
    let cluster = canon.cluster_of(id, top);
    canon.amend(add(id, cluster.as_deref(), "Keeps one MUST hold."));
    canon.commit("first rule");
    canon.amend(add(id, cluster.as_deref(), "Folds in MUST hold."));
    canon.commit("second rule");
    (top + 1, top + 2)
}

#[test]
fn merge_retires_the_absorbed_rules_into_the_survivor_in_one_bump() {
    let canon = Canon::new();
    for id in FORMS {
        let (keep, fold) = two_new_rules(&canon, id);
        let head = canon.head_version(id).unwrap();
        let out = canon.amend(json!({
            "op": "merge", "standard": id, "rule": format!("R{keep}"),
            "absorbs": [format!("R{fold}")], "text": "Keeps both MUST hold.",
            "why": "One rule reads better than two.", "changelog": "merges two rules.",
        }));
        assert_eq!(out["op"], "merge");
        assert_eq!(
            out["rules"],
            json!([format!("R{keep}"), format!("R{fold}")])
        );
        assert_eq!(out["to_version"], head + 1);
        let main = canon.read(id, "main");
        assert!(
            main.contains(&format!("- **R{keep}.** Keeps both MUST hold.")),
            "{id}"
        );
        assert!(
            main.contains(&format!(
                "- **R{fold}.** *Retired in v{}.* Merged into R{keep}.",
                head + 1
            )),
            "{id}"
        );
        assert!(
            canon
                .read(id, "checks.md")
                .contains(&format!("merged into R{keep} in v{}", head + 1)),
            "{id}"
        );
        let index = canon.read(id, "rules.toml");
        let table = &index[index.find(&format!("[R{fold}]")).unwrap()..];
        assert!(table.contains("state = \"retired\""), "{id}: {table}");
        assert!(
            table.contains(&format!("merged_into = \"R{keep}\"")),
            "{id}"
        );
        let log = canon.read(id, "CHANGELOG.md");
        assert_eq!(log.matches(&format!("v{} (", head + 1)).count(), 1, "{id}");
        canon.assert_lints();

        // A merged_into that leads nowhere fails the lint.
        let pointed = index.replace(
            &format!("merged_into = \"R{keep}\""),
            "merged_into = \"R999\"",
        );
        canon.write(id, "rules.toml", &pointed);
        let out = canon.run(&["lint", "--json"]);
        assert_ne!(out.status.code(), Some(0), "{id}");
        assert!(text(&out.stdout).contains("merge_invalid"), "{id}");
        canon.reset();
    }
}

#[test]
fn merge_rewrites_the_right_bullets_when_they_span_several_lines() {
    // A survivor and absorbed rules that each run over three lines: each
    // replacement flattens a bullet, so a later rule's position must be read
    // from the file as it stands, not from before the first replacement.
    let canon = Canon::new();
    for id in FORMS {
        let top = canon.max_rule(id);
        let cluster = canon.cluster_of(id, top);
        for name in ["Keeps", "Folds", "Also folds"] {
            canon.amend(add(id, cluster.as_deref(), &format!("{name} MUST hold:")));
            canon.commit(name);
        }
        let (keep, folds) = (top + 1, [top + 2, top + 3]);
        // `add` takes one line; the sub-items are written by hand.
        let mut main = canon.read(id, "main");
        for (number, name) in [
            (keep, "Keeps"),
            (folds[0], "Folds"),
            (folds[1], "Also folds"),
        ] {
            let lead = format!("- **R{number}.** {name} MUST hold:\n");
            let items = format!("{lead}  - in the first case;\n  - in the second.\n");
            main = main.replace(&lead, &items);
        }
        canon.write(id, "main", &main);
        canon.assert_lints();
        canon.commit("sub-items");
        let head = canon.head_version(id).unwrap();
        canon.amend(json!({
            "op": "merge", "standard": id, "rule": format!("R{keep}"),
            "absorbs": folds.map(|fold| format!("R{fold}")), "text": "Keeps all MUST hold.",
            "why": "One rule reads better than three.", "changelog": "merges three rules.",
        }));
        let main = canon.read(id, "main");
        let to = head + 1;
        let expected = format!(
            "- **R{keep}.** Keeps all MUST hold.\n\
             - **R{}.** *Retired in v{to}.* Merged into R{keep}.\n\
             - **R{}.** *Retired in v{to}.* Merged into R{keep}.\n",
            folds[0], folds[1]
        );
        assert!(main.contains(&expected), "{id}:\n{main}");
        assert!(!main.contains("in the first case"), "{id}:\n{main}");
        canon.assert_lints();
        canon.reset();
    }
}

#[test]
fn an_invalid_merge_is_refused_and_writes_nothing() {
    let canon = Canon::new();
    let id = "STD-11";
    let (keep, fold) = two_new_rules(&canon, id);
    canon.amend(json!({
        "op": "retire", "standard": id, "rule": format!("R{fold}"), "text": "Gone.",
        "changelog": "retires it.",
    }));
    canon.commit("retire");
    let retired = format!("R{fold}");
    let merge = |survivor: String, absorbs: Value| {
        json!({
            "op": "merge", "standard": id, "rule": survivor, "absorbs": absorbs,
            "text": "Merged.", "changelog": "merges.",
        })
    };
    let survivor = format!("R{keep}");
    for (case, change) in [
        ("unknown", merge(survivor.clone(), json!(["R999"]))),
        ("retired", merge(survivor.clone(), json!([retired.clone()]))),
        ("same", merge(survivor.clone(), json!([survivor.clone()]))),
        (
            "across standards",
            merge(survivor.clone(), json!(["STD-01 R1"])),
        ),
        ("empty", merge(survivor.clone(), json!([]))),
        (
            "twice",
            merge("R1".to_owned(), json!([survivor.clone(), survivor.clone()])),
        ),
        (
            "retired survivor",
            merge(retired.clone(), json!([survivor.clone()])),
        ),
        (
            "unknown survivor",
            merge("R999".to_owned(), json!([survivor.clone()])),
        ),
    ] {
        let error = canon.refused("merge_invalid", change);
        assert!(error["error"].is_string(), "{case}");
    }
    canon.refused(
        "invalid_input",
        json!({"op": "merge", "standard": id, "rule": survivor, "text": "X.", "changelog": "x."}),
    );
    canon.refused(
        "invalid_input",
        json!({"op": "change", "standard": id, "rule": "R1", "absorbs": ["R2"], "text": "X.",
            "changelog": "x."}),
    );
}

/// The example canon, committed, outside the canon being amended: the
/// source a `create` with `from` copies from. Returns its root and commit.
fn seed_source(canon: &Canon) -> (PathBuf, String) {
    let source = canon.fx.canon("source");
    canon.fx.git(&source, &["init", "-q"]);
    canon.fx.git(&source, &["add", "-A"]);
    canon.fx.git(&source, &["commit", "-qm", "source"]);
    let commit = canon
        .fx
        .command("git")
        .arg("-C")
        .arg(&source)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    (source, text(&commit.stdout).trim().to_owned())
}

/// A `create` copying the source's STD-01 at `rev`.
fn seeded(source: &Path, rev: &str) -> Value {
    json!({
        "op": "create", "changelog": "initial publication.",
        "from": {"canon": source.to_str().unwrap(), "rev": rev, "standard": "STD-01"},
    })
}

#[test]
fn seeded_portable_findings_name_the_new_standard_and_keep_provenance() {
    let canon = Canon::new();
    let (source, commit) = seed_source(&canon);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap();
    assert_ne!(id, "STD-01");
    assert!(
        canon
            .read(id, "rules.toml")
            .contains(&format!("example@{}", &commit[..12]))
    );
    canon.commit("seeded standard");
    let repo = canon.fx.elsewhere("adopter");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(
        repo.join("canon.toml"),
        format!("[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"{id}\"]\n"),
    )
    .unwrap();
    std::fs::write(repo.join("src/main.rs"), "// TODO tidy\n").unwrap();
    let sync = canon
        .fx
        .cmd(&["sync", "--canon", canon.dir.to_str().unwrap()])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(sync.status.success(), "{}", text(&sync.stderr));
    let check = canon
        .fx
        .cmd(&["check", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(1), "{}", text(&check.stderr));
    let payload: Value = serde_json::from_slice(&check.stdout).unwrap();
    let lines = payload["lines"].to_string();
    assert!(
        lines.contains(&format!(
            "{id} §R1 src/main.rs:1: TODO names no tracked item"
        )),
        "{lines}"
    );
}

#[test]
fn seeded_check_preserves_final_shell_continuation() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let script = source.join("standards/STD-01-todo-comments/checks/todo-item.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' 'STD-01 §R1 file: finding'\nexit 1\\\n",
    )
    .unwrap();
    let direct = canon.fx.command("sh").arg(&script).output().unwrap();
    assert_eq!(direct.status.code(), Some(1), "{}", text(&direct.stderr));
    canon.fx.git(&source, &["add", "-A"]);
    canon
        .fx
        .git(&source, &["commit", "-qm", "final continuation"]);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap();
    assert_ne!(id, "STD-01");
    canon.commit("seeded standard");
    let repo = canon.fx.elsewhere("continuation-adopter");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        repo.join("canon.toml"),
        format!("[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"{id}\"]\n"),
    )
    .unwrap();
    let sync = canon
        .fx
        .cmd(&["sync", "--canon", canon.dir.to_str().unwrap()])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(sync.status.success(), "{}", text(&sync.stderr));
    let check = canon
        .fx
        .cmd(&["check", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(
        check.status.code(),
        direct.status.code(),
        "{}",
        text(&check.stderr)
    );
    let payload: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert!(
        payload["lines"]
            .to_string()
            .contains(&format!("{id} §R1 file: finding"))
    );
}

#[test]
fn seeded_check_passes_hand_arguments_to_the_original_script() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let script = source.join("standards/STD-01-todo-comments/checks/todo-item.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' \"STD-01 §R1 file: finding $# $1 $2\"\nexit 1\n",
    )
    .unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon
        .fx
        .git(&source, &["commit", "-qm", "argument-taking script"]);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap();
    assert_ne!(id, "STD-01");
    canon.commit("seeded standard");
    let wrapped = canon.standard_dir(id).join("checks/todo-item.sh");
    let direct = canon
        .fx
        .command("sh")
        .arg(&script)
        .args(["alpha", "beta"])
        .output()
        .unwrap();
    let run = canon
        .fx
        .command("sh")
        .arg(&wrapped)
        .args(["alpha", "beta"])
        .output()
        .unwrap();
    assert_eq!(direct.status.code(), Some(1), "{}", text(&direct.stderr));
    assert_eq!(
        run.status.code(),
        direct.status.code(),
        "{}",
        text(&run.stderr)
    );
    assert_eq!(
        text(&direct.stdout),
        "STD-01 §R1 file: finding 2 alpha beta\n"
    );
    assert_eq!(
        text(&run.stdout),
        format!("{id} §R1 file: finding 2 alpha beta\n")
    );
}

#[test]
fn seeded_check_preserves_legacy_citation_in_predicate() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let script = source.join("standards/STD-01-todo-comments/checks/todo-item.sh");
    std::fs::write(
        &script,
        concat!(
            "#!/bin/sh\nif grep -Fq 'STD-01 §R1 legacy-marker' notes.txt; then\n",
            "  printf '%s\\n' 'STD-01 §R1 notes.txt: legacy marker'\n  exit 1\nfi\nexit 0\n"
        ),
    )
    .unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon.fx.git(&source, &["commit", "-qm", "predicate"]);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap();
    canon.commit("seeded standard");
    let repo = canon.fx.elsewhere("predicate-adopter");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        repo.join("canon.toml"),
        format!("[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"{id}\"]\n"),
    )
    .unwrap();
    std::fs::write(repo.join("notes.txt"), "STD-01 §R1 legacy-marker\n").unwrap();
    let sync = canon
        .fx
        .cmd(&["sync", "--canon", canon.dir.to_str().unwrap()])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(sync.status.success(), "{}", text(&sync.stderr));
    let check = canon
        .fx
        .cmd(&["check", "--json"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(1), "{}", text(&check.stderr));
    let payload: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert!(
        payload["lines"]
            .to_string()
            .contains(&format!("{id} §R1 notes.txt: legacy marker"))
    );
}

#[test]
fn create_from_copies_a_standard_with_every_rule_seeded_at_version_1() {
    let canon = Canon::new();
    let (source, commit) = seed_source(&canon);
    let reference = format!("example@{}", &commit[..12]);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap().to_owned();
    assert_eq!(out["op"], "create");
    assert_eq!(out["to_version"], 1);
    assert_eq!(out["rules"], json!(["R1", "R2"]));
    assert_eq!(
        out["follow_up"],
        json!([
            format!(
                "Show the diff of docs/standards/{id}-todo-comments/ to the owner, then commit it as {id} v1; amend commits nothing."
            ),
            format!(
                "Its rules are seeded from {reference}; an incident or a direction here replaces a rule's origin with amend."
            ),
        ])
    );
    assert!(
        out["directory"]
            .as_str()
            .unwrap()
            .ends_with(&format!("{id}-todo-comments"))
    );
    let main = canon.read(&id, "main");
    assert_eq!(field(&main, "version"), "1");
    assert_eq!(field(&main, "id"), format!("{id}-todo-comments"));
    assert!(main.contains("STD-01@<version> §Rn"), "{main}");
    let index = canon.read(&id, "rules.toml");
    assert_eq!(index.matches("origin = \"seeded\"").count(), 2, "{index}");
    assert_eq!(
        index.matches(&format!("refs = [\"{reference}\"]")).count(),
        2
    );
    assert_eq!(index.matches("added = { version = 1, date = ").count(), 2);
    assert!(index.contains("script = \"checks/todo-item.sh\""));
    assert!(
        canon
            .standard_dir(&id)
            .join("checks/todo-item.sh")
            .is_file()
    );
    let why = canon.read(&id, "why.md");
    assert_eq!(why.matches(&reference).count(), 2, "{why}");
    let log = canon.read(&id, "CHANGELOG.md");
    assert!(log.contains(&format!("Seeded from {reference}.")), "{log}");
    assert_eq!(log.lines().filter(|line| line.starts_with("- ")).count(), 1);
    canon.assert_lints();
}

#[test]
fn create_from_preserves_rule_literals_and_historical_citations() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let standard = source.join("standards/STD-01-todo-comments/STD-01.md");
    let original = std::fs::read_to_string(&standard).unwrap();
    let words = "The literal `STD-01` MUST remain; see `STD-01@1 §R1` and `STD-01 §R2`.";
    let updated = original
        .replace("version: 1\n", "version: 2\n")
        .replace("# TODO comments\n", "# STD-01 — TODO comments\n")
        .replace("A TODO SHOULD say what is left in one sentence.", words);
    std::fs::write(&standard, updated).unwrap();
    let why = source.join("standards/STD-01-todo-comments/why.md");
    let why_text = std::fs::read_to_string(&why).unwrap();
    std::fs::write(
        &why,
        why_text.replace("# Why: TODO comments", "# Why — STD-01 TODO comments"),
    )
    .unwrap();
    let checks = source.join("standards/STD-01-todo-comments/checks.md");
    let checks_text = std::fs::read_to_string(&checks).unwrap();
    std::fs::write(
        &checks,
        checks_text.replace(
            "# Checks: TODO comments",
            "# Machine checks — STD-01 TODO comments",
        ),
    )
    .unwrap();
    let exemplars = source.join("standards/STD-01-todo-comments/exemplars.md");
    let example = "An example cites `STD-01@1 §R1` and uses `STD-01` literally.";
    std::fs::write(
        &exemplars,
        format!("# Exemplars — STD-01 TODO comments\n\n{example}\n"),
    )
    .unwrap();
    let changelog = source.join("standards/STD-01-todo-comments/CHANGELOG.md");
    std::fs::write(
        &changelog,
        "# Changelog — STD-01 TODO comments\n\n- **v2:** Source history.\n",
    )
    .unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon
        .fx
        .git(&source, &["commit", "-qm", "literal citations"]);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap();
    assert_ne!(id, "STD-01");
    let main = canon.read(id, "main");
    assert_eq!(field(&main, "id"), format!("{id}-todo-comments"));
    assert!(
        main.contains(&format!("# {id} — TODO comments\n")),
        "{main}"
    );
    assert!(main.contains(words), "rule text changed: {main}");
    let copied_why = canon.read(id, "why.md");
    assert!(copied_why.starts_with(&format!("# Why — {id} TODO comments\n")));
    let copied_checks = canon.read(id, "checks.md");
    assert!(copied_checks.starts_with(&format!("# Machine checks — {id} TODO comments\n")));
    let copied_examples = canon.read(id, "exemplars.md");
    assert!(copied_examples.starts_with(&format!("# Exemplars — {id} TODO comments\n")));
    assert!(copied_examples.contains(example), "{copied_examples}");
    let copied_changelog = canon.read(id, "CHANGELOG.md");
    assert!(copied_changelog.starts_with(&format!("# Changelog — {id} TODO comments\n")));
    canon.assert_lints();
}

#[test]
fn create_from_refuses_a_source_it_cannot_copy_and_writes_nothing() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    canon.refused("source_not_found", seeded(&source, "no-such-branch"));
    let mut absent = seeded(&source, "HEAD");
    absent["from"]["standard"] = json!("STD-77");
    canon.refused("source_not_found", absent);
    let mut nowhere = seeded(&source, "HEAD");
    nowhere["from"]["canon"] = json!(canon.fx.elsewhere("not-a-canon").to_str().unwrap());
    canon.refused("source_not_found", nowhere);
    let mut drafted = seeded(&source, "HEAD");
    drafted["rules"] = json!([]);
    canon.refused("invalid_input", drafted);
}

#[test]
fn create_from_ignores_unsupported_sibling_directory_names() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let unrelated = source.join("standards/unrelated\\name");
    std::fs::create_dir_all(&unrelated).unwrap();
    std::fs::write(unrelated.join("note.txt"), b"unrelated").unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon
        .fx
        .git(&source, &["commit", "-qm", "unsupported sibling directory"]);

    let out = canon.amend(seeded(&source, "HEAD"));
    assert_eq!(out["op"], "create");
    assert_eq!(out["rules"], json!(["R1", "R2"]));
}

#[test]
fn create_from_ignores_invalid_names_in_other_standards() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let other = source.join("standards/STD-09-unrelated");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("bad\\name"), b"unrelated").unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon
        .fx
        .git(&source, &["commit", "-qm", "unrelated invalid name"]);
    canon.amend(seeded(&source, "HEAD"));
    canon.reset();

    let inside = source.join("standards/STD-01-todo-comments/bad\\name");
    std::fs::write(inside, b"invalid").unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon
        .fx
        .git(&source, &["commit", "-qm", "selected invalid name"]);
    canon.refused("path_outside_root", seeded(&source, "HEAD"));
}

#[test]
fn create_from_reads_only_the_named_standard_and_preserves_other_script_bytes() {
    use std::os::unix::fs::PermissionsExt;
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    // A file past the per-file cap in another standard of the source: only
    // STD-01's directory is read, so it does not stop the copy.
    let other = source.join("standards/STD-02-large");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("large.bin"), vec![b'x'; 5 << 20]).unwrap();
    // Non-UTF-8 bytes and unrelated identifiers survive rebinding, with mode kept.
    let script = source.join("standards/STD-01-todo-comments/checks/todo-item.sh");
    let mut bytes = std::fs::read(&script).unwrap();
    bytes.extend_from_slice(b"# \xff\xfe latin-1 bytes; STD-01@1 \xc2\xa7R1; STD-010 \xc2\xa7R1\n");
    std::fs::write(&script, &bytes).unwrap();
    let mode = std::fs::metadata(&script).unwrap().permissions().mode();
    assert_eq!(
        mode & 0o111,
        0o111,
        "the fixture's script is executable: {mode:o}"
    );
    canon.fx.git(&source, &["add", "-A"]);
    canon
        .fx
        .git(&source, &["commit", "-qm", "large and binary"]);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap().to_owned();
    let copied = canon.standard_dir(&id).join("checks/todo-item.sh");
    let copied_bytes = std::fs::read(&copied).unwrap();
    let suffix = b"# \xff\xfe latin-1 bytes; STD-01@1 \xc2\xa7R1; STD-010 \xc2\xa7R1\n";
    assert!(
        copied_bytes
            .windows(suffix.len())
            .any(|part| part == suffix)
    );
    let mode = std::fs::metadata(&copied).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111, "{mode:o}");
    canon.assert_lints();
    canon.reset();

    // A file past the cap in the named standard is that failure, with its
    // own code, not a source that is missing.
    let inside = source.join("standards/STD-01-todo-comments/large.bin");
    std::fs::write(inside, vec![b'x'; 5 << 20]).unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon.fx.git(&source, &["commit", "-qm", "large inside"]);
    canon.refused("file_too_large", seeded(&source, "HEAD"));
}

#[test]
fn create_from_copies_a_retired_rule_retired_in_version_1() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let retire = canon.fx.elsewhere("retire.json");
    let change = json!({
        "op": "retire", "standard": "STD-01", "expect_version": 1, "rule": "R2",
        "text": "Folded into R1.", "changelog": "retires R2.",
    });
    std::fs::write(&retire, change.to_string()).unwrap();
    let retired = canon.run(&[
        "amend",
        source.to_str().unwrap(),
        "--input",
        retire.to_str().unwrap(),
    ]);
    assert_eq!(retired.status.code(), Some(0), "{}", text(&retired.stderr));
    canon.fx.git(&source, &["add", "-A"]);
    canon.fx.git(&source, &["commit", "-qm", "retire R2"]);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap().to_owned();
    assert_eq!(out["rules"], json!(["R1", "R2"]));
    let main = canon.read(&id, "main");
    assert!(
        main.contains("- **R2.** *Retired in v1.* Folded into R1."),
        "{main}"
    );
    let index = canon.read(&id, "rules.toml");
    let table = &index[index.find("[R2]").unwrap()..];
    assert!(table.contains("state = \"retired\""), "{table}");
    assert!(
        table.contains("retired = { version = 1, date = "),
        "{table}"
    );
    assert!(canon.read(&id, "checks.md").contains("retired in v1"));
    canon.assert_lints();
}

/// Pad the source's portable script with comment lines to exactly `size`
/// bytes and commit it.
fn pad_script(canon: &Canon, source: &Path, size: usize) {
    let script = source.join("standards/STD-01-todo-comments/checks/todo-item.sh");
    let mut bytes = std::fs::read(&script).unwrap();
    if !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    let gap = size.checked_sub(bytes.len()).expect("script fits the size");
    // A two-byte `#\n` line is the smallest step; a one-byte gap ends the
    // script with a bare newline.
    bytes.extend(std::iter::repeat_n(b'#', gap.saturating_sub(1)));
    bytes.push(b'\n');
    assert_eq!(bytes.len(), size);
    std::fs::write(&script, &bytes).unwrap();
    canon.fx.git(source, &["add", "-A"]);
    canon.fx.git(source, &["commit", "-qm", "pad script"]);
}

#[test]
fn create_from_refuses_a_wrapped_script_past_the_file_cap_and_writes_nothing() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    // The source script sits exactly at the cap, so reading it passes; the
    // wrapper the copy adds would put the committed file past it.
    let cap = usize::try_from(canon_core::worktree::FILE_CAP).unwrap();
    pad_script(&canon, &source, cap);
    let error = canon.refused("file_too_large", seeded(&source, "HEAD"));
    assert!(error.to_string().contains("checks/todo-item.sh"), "{error}");
    canon.assert_lints();
}

#[test]
fn create_from_keeps_a_wrapped_script_that_fits_usable_by_lint_and_sync() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    // Room for the wrapper: the copy lands within the cap.
    let cap = usize::try_from(canon_core::worktree::FILE_CAP).unwrap();
    pad_script(&canon, &source, cap - 4096);
    let out = canon.amend(seeded(&source, "HEAD"));
    let id = out["standard"].as_str().unwrap().to_owned();
    let copied = canon.standard_dir(&id).join("checks/todo-item.sh");
    let size = std::fs::metadata(&copied).unwrap().len();
    assert!(size > (cap - 4096) as u64 && size <= cap as u64, "{size}");
    canon.assert_lints();
    canon.commit("seeded standard");
    // The committed copy reads back through the ordinary git read.
    let repo = canon.fx.elsewhere("adopter");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        repo.join("canon.toml"),
        format!("[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"{id}\"]\n"),
    )
    .unwrap();
    let sync = canon
        .fx
        .cmd(&["sync", "--canon", canon.dir.to_str().unwrap()])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(sync.status.success(), "{}", text(&sync.stderr));
}

#[test]
fn create_from_refuses_a_python_script_the_sh_wrapper_cannot_carry() {
    let canon = Canon::new();
    let (source, _) = seed_source(&canon);
    let std01 = source.join("standards/STD-01-todo-comments");
    std::fs::rename(
        std01.join("checks/todo-item.sh"),
        std01.join("checks/todo-item.py"),
    )
    .unwrap();
    let rules = std::fs::read_to_string(std01.join("rules.toml")).unwrap();
    std::fs::write(
        std01.join("rules.toml"),
        rules.replace("checks/todo-item.sh", "checks/todo-item.py"),
    )
    .unwrap();
    canon.fx.git(&source, &["add", "-A"]);
    canon.fx.git(&source, &["commit", "-qm", "python script"]);
    let error = canon.refused("invalid_input", seeded(&source, "HEAD"));
    assert!(error.to_string().contains("checks/todo-item.py"), "{error}");
    canon.assert_lints();
}
