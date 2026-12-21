//! `canon upkeep` through the built binary (design §8.2): a pass lists the
//! overlapping pairs, reads the inbox's items, and marks every kind whose
//! sources are absent as not computed; `keep` writes `kept` on a live rule
//! and refuses anything else; `close` appends exactly one line to
//! `UPKEEP.md`, counting what changed since the last pass.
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
    reason = "a test builds a canon with files and git, and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use support::{Fixture, text};

/// A third rule for the example canon's STD-01, worded to overlap both
/// others.
const R3: &str = "- **R3.** A TODO comment MUST name a tracked item and say what is left.\n";

/// Its `rules.toml` table.
const R3_FACTS: &str = r#"
[R3]
state = "live"
cluster = "Form"
added = { version = 1, date = "2026-02-15" }
origin = "direction"
refs = ["note-a"]
check = "review"
"#;

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// The example canon with [`R3`] added to STD-01, committed. Returns the
/// canon's root.
fn canon(fx: &Fixture) -> PathBuf {
    let dir = fx.canon("canon");
    let standard = standard(&dir);
    let main = standard.join("STD-01.md");
    let text = std::fs::read_to_string(&main).unwrap();
    let text = text.replace(
        "- **R2.** A TODO SHOULD say what is left in one sentence.\n",
        &format!("- **R2.** A TODO SHOULD say what is left in one sentence.\n{R3}"),
    );
    std::fs::write(&main, text).unwrap();
    let rules = standard.join("rules.toml");
    let facts = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, format!("{facts}{R3_FACTS}")).unwrap();
    fx.git(&dir, &["init", "-q"]);
    commit(fx, &dir, "canon v1");
    dir
}

/// STD-01's directory in the canon at `dir`.
fn standard(dir: &Path) -> PathBuf {
    dir.join("standards/STD-01-todo-comments")
}

/// Commit everything in `dir`.
fn commit(fx: &Fixture, dir: &Path, message: &str) {
    fx.git(dir, &["add", "-A"]);
    fx.git(dir, &["commit", "-q", "-m", message]);
}

