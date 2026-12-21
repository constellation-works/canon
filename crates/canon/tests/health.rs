//! `canon health` through the built binary (design §10): every reading
//! equals a count made by hand on a fixture canon whose history, inbox,
//! adopter and files are known; a reading whose source is absent is
//! unavailable with its reason, never zero; and the command writes
//! nothing, not even the store.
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
    clippy::disallowed_types,
    reason = "a test builds a canon, opens the data directory to others and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use support::{Fixture, text};

/// STD-01's `rules.toml` after version 2, with R2's last change `changed`:
/// R1 portable, R2 review, R3 local, R4 local and partial, R5 merged into
/// R2, R6 retired and added on an unknown date.
fn rules(changed: &str) -> String {
    format!(
        r#"[R1]
state = "live"
cluster = "Form"
added = {{ version = 1, date = "2026-02-15" }}
origin = "foresight"
refs = ["Q-example-1"]
check = "portable"
script = "checks/todo-item.sh"

[R2]
state = "live"
cluster = "Form"
added = {{ version = 1, date = "2026-02-15" }}
changed = {changed}
origin = "seeded"
refs = ["other-canon@4f2a9c1"]
check = "review"

[R3]
state = "live"
cluster = "Form"
added = {{ version = 2, date = "2026-03-10" }}
origin = "incident"
refs = ["inc-1"]
check = "local"

[R4]
state = "live"
cluster = "Form"
added = {{ version = 2, date = "2026-03-10" }}
origin = "direction"
refs = ["note-a"]
check = "local"
partial = true

[R5]
state = "retired"
cluster = "Form"
added = {{ version = 1, date = "2026-02-15" }}
retired = {{ version = 2, date = "2026-03-10" }}
merged_into = "R2"
origin = "seeded"
refs = ["other-canon@4f2a9c1"]
check = "review"

[R6]
state = "retired"
cluster = "Form"
added = "unknown"
retired = {{ version = 2, date = "2026-03-10" }}
origin = "unrecorded"
check = "review"
"#
    )
}

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// STD-01's directory in the canon at `dir`.
fn standard(dir: &Path) -> PathBuf {
    dir.join("standards/STD-01-todo-comments")
}

/// Copy STD-01 under `id`, renaming its main file and internal references.
fn copy_standard(source: &Path, destination: &Path, id: &str) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let permissions = entry.metadata().unwrap().permissions();
        let name = entry.file_name().to_string_lossy().replace("STD-01", id);
        let target = destination.join(name);
        if entry.file_type().unwrap().is_dir() {
            copy_standard(&entry.path(), &target, id);
        } else {
            let text = std::fs::read_to_string(entry.path()).unwrap();
            std::fs::write(&target, text.replace("STD-01", id)).unwrap();
            std::fs::set_permissions(target, permissions).unwrap();
        }
    }
}

/// Commit everything in `dir`.
fn commit(fx: &Fixture, dir: &Path, message: &str) {
    fx.git(dir, &["add", "-A"]);
    fx.git(dir, &["commit", "-q", "-m", message]);
}