/// Run git in `dir`, committing at `date` (RFC 2822 or ISO 8601) when
/// given, so a signal can be older than the day a rule was kept.
fn git_at(fx: &Fixture, dir: &Path, date: Option<&str>, args: &[&str]) {
    let mut cmd = fx.command("git");
    cmd.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid");
    if let Some(date) = date {
        cmd.env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// Declare each of `names` an adopter of the canon at `dir`, committed.
fn declare(fx: &Fixture, dir: &Path, names: &[&str]) {
    let mut config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    for name in names {
        config.push_str(&format!(
            "\n[[canon.adopter]]\nname = \"{name}\"\nurl = \"https://example.invalid/{name}\"\nbranch = \"main\"\n"
        ));
    }
    std::fs::write(dir.join("canon.toml"), config).unwrap();
    commit(fx, dir, "adopters");
}

/// Write `files` into the clone `<clones>/<name>`, creating it, and commit
/// them as `message` at `date`, moving `origin/main` to the commit.
fn adopter_commit(
    fx: &Fixture,
    clone: &Path,
    files: &[(&str, &str)],
    message: &str,
    date: Option<&str>,
) {
    if !clone.join(".git").exists() {
        std::fs::create_dir_all(clone).unwrap();
        git_at(fx, clone, None, &["init", "-q", "-b", "main"]);
    }
    for (path, body) in files {
        let path = clone.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    git_at(fx, clone, None, &["add", "-A"]);
    git_at(fx, clone, date, &["commit", "-q", "-m", message]);
    git_at(
        fx,
        clone,
        None,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
}

/// An adopter's `canon.toml` declaring a deviation from `rule`.
fn deviating(rule: &str) -> String {
    format!(
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n\n[[adopt.deviation]]\nrule = \"{rule}\"\ndecision = \"docs/decisions.md\"\n"
    )
}

/// The rules of the candidates of kind `name` in a pass.
fn rules_of(pass: &Value, name: &str) -> Vec<String> {
    kind(pass, name)["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|candidate| Some(candidate["rule"].as_str()?.to_owned()))
        .collect()
}

/// `canon upkeep <args> <dir> --json`, which must exit 0.
fn upkeep(fx: &Fixture, dir: &Path, args: &[&str]) -> Value {
    let dir = dir.display().to_string();
    let mut all = vec!["upkeep"];
    all.extend_from_slice(args);
    all.extend_from_slice(&[dir.as_str(), "--json"]);
    let out = fx.run(&all);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The kind named `name` in a pass.
fn kind<'a>(pass: &'a Value, name: &str) -> &'a Value {
    pass["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kind| kind["kind"] == name)
        .unwrap()
}

/// The pass's JSON with its commits replaced, for a golden.
fn stable(mut pass: Value) -> Value {
    pass["dir"] = json!("<canon>");
    pass["commit"] = json!("<commit>");
    pass
}

#[test]
fn a_pass_lists_overlapping_pairs_and_never_reports_an_absent_source_as_empty() {
    let fx = Fixture::new();
    let dir = canon(&fx);

    let pass = upkeep(&fx, &dir, &[]);

    for name in ["unused", "unproven", "contested"] {
        let selection = kind(&pass, name);
        assert_eq!(selection["computed"], false, "{name}");
        assert_eq!(selection["missing"], json!(["adopters"]), "{name}");
        assert_eq!(selection["candidates"], json!([]), "{name}");
    }
    let missed = kind(&pass, "missed");
    assert_eq!(
        (
            &missed["computed"],
            &missed["missing"],
            &missed["candidates"]
        ),
        (&json!(true), &json!([]), &json!([])),
        "the inbox is read, and empty"
    );
    let overlapping = kind(&pass, "overlapping");
    assert_eq!(overlapping["computed"], true);
    assert_eq!(overlapping["missing"], json!(["adopters"]));
    let pairs: Vec<(String, String)> = overlapping["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            (
                pair["first"]["rule"].as_str().unwrap().to_owned(),
                pair["second"]["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [
            ("STD-01 §R1".to_owned(), "STD-01 §R3".to_owned()),
            ("STD-01 §R2".to_owned(), "STD-01 §R3".to_owned()),
        ],
        "R1 and R2 share one word, too few to overlap"
    );
    assert!(pass["since"].is_null());
    assert_eq!(pass["changes"], 1);
    let shown = serde_json::to_string_pretty(&stable(pass)).unwrap();
    goldens().assert("output/upkeep.json", &format!("{shown}\n"));

    let human = fx.run(&["upkeep", &dir.display().to_string()]);
    assert_eq!(human.status.code(), Some(0), "{}", text(&human.stderr));
    goldens().assert("output/upkeep.txt", &text(&human.stdout));
    assert!(text(&human.stderr).contains("not computed: unused, unproven, contested"));
}

#[test]
fn keep_and_close_ignore_a_foresight_directory() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    std::fs::create_dir(dir.join("standards/foresight.toml")).unwrap();
    let kept = upkeep(
        &fx,
        &dir,
        &["keep", "STD-01 §R2", "--reason", "still useful"],
    );
    assert_eq!(kept["rule"], "STD-01 §R2");
    let closed = upkeep(&fx, &dir, &["close"]);
    assert_eq!(closed["file"], "standards/UPKEEP.md");
}

#[test]
fn keep_writes_kept_on_a_live_rule_and_writes_again_with_a_new_reason() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let rules = standard(&dir).join("rules.toml");

    let kept = upkeep(&fx, &dir, &["keep", "std-1 r2", "--reason", "still argued"]);
    assert_eq!(kept["rule"], "STD-01 §R2");
    assert_eq!(kept["reason"], "still argued");
    assert_eq!(kept["replaced"], false);
    assert_eq!(kept["file"], "standards/STD-01-todo-comments/rules.toml");
    let written = std::fs::read_to_string(&rules).unwrap();
    let date = kept["date"].as_str().unwrap();
    assert!(
        written.contains(&format!(
            "kept = {{ date = \"{date}\", reason = \"still argued\" }}"
        )),
        "{written}"
    );
    let lint = fx.run(&["lint", &dir.display().to_string()]);
    assert!(
        !text(&lint.stdout).contains("kept"),
        "the written kept passes lint: {}",
        text(&lint.stdout)
    );

    let again = upkeep(&fx, &dir, &["keep", "STD-01 §R2", "--reason", "kept again"]);
    assert_eq!(again["replaced"], true);
    let written = std::fs::read_to_string(&rules).unwrap();
    assert_eq!(written.matches("kept = ").count(), 1, "{written}");
}

#[test]
fn a_reason_with_quotes_backslashes_tabs_and_unicode_survives_the_toml_it_is_written_in() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let rules = standard(&dir).join("rules.toml");
    let reason = "quote \" and \\ slash,\ttab, del\u{7f}, café — 名";
    let escaped = "quote \\\" and \\\\ slash,\\u0009tab, del\\u007F, café — 名";

    let kept = upkeep(&fx, &dir, &["keep", "STD-01 §R2", "--reason", reason]);
    assert_eq!(kept["reason"], reason);
    let written = std::fs::read_to_string(&rules).unwrap();
    let line = format!(
        "kept = {{ date = \"{}\", reason = \"{escaped}\" }}",
        kept["date"].as_str().unwrap()
    );
    assert!(written.contains(&line), "{written}");

    // Keeping another rule reads the file back and writes it again: the
    // escaped reason must come out as the same bytes, not as other text.
    let other = upkeep(&fx, &dir, &["keep", "STD-01 §R1", "--reason", "plain"]);
    assert_eq!(other["replaced"], false);
    let rewritten = std::fs::read_to_string(&rules).unwrap();
    assert!(rewritten.contains(&line), "{rewritten}");
    let lint = fx.run(&["lint", &dir.display().to_string()]);
    assert!(
        !text(&lint.stdout).contains("kept"),
        "the written kept passes lint: {}",
        text(&lint.stdout)
    );
}

#[test]
fn keep_refuses_a_rule_it_cannot_keep_and_writes_nothing() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let rules = standard(&dir).join("rules.toml");
    let facts = std::fs::read_to_string(&rules).unwrap();
    let retired = facts.replacen(
        "[R3]\nstate = \"live\"",
        "[R3]\nstate = \"retired\"\nretired = { version = 1, date = \"2026-02-15\" }",
        1,
    );
    std::fs::write(&rules, &retired).unwrap();
    let dir_arg = dir.display().to_string();
    let cases: [(&[&str], i32, &str); 7] = [
        (&["STD-01 §R3", "--reason", "x"], 1, "rule_retired"),
        (&["STD-01 §R9", "--reason", "x"], 1, "unknown_rule"),
        (&["STD-09 §R1", "--reason", "x"], 1, "unknown_standard"),
        (&["STD-01 §R1", "--reason", "  "], 2, "invalid_input"),
        (&["STD-01 §R1", "--reason", "a\nb"], 2, "invalid_input"),
        (&["STD-01 §R1", "--reason", "a\rb"], 2, "invalid_input"),
        (&["STD-01", "--reason", "x"], 2, "invalid_input"),
    ];
    for (args, exit, code) in cases {
        let mut all = vec!["upkeep", "keep"];
        all.extend_from_slice(args);
        all.extend_from_slice(&[dir_arg.as_str(), "--json"]);
        let out = fx.run(&all);
        assert_eq!(
            out.status.code(),
            Some(exit),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert!(
            text(&out.stderr).contains(code),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(&rules).unwrap(),
            retired,
            "{args:?}"
        );
    }
}

#[test]
fn close_appends_one_line_counting_what_changed_since_the_last_pass() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let log = dir.join("standards/UPKEEP.md");

    let first = upkeep(&fx, &dir, &["close"]);
    assert_eq!(first["file"], "standards/UPKEEP.md");
    assert_eq!(first["changes"], 1);
    let written = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        written,
        format!("# Upkeep passes\n\n{}\n", first["line"].as_str().unwrap())
    );
    commit(&fx, &dir, "upkeep pass");

    let main = standard(&dir).join("STD-01.md");
    let text_now = std::fs::read_to_string(&main).unwrap();
    std::fs::write(&main, text_now.replace("version: 1", "version: 2")).unwrap();
    let rules = standard(&dir).join("rules.toml");
    let facts = std::fs::read_to_string(&rules).unwrap();
    let facts = facts
        .replacen(
            "[R3]\nstate = \"live\"",
            "[R3]\nstate = \"retired\"\nretired = { version = 2, date = \"2026-12-05\" }",
            1,
        )
        .replacen(
            "origin = \"seeded\"\nrefs = [\"other-canon@4f2a9c1\"]\ncheck = \"review\"",
            "origin = \"seeded\"\nrefs = [\"other-canon@4f2a9c1\"]\ncheck = \"local\"",
            1,
        );
    std::fs::write(&rules, facts).unwrap();
    upkeep(
        &fx,
        &dir,
        &["keep", "STD-01 §R1", "--reason", "gated already"],
    );

    let second = upkeep(&fx, &dir, &["close"]);
    assert_eq!(
        (
            &second["changes"],
            &second["retired"],
            &second["merged"],
            &second["gated"],
            &second["kept"]
        ),
        (&json!(1), &json!(1), &json!(0), &json!(1), &json!(1))
    );
    let line = second["line"].as_str().unwrap();
    assert!(
        line.ends_with("· 1 changes · retired 1 · merged 0 · gated 1 · kept 1"),
        "{line}"
    );
    let written = std::fs::read_to_string(&log).unwrap();
    assert_eq!(written.lines().count(), 4, "{written}");
    assert!(written.ends_with(&format!("{line}\n")));

    let again = upkeep(&fx, &dir, &["close"]);
    assert_eq!(again["line"], second["line"]);
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        written,
        "closing again replaces the uncommitted line: a pass gets one line"
    );

    std::fs::write(&log, format!("{written}a note by hand\n")).unwrap();
    let edited = fx.run(&["upkeep", "close", dir.to_str().unwrap(), "--json"]);
    assert_eq!(edited.status.code(), Some(1), "{}", text(&edited.stderr));
    assert!(text(&edited.stderr).contains("upkeep_uncommitted"));
}

#[test]
fn close_and_keep_refuse_a_directory_with_no_canon() {
    let fx = Fixture::new();
    let empty = fx.elsewhere("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let dir = empty.display().to_string();
    for args in [
        vec!["upkeep", "close", dir.as_str()],
        vec![
            "upkeep",
            "keep",
            "STD-01 §R1",
            dir.as_str(),
            "--reason",
            "x",
        ],
    ] {
        let out = fx.run(&args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(
            text(&out.stderr).contains("canon.toml"),
            "{}",
            text(&out.stderr)
        );
    }
}

#[test]
fn with_clones_overlapping_adds_rules_cited_together_and_an_unread_adopter_is_listed() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "{config}\n[[canon.adopter]]\nname = \"user\"\nurl = \"https://example.invalid/user\"\nbranch = \"main\"\n\n[[canon.adopter]]\nname = \"absent\"\nurl = \"https://example.invalid/absent\"\n"
        ),
    )
    .unwrap();
    commit(&fx, &dir, "adopters");
    let clones = fx.elsewhere("clones");
    let user = clones.join("user");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::write(
        user.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();
    fx.git(&user, &["init", "-q", "-b", "main"]);
    for round in 0..3 {
        std::fs::write(user.join("notes.md"), format!("round {round}\n")).unwrap();
        commit(
            &fx,
            &user,
            &format!("fix: per STD-01 §R1 and §R2, round {round}"),
        );
    }
    fx.git(&user, &["update-ref", "refs/remotes/origin/main", "HEAD"]);

    let clones = clones.display().to_string();
    let pass = upkeep(&fx, &dir, &["--clones", &clones]);

    assert_eq!(
        pass["unread"],
        json!([{"name": "absent", "reason": "not_cloned", "error": null}])
    );
    let overlapping = kind(&pass, "overlapping");
    assert_eq!(overlapping["missing"], json!([]));
    let cited: Vec<&Value> = overlapping["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|pair| pair["by"] == "citation")
        .collect();
    assert_eq!(cited.len(), 1, "{overlapping}");
    assert_eq!(cited[0]["first"]["rule"], "STD-01 §R1");
    assert_eq!(cited[0]["second"]["rule"], "STD-01 §R2");
    assert_eq!(
        (&cited[0]["shared"], &cited[0]["union"]),
        (&json!(3), &json!(3))
    );
    for name in ["unused", "unproven", "contested"] {
        assert_eq!(kind(&pass, name)["missing"], json!([]), "{name}");
        assert_eq!(kind(&pass, name)["computed"], true, "{name}");
    }
}

#[test]
fn inbox_items_make_contested_and_missed_candidates() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    for args in [
        &["gap", "--rule", "STD-01@1 §R3", "--text", "too strict"][..],
        &["gap", "--rule", "STD-01@1 §R3", "--text", "unclear"],
        &["gap", "--rule", "STD-01@1 §R2", "--text", "once only"],
        &[
            "gap",
            "--miss",
            "--rule",
            "STD-01@1 §R3",
            "--text",
            "missed",
        ],
        &[
            "gap",
            "--correction",
            "--rule",
            "STD-01@1 §R1",
            "--text",
            "x",
            "--quote",
            "y",
            "--source",
            "s-1",
        ],
    ] {
        let out = fx.cmd(args).current_dir(&dir).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }

    let pass = upkeep(&fx, &dir, &[]);

    let rules = |name: &str| -> Vec<Value> {
        kind(&pass, name)["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|candidate| candidate["rule"].clone())
            .collect()
    };
    assert_eq!(
        kind(&pass, "contested")["computed"],
        false,
        "needs adopters"
    );
    assert_eq!(
        rules("missed"),
        [json!("STD-01 §R3")],
        "a miss since no pass"
    );
}

#[test]
fn a_kept_rule_stays_skipped_when_an_adopter_edits_canon_toml_or_repins_its_deviation() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    declare(&fx, &dir, &["one", "two"]);
    let clones = fx.elsewhere("clones");
    let old = Some("2020-01-01T12:00:00Z");
    for name in ["one", "two"] {
        let config = deviating("STD-01@1 §R3");
        adopter_commit(
            &fx,
            &clones.join(name),
            &[("canon.toml", &config)],
            "adopt",
            old,
        );
    }
    let clones_arg = clones.display().to_string();
    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);
    assert_eq!(rules_of(&pass, "contested"), ["STD-01 §R3"], "{pass:#}");

    upkeep(&fx, &dir, &["keep", "STD-01 §R3", "--reason", "settled"]);
    commit(&fx, &dir, "keep R3");
    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);
    assert!(rules_of(&pass, "contested").is_empty(), "{pass:#}");

    // Today's edit to canon.toml is no citation of R3.
    let edited = format!("{}\n[adopt.gates]\n", deviating("STD-01@1 §R3"));
    adopter_commit(
        &fx,
        &clones.join("one"),
        &[("canon.toml", &edited)],
        "gates",
        None,
    );
    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);
    assert!(
        rules_of(&pass, "contested").is_empty(),
        "canon.toml edited: {pass:#}"
    );

    // A re-pin keeps the date the deviation was first declared.
    let repinned = deviating("STD-01@2 §R3");
    adopter_commit(
        &fx,
        &clones.join("two"),
        &[("canon.toml", &repinned)],
        "re-pin",
        None,
    );
    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);
    assert!(
        rules_of(&pass, "contested").is_empty(),
        "re-pinned: {pass:#}"
    );
}