/// Append `line` to STD-01's `CHANGELOG.md`.
fn release(dir: &Path, line: &str) {
    let path = standard(dir).join("CHANGELOG.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, format!("{text}{line}\n")).unwrap();
}

/// The fixture canon in three commits: v1 as shipped; v2 adding R3 and R4,
/// retiring R5 into R2 and R6, changing R2, with a budget of 3 and the
/// adopters `one` and `two`; v3 changing R2 again. Returns its root.
fn canon(fx: &Fixture) -> PathBuf {
    let dir = fx.canon("canon");
    fx.git(&dir, &["init", "-q"]);
    commit(fx, &dir, "canon v1");

    let rules_path = standard(&dir).join("rules.toml");
    std::fs::write(
        &rules_path,
        rules(r#"{ version = 2, date = "2026-03-10" }"#),
    )
    .unwrap();
    release(&dir, "- v2 (2026-03-10): R3 and R4; R5 merged into R2.");
    let mut config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    config.push_str("\n[canon.budget.\"STD-01\"]\nrules = 3\n");
    for name in ["one", "two"] {
        config.push_str(&format!(
            "\n[[canon.adopter]]\nname = \"{name}\"\nurl = \"https://example.invalid/{name}\"\nbranch = \"main\"\n"
        ));
    }
    std::fs::write(dir.join("canon.toml"), config).unwrap();
    commit(fx, &dir, "canon v2");

    std::fs::write(
        &rules_path,
        rules(r#"{ version = 3, date = "2026-04-20" }"#),
    )
    .unwrap();
    release(&dir, "- v3 (2026-04-20): reworded R2.");
    commit(fx, &dir, "canon v3");
    dir
}

/// The clone `<clones>/one`, adopting STD-01 with gates on R3 and R4, on
/// R5 (retired) and on R9 (no such rule), at `origin/main`. `two` has no
/// clone. Returns `<clones>`.
fn clones(fx: &Fixture) -> PathBuf {
    let clones = fx.elsewhere("clones");
    let clone = clones.join("one");
    std::fs::create_dir_all(&clone).unwrap();
    std::fs::write(
        clone.join("canon.toml"),
        concat!(
            "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n\n",
            "[adopt.gates]\n\"STD-01 §R3\" = \"make r3\"\n\"STD-01 §R4\" = \"make r4\"\n",
            "\"STD-01 §R5\" = \"make r5\"\n\"STD-01 §R9\" = \"make r9\"\n",
        ),
    )
    .unwrap();
    fx.git(&clone, &["init", "-q", "-b", "main"]);
    commit(fx, &clone, "adopt");
    fx.git(&clone, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    clones
}

/// `canon <args>` run in `dir` with `--json`, which must exit 0.
fn json_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let out = fx.cmd(&all).current_dir(dir).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{args:?}: {}",
        text(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// `canon health <dir> <args> --json`, which must exit 0.
fn health(fx: &Fixture, dir: &Path, args: &[&str]) -> Value {
    let dir = dir.display().to_string();
    let mut all = vec!["health", dir.as_str()];
    all.extend_from_slice(args);
    json_in(fx, Path::new("."), &all)
}

/// The reading `id` of a health payload.
fn reading<'a>(payload: &'a Value, id: &str) -> &'a Value {
    payload["readings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|reading| reading["reading"] == id)
        .unwrap_or_else(|| panic!("no {id}: {payload:#}"))
}

/// Whether `reading`, or a part of one, is unavailable for `reason` and
/// carries no values.
fn unavailable(reading: &Value, reason: &str) {
    assert_eq!(
        (&reading["available"], &reading["reason"]),
        (&json!(false), &json!(reason)),
        "{reading:#}"
    );
    let keys: Vec<&String> = reading
        .as_object()
        .unwrap()
        .keys()
        .filter(|key| *key != "reading")
        .collect();
    assert_eq!(
        keys,
        ["available", "reason"],
        "an unavailable reading carries no values: {reading:#}"
    );
}

/// File the inbox of the scenario against the canon at `dir`: three gaps
/// and a miss on R3, a gap on no rule, two corrections in `alpha` and one
/// filed without one, so under the canon directory's name. Gap 1 is
/// applied as v4 and gap 2 as v5; the miss is rejected. Returns the day
/// gap 1 was filed, `YYYY-MM-DD`.
fn file_inbox(fx: &Fixture, dir: &Path) -> String {
    let change = fx.elsewhere("change.json");
    std::fs::write(
        &change,
        concat!(
            r#"{"op":"editorial","standard":"STD-01","expect_version":3,"rule":"R2","#,
            r#""text":"A TODO SHOULD say, in one sentence, what is left.","#,
            r#""changelog":"reworded R2."}"#,
        ),
    )
    .unwrap();
    let change = change.to_str().unwrap();
    let correction = |repo: Option<&'static str>| {
        let mut args = vec![
            "gap",
            "--correction",
            "--rule",
            "STD-01@3 §R1",
            "--text",
            "x",
            "--quote",
            "y",
            "--source",
            "s-1",
        ];
        if let Some(repo) = repo {
            args.extend_from_slice(&["--repo", repo]);
        }
        args
    };
    let steps: Vec<Vec<&str>> = vec![
        vec!["gap", "--rule", "STD-01@3 §R3", "--text", "one"],
        vec!["gap", "--rule", "STD-01@3 §R3", "--text", "two"],
        vec!["gap", "--rule", "STD-01@3 §R3", "--text", "three"],
        vec!["gap", "--miss", "--rule", "STD-01@3 §R3", "--text", "four"],
        vec!["gap", "--rule", "new", "--text", "five"],
        correction(Some("alpha")),
        correction(Some("alpha")),
        correction(None),
        vec!["inbox", "draft", "1", "--input", change],
        vec!["inbox", "draft", "2", "--input", change],
        vec!["inbox", "resolve", "1", "--applied", "STD-01@4"],
        vec!["inbox", "resolve", "2", "--applied", "STD-01@5"],
        vec!["inbox", "resolve", "4", "--rejected", "no"],
    ];
    for args in &steps {
        json_in(fx, dir, args);
    }
    let shown = json_in(fx, dir, &["inbox", "show", "1"]);
    shown["filed"].as_str().unwrap()[..10].to_owned()
}

/// The payload with what moves from run to run replaced, for a golden: the
/// paths and commits, the dates of the window and of today, and the empty
/// months after the fixture's last change.
fn stable(mut payload: Value, today: &str) -> Value {
    payload["dir"] = json!("<canon>");
    payload["commit"] = json!("<commit>");
    for reading in payload["readings"].as_array_mut().unwrap() {
        match reading["reading"].as_str().unwrap() {
            "corrections" => reading["weeks"] = json!("<12 weeks through this one>"),
            "rule_changes" => {
                let months = reading["months"].as_array_mut().unwrap();
                months.truncate(3);
            }
            "upkeep" => {
                reading["since"] = json!("<commit>");
                reading["last"]["date"] = json!("<today>");
            }
            _ => {}
        }
    }
    let shown = serde_json::to_string_pretty(&payload).unwrap();
    serde_json::from_str(&shown.replace(today, "<today>")).unwrap()
}

/// The text view with what moves from run to run replaced: the window's
/// weeks, today, and the empty months after the fixture's last change.
fn stable_text(view: &str, today: &str) -> String {
    let mut out = String::new();
    for line in view.lines() {
        if line.starts_with("  weeks ") {
            out.push_str("  weeks <12 weeks through this one>\n");
            continue;
        }
        let month = line.trim_start();
        if month.len() > 9
            && month.as_bytes()[4] == b'-'
            && month[7..].starts_with("  added 0, changed 0, merged 0, retired 0")
            && !month.starts_with("2026-02")
            && !month.starts_with("2026-03")
            && !month.starts_with("2026-04")
        {
            continue;
        }
        out.push_str(&line.replace(today, "<today>"));
        out.push('\n');
    }
    out
}

#[test]
fn every_reading_equals_a_count_made_by_hand() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let clones = clones(&fx);
    let today = file_inbox(&fx, &dir);
    release(&dir, &format!("- v4 ({today}): reworded R2."));
    release(&dir, "- v5: undated.");
    std::fs::write(
        dir.join("standards/foresight.toml"),
        "[Q-secrets-1]\nrule = \"STD-01 §R1\"\n",
    )
    .unwrap();
    commit(&fx, &dir, "v4, v5 and foresight");
    let closed = json_in(&fx, &dir, &["upkeep", "close"]);
    commit(&fx, &dir, "upkeep pass");
    let clones_arg = clones.display().to_string();

    let payload = health(&fx, &dir, &["--clones", &clones_arg]);

    assert_eq!(
        reading(&payload, "rules")["standards"],
        json!([{"id": "STD-01", "live": 4, "retired": 2, "budget": 3, "over": true}])
    );
    assert_eq!(
        reading(&payload, "coverage")["standards"],
        json!([{"id": "STD-01", "portable": 1, "local": 1, "partial": 1, "review": 1}])
    );
    let adopters = &reading(&payload, "coverage")["per_adopter"]["adopters"];
    assert_eq!(
        adopters[0],
        json!({
            "name": "one", "reason": null, "error": null, "portable": 1, "gated": 1,
            "partial": 1, "ungated": 0, "review": 1, "stale": ["STD-01 §R5", "STD-01 §R9"],
        })
    );
    assert_eq!(
        (
            &adopters[1]["name"],
            &adopters[1]["reason"],
            &adopters[1]["gated"]
        ),
        (&json!("two"), &json!("not_cloned"), &Value::Null)
    );
    assert_eq!(
        reading(&payload, "origins")["origins"],
        json!([
            {"origin": "incident", "rules": 1},
            {"origin": "direction", "rules": 1},
            {"origin": "foresight", "rules": 1},
            {"origin": "seeded", "rules": 1},
            {"origin": "unrecorded", "rules": 0},
        ])
    );

    let corrections = reading(&payload, "corrections");
    assert_eq!(corrections["weeks"].as_array().unwrap().len(), 12);
    let repos = corrections["repos"].as_array().unwrap();
    let rows: Vec<(Value, Value, Value)> = repos
        .iter()
        .map(|repo| {
            (
                repo["repo"].clone(),
                repo["total"].clone(),
                repo["weeks"][11].clone(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (json!("alpha"), json!(2), json!(2)),
            (json!("canon"), json!(1), json!(1)),
        ],
        "filed this week; a repo not given is the directory's name"
    );
    assert_eq!(payload["inbox_bad"], 0);

    let by_rule = reading(&payload, "inbox_by_rule");
    assert_eq!(
        by_rule["rules"],
        json!([
            {"rule": "STD-01 §R3", "kind": "gap", "open": 1, "drafted": 0, "applied": 2,
             "rejected": 0, "covered": 0},
            {"rule": "STD-01 §R3", "kind": "miss", "open": 0, "drafted": 0, "applied": 0,
             "rejected": 1, "covered": 0},
            {"rule": "new", "kind": "gap", "open": 1, "drafted": 0, "applied": 0,
             "rejected": 0, "covered": 0},
        ])
    );
    assert_eq!(
        by_rule["answered"],
        json!([
            {"kind": "gap", "answered": 1, "undated": 1, "early": 0, "median_days": 0,
             "max_days": 0},
            {"kind": "miss", "answered": 0, "undated": 0, "early": 0, "median_days": null,
             "max_days": null},
        ]),
        "v4 is dated the day gap 1 was filed; v5 has no date"
    );

    let changes = reading(&payload, "rule_changes");
    let months = changes["months"].as_array().unwrap();
    assert_eq!(
        months[..3],
        [
            json!({"month": "2026-02", "added": 3, "changed": 0, "merged": 0, "retired": 0}),
            json!({"month": "2026-03", "added": 2, "changed": 1, "merged": 1, "retired": 1}),
            json!({"month": "2026-04", "added": 0, "changed": 1, "merged": 0, "retired": 0}),
        ],
        "R2 changed twice, each version once; R5 merged is not also retired"
    );
    assert!(
        months[3..]
            .iter()
            .all(|month| month["added"] == 0 && month["changed"] == 0),
        "zero-filled to this month"
    );
    assert!(
        months.last().unwrap()["month"]
            .as_str()
            .unwrap()
            .starts_with(&today[..7]),
        "{months:?}"
    );
    assert_eq!(changes["unknown_added"], 1);

    let status = json_in(&fx, &dir, &["status"]);
    let upkeep = reading(&payload, "upkeep");
    for field in ["every", "changes", "due", "since", "unknown"] {
        assert_eq!(upkeep[field], status["upkeep"][field], "{field}");
    }
    let last = &reading(&payload, "upkeep")["last"];
    assert_eq!(last["date"], today);
    assert_eq!(last["changes"], closed["changes"]);
    assert_eq!(
        closed["line"],
        format!(
            "- {today} · {} changes · retired {} · merged {} · gated {} · kept {}",
            last["changes"], last["retired"], last["merged"], last["gated"], last["kept"]
        )
    );

    let listed = json_in(&fx, &dir, &["foresight"]);
    let total = listed["questions"].as_array().unwrap().len();
    let foresight = reading(&payload, "foresight");
    assert_eq!(foresight["questions"], total);
    assert_eq!(foresight["answered"], 1);
    let unanswered = foresight["unanswered"].as_array().unwrap();
    assert_eq!(unanswered.len(), total - 1);
    assert!(!unanswered.contains(&json!("Q-secrets-1")));

    let shown = serde_json::to_string_pretty(&stable(payload, &today)).unwrap();
    goldens().assert("output/health.json", &format!("{shown}\n"));
    let human = fx.run(&[
        "health",
        &dir.display().to_string(),
        "--clones",
        &clones_arg,
    ]);
    assert_eq!(human.status.code(), Some(0), "{}", text(&human.stderr));
    goldens().assert(
        "output/health.txt",
        &stable_text(&text(&human.stdout), &today),
    );
}

#[test]
fn an_absent_source_is_unavailable_with_its_reason_and_nothing_is_written() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let listing = || {
        std::fs::read_dir(fx.root()).map_or_else(
            |_| Vec::new(),
            |entries| {
                entries
                    .map(|entry| entry.unwrap().file_name())
                    .collect::<Vec<_>>()
            },
        )
    };
    let before = listing();

    let payload = health(&fx, &dir, &[]);

    unavailable(&reading(&payload, "coverage")["per_adopter"], "no_clones");
    unavailable(reading(&payload, "corrections"), "inbox_unused");
    unavailable(reading(&payload, "inbox_by_rule"), "inbox_unused");
    unavailable(&reading(&payload, "upkeep")["last"], "no_pass");
    unavailable(reading(&payload, "foresight"), "no_foresight");
    assert!(payload["inbox_bad"].is_null());
    let ids: Vec<&str> = payload["readings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|reading| reading["reading"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "rules",
            "coverage",
            "origins",
            "corrections",
            "inbox_by_rule",
            "rule_changes",
            "upkeep",
            "foresight",
        ],
        "the settled readings, in order"
    );
    for id in ["rules", "coverage", "origins", "rule_changes", "upkeep"] {
        assert_eq!(reading(&payload, id)["available"], true, "{id}");
    }
    assert_eq!(
        listing(),
        before,
        "health creates no store and writes no audit line"
    );
    let status = fx.run(&["status", &dir.display().to_string()]);
    assert_eq!(status.status.code(), Some(0));
    let git = fx
        .command("git")
        .arg("-C")
        .arg(&dir)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(git.stdout.is_empty(), "the canon is untouched");
}

#[test]
fn oversized_standard_ids_are_consistent_in_lint_and_health() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let fixture_index = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixture/canon/standards/STD-01-todo-comments/rules.toml");
    std::fs::copy(fixture_index, standard(&dir).join("rules.toml")).unwrap();
    commit(&fx, &dir, "restore the fixture's lintable index");
    let baseline = health(&fx, &dir, &[]);
    let ordinary_before = reading(&baseline, "rules")["standards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|standard| standard["id"] == "STD-01")
        .unwrap()
        .clone();

    for id in ["STD-4294967295", "STD-4294967296"] {
        copy_standard(
            &standard(&dir),
            &dir.join(format!("standards/{id}-todo-comments")),
            id,
        );
    }
    commit(&fx, &dir, "add large standard ids");

    let lint = fx
        .cmd(&["--root", "data", "lint", "--rev", "HEAD", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(
        lint.status.code(),
        Some(0),
        "{}\n{}",
        text(&lint.stderr),
        text(&lint.stdout)
    );
    let lint: Value = serde_json::from_slice(&lint.stdout).unwrap();
    let lint_standards = lint["standards"].as_array().unwrap();
    let lint_ids: Vec<&str> = lint_standards
        .iter()
        .map(|standard| standard["id"].as_str().unwrap())
        .collect();
    assert_eq!(lint_ids, ["STD-01", "STD-4294967295", "STD-4294967296"]);

    let report = health(&fx, &dir, &[]);
    let health_standards = reading(&report, "rules")["standards"].as_array().unwrap();
    let ordinary_after = health_standards
        .iter()
        .find(|standard| standard["id"] == "STD-01")
        .unwrap();
    assert_eq!(ordinary_after, &ordinary_before);
    for id in ["STD-4294967295", "STD-4294967296"] {
        let lint_standard = lint_standards
            .iter()
            .find(|standard| standard["id"] == id)
            .unwrap();
        let health_standard = health_standards
            .iter()
            .find(|standard| standard["id"] == id)
            .unwrap();
        assert_eq!(lint_standard["live"], health_standard["live"], "{id}");
    }
}

#[test]
fn an_empty_store_is_a_measured_zero_and_an_unreadable_one_loses_only_the_inbox() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let other = fx.elsewhere("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(
        other.join("canon.toml"),
        "[canon]\nformat = 1\nname = \"other\"\npath = \"standards\"\n",
    )
    .unwrap();
    json_in(
        &fx,
        &other,
        &["gap", "--rule", "new", "--text", "elsewhere"],
    );

    let payload = health(&fx, &dir, &[]);
    let corrections = reading(&payload, "corrections");
    assert_eq!(corrections["available"], true, "{corrections:#}");
    assert_eq!(corrections["repos"], json!([]));
    assert_eq!(reading(&payload, "inbox_by_rule")["rules"], json!([]));

    std::fs::set_permissions(fx.root(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let payload = health(&fx, &dir, &[]);
    std::fs::set_permissions(fx.root(), std::fs::Permissions::from_mode(0o700)).unwrap();
    unavailable(reading(&payload, "corrections"), "store_permissions");
    unavailable(reading(&payload, "inbox_by_rule"), "store_permissions");
    assert_eq!(reading(&payload, "rules")["available"], true);
}

#[test]
fn a_bad_upkeep_line_a_bad_foresight_file_and_a_shallow_clone_are_unavailable() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    std::fs::write(
        dir.join("standards/UPKEEP.md"),
        "# Upkeep passes\n\n- not a pass\n",
    )
    .unwrap();
    std::fs::write(dir.join("standards/foresight.toml"), "[Q-secrets-1]\n").unwrap();
    commit(&fx, &dir, "bad files");

    let payload = health(&fx, &dir, &[]);
    unavailable(&reading(&payload, "upkeep")["last"], "upkeep_line_invalid");
    unavailable(reading(&payload, "foresight"), "foresight_invalid");

    let shallow = fx.elsewhere("shallow");
    let source = format!("file://{}", dir.display());
    let parent = shallow.parent().unwrap().to_path_buf();
    fx.git(
        &parent,
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            &source,
            &shallow.display().to_string(),
        ],
    );
    let payload = health(&fx, &shallow, &[]);
    unavailable(reading(&payload, "rule_changes"), "shallow_clone");
    let upkeep = reading(&payload, "upkeep");
    assert_eq!(
        (&upkeep["changes"], &upkeep["unknown"]),
        (&Value::Null, &json!("shallow_clone"))
    );
}

#[test]
fn a_canon_that_is_not_one_fails_with_its_code() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("empty");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("README.md"), "x\n").unwrap();
    fx.git(&dir, &["init", "-q"]);
    commit(&fx, &dir, "nothing");
    let out = fx.run(&["health", &dir.display().to_string(), "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_found");
}

#[test]
fn a_change_on_a_merged_branch_counts_though_the_merge_matches_the_other_side() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let rules_path = standard(&dir).join("rules.toml");
    let v5 = rules(r#"{ version = 5, date = "2026-06-06" }"#);
    fx.git(&dir, &["checkout", "-q", "-b", "side"]);
    std::fs::write(
        &rules_path,
        rules(r#"{ version = 4, date = "2026-05-05" }"#),
    )
    .unwrap();
    commit(&fx, &dir, "side v4");
    std::fs::write(&rules_path, &v5).unwrap();
    commit(&fx, &dir, "side v5");
    fx.git(&dir, &["checkout", "-q", "-"]);
    std::fs::write(&rules_path, &v5).unwrap();
    commit(&fx, &dir, "main v5");
    fx.git(
        &dir,
        &["merge", "-q", "--no-ff", "-m", "merge side", "side"],
    );

    let payload = health(&fx, &dir, &[]);

    let months = reading(&payload, "rule_changes")["months"]
        .as_array()
        .unwrap()
        .clone();
    let changed = |month: &str| {
        months
            .iter()
            .find(|row| row["month"] == month)
            .map(|row| row["changed"].clone())
            .unwrap()
    };
    assert_eq!(
        (changed("2026-05"), changed("2026-06")),
        (json!(1), json!(1)),
        "v4 lives only on the side the merge's tree matches the other parent of"
    );
}

#[test]
fn a_date_that_is_not_one_is_undated_and_the_reading_ends() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    std::fs::write(
        standard(&dir).join("rules.toml"),
        rules(r#"{ version = 4, date = "TBD 2026" }"#),
    )
    .unwrap();
    commit(&fx, &dir, "a bad date");

    let payload = health(&fx, &dir, &[]);

    let changes = reading(&payload, "rule_changes");
    assert_eq!(changes["available"], true, "{changes:#}");
    assert_eq!(changes["undated"], 1);
    let months = changes["months"].as_array().unwrap();
    assert!(
        months
            .iter()
            .all(|row| row["month"].as_str().unwrap().starts_with("20")),
        "{months:?}"
    );
}

#[test]
fn a_command_backend_is_the_inbox_and_no_store_is_created() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let answers = fx.elsewhere("answers");
    std::fs::create_dir_all(&answers).unwrap();
    let list = answers.join("list.json");
    let item = |id: &str, kind: &str, repo: &str| {
        json!({
            "id": id, "canon": "example", "kind": kind, "rule": "STD-01@3 §R1",
            "repo": repo, "at": null, "text": "t",
            "quote": if kind == "correction" { json!("q") } else { Value::Null },
            "source": if kind == "correction" { json!("s") } else { Value::Null },
            "state": "open", "outcome": null, "draft": null,
            "filed": "2026-01-05T00:00:00Z", "updated": "2026-01-05T00:00:00Z"
        })
    };
    let listing = json!({"items": [
        item("tok-1", "correction", "alpha"),
        item("tok-2", "gap", "alpha"),
    ]});
    std::fs::write(&list, listing.to_string()).unwrap();
    let program = answers.join("backend");
    std::fs::write(
        &program,
        format!("#!/bin/sh\ncat > /dev/null\ncat '{}'\n", list.display()),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let root = fx.root();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = root.join("config.toml");
    std::fs::write(
        &config,
        format!("[inbox]\ncommand = [{:?}]\n", program.display().to_string()),
    )
    .unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();

    let payload = health(&fx, &dir, &[]);

    let corrections = reading(&payload, "corrections");
    assert_eq!(corrections["available"], true, "{corrections:#}");
    assert_eq!(corrections["repos"][0]["repo"], "alpha");
    assert_eq!(corrections["repos"][0]["total"], 1);
    let by_rule = reading(&payload, "inbox_by_rule");
    assert_eq!(by_rule["rules"][0]["rule"], "STD-01 §R1");
    assert_eq!(by_rule["rules"][0]["open"], 1);
    let entries: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["config.toml"], "the store is never created");
}

#[test]
fn only_a_parseable_standard_root_index_counts() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let valid = std::fs::read_to_string(standard(&dir).join("rules.toml")).unwrap();
    std::fs::create_dir_all(dir.join("standards/notes")).unwrap();
    std::fs::write(dir.join("standards/notes/rules.toml"), &valid).unwrap();
    std::fs::create_dir_all(dir.join("standards/STD-02-broken")).unwrap();
    std::fs::write(dir.join("standards/STD-02-broken/rules.toml"), "not toml [").unwrap();
    std::fs::create_dir_all(dir.join("standards/STD-03-extra/sub")).unwrap();
    std::fs::write(dir.join("standards/STD-03-extra/sub/rules.toml"), &valid).unwrap();
    commit(&fx, &dir, "decoy indexes");

    let payload = health(&fx, &dir, &[]);

    assert_eq!(
        reading(&payload, "rules")["standards"],
        json!([{"id": "STD-01", "live": 4, "retired": 2, "budget": 3, "over": true}]),
        "a valid standard-root index counts; malformed, non-standard and nested files do not"
    );
}