#[test]
fn a_file_git_cannot_date_is_undated_and_an_adopt_path_not_beneath_the_root_is_unreadable() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    declare(&fx, &dir, &["odd", "slashed"]);
    let clones = fx.elsewhere("clones");
    let plain = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";
    adopter_commit(
        &fx,
        &clones.join("odd"),
        &[("canon.toml", plain), ("notes\\a.md", "per STD-01 §R2\n")],
        "notes",
        None,
    );
    let slashed = format!("{plain}path = \"standards/\"\n");
    adopter_commit(
        &fx,
        &clones.join("slashed"),
        &[("canon.toml", &slashed)],
        "adopt",
        None,
    );

    let clones_arg = clones.display().to_string();
    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);

    assert_eq!(
        pass["unread"],
        json!([{"name": "slashed", "reason": "unreadable", "error": "adopt_path_invalid"}]),
        "{pass:#}"
    );
    assert!(
        !rules_of(&pass, "unused").contains(&"STD-01 §R2".to_owned()),
        "the undated citation still counts: {pass:#}"
    );
}

#[test]
fn inbox_items_of_every_kind_and_state_feed_the_kinds_with_clones() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    declare(&fx, &dir, &["user"]);
    let clones = fx.elsewhere("clones");
    let plain = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";
    adopter_commit(
        &fx,
        &clones.join("user"),
        &[("canon.toml", plain)],
        "adopt",
        None,
    );
    let clones_arg = clones.display().to_string();

    let before = upkeep(&fx, &dir, &["--clones", &clones_arg]);
    assert_eq!(rules_of(&before, "unused"), ["STD-01 §R2", "STD-01 §R3"]);
    assert_eq!(rules_of(&before, "unproven"), ["STD-01 §R2"]);

    let change = fx.elsewhere("change.json");
    std::fs::write(
        &change,
        concat!(
            r#"{"op":"editorial","standard":"STD-01","expect_version":1,"rule":"R2","#,
            r#""text":"A TODO SHOULD say, in one sentence, what is left.","#,
            r#""changelog":"reworded R2."}"#,
        ),
    )
    .unwrap();
    let change = change.to_str().unwrap();
    for args in [
        &["gap", "--rule", "STD-01@1 §R3", "--text", "open"][..],
        &["gap", "--rule", "STD-01@1 §R3", "--text", "drafted"],
        &["inbox", "draft", "2", "--input", change],
        &["gap", "--rule", "new", "--text", "no rule"],
        &[
            "gap",
            "--miss",
            "--rule",
            "STD-01@1 §R3",
            "--text",
            "missed",
        ],
        &[
            "gap",
            "--correction",
            "--rule",
            "STD-01@1 §R2",
            "--text",
            "x",
            "--quote",
            "y",
            "--source",
            "s-1",
        ],
    ] {
        let out = fx.cmd(args).current_dir(&dir).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }

    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);
    for name in ["unused", "unproven", "contested", "missed"] {
        assert_eq!(kind(&pass, name)["computed"], true, "{name}");
    }
    assert_eq!(
        rules_of(&pass, "contested"),
        ["STD-01 §R3"],
        "open and drafted"
    );
    assert_eq!(rules_of(&pass, "missed"), ["STD-01 §R3"]);
    assert!(rules_of(&pass, "unused").is_empty(), "{pass:#}");
    assert!(
        rules_of(&pass, "unproven").is_empty(),
        "the correction is R2's signal: {pass:#}"
    );

    let out = fx
        .cmd(&["inbox", "resolve", "2", "--rejected", "no"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);
    assert!(
        rules_of(&pass, "contested").is_empty(),
        "a rejected gap is not open: {pass:#}"
    );
}

#[test]
fn a_store_that_cannot_be_read_fails_the_pass_as_inbox_list_fails() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    std::fs::create_dir_all(fx.root()).unwrap();
    std::fs::write(fx.root().join("store.db"), b"not a database, not at all").unwrap();

    let listed = fx
        .cmd(&["inbox", "list", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let pass = fx.run(&["upkeep", dir.to_str().unwrap(), "--json"]);

    assert_ne!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    assert_eq!(pass.status.code(), listed.status.code());
    let code = |stderr: &[u8]| -> Value {
        serde_json::from_slice::<Value>(stderr).unwrap()["error"]["code"].clone()
    };
    assert_eq!(
        code(&pass.stderr),
        code(&listed.stderr),
        "{}",
        text(&pass.stderr)
    );
}

#[test]
fn a_pair_found_by_wording_and_by_citation_is_listed_once() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    declare(&fx, &dir, &["user"]);
    let clones = fx.elsewhere("clones");
    let plain = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";
    let user = clones.join("user");
    adopter_commit(&fx, &user, &[("canon.toml", plain)], "adopt", None);
    for round in 0..3 {
        let note = format!("round {round}\n");
        let message = format!("fix: per STD-01 §R1 and §R3, round {round}");
        adopter_commit(&fx, &user, &[("notes.md", &note)], &message, None);
    }
    let clones_arg = clones.display().to_string();

    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);

    let pairs: Vec<(&Value, &Value, &Value)> = kind(&pass, "overlapping")["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|pair| {
            pair["first"]["rule"] == "STD-01 §R1" && pair["second"]["rule"] == "STD-01 §R3"
        })
        .map(|pair| (&pair["first"]["rule"], &pair["second"]["rule"], &pair["by"]))
        .collect();
    assert_eq!(pairs.len(), 1, "{pass:#}");
    assert_eq!(pairs[0].2, "wording");
}

#[test]
fn a_deviation_from_r30_never_dates_one_from_r3() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    declare(&fx, &dir, &["one", "two"]);
    let clones = fx.elsewhere("clones");
    for name in ["one", "two"] {
        let config = deviating("STD-01@1 §R30");
        let old = Some("2020-01-01T12:00:00Z");
        adopter_commit(
            &fx,
            &clones.join(name),
            &[("canon.toml", &config)],
            "adopt",
            old,
        );
    }
    upkeep(&fx, &dir, &["keep", "STD-01 §R3", "--reason", "settled"]);
    commit(&fx, &dir, "keep R3");

    // Today both declare R3 too: a new deviation, not the old R30 one.
    for name in ["one", "two"] {
        let config = format!(
            "{}\n[[adopt.deviation]]\nrule = \"STD-01@1 §R3\"\ndecision = \"docs/decisions.md\"\n",
            deviating("STD-01@1 §R30")
        );
        adopter_commit(
            &fx,
            &clones.join(name),
            &[("canon.toml", &config)],
            "deviate",
            None,
        );
    }
    let clones_arg = clones.display().to_string();
    let pass = upkeep(&fx, &dir, &["--clones", &clones_arg]);

    assert_eq!(
        rules_of(&pass, "contested"),
        ["STD-01 §R3"],
        "R3's deviations are today's, after it was kept: {pass:#}"
    );
}
