//! `canon resolve` through the built binary (design §6.1 and §15, Resolve):
//! tags match ignoring case and keep the change's spelling; globs are
//! anchored at the root and an adopter's globs add and never remove; a
//! citation is returned as cited, a retired rule with the live rule it was
//! merged into, and a rule the pin lacks or a standard not adopted is an
//! error entry; over the limit each index is its cluster headings, and
//! naming one standard lists it whole even without binding inputs.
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
    reason = "a test writes an adopter's vendored standards and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{Fixture, text};

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// Write `text` at `path` under `dir`, making its folders.
fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A vendored standard's `STD-nn.md`: its frontmatter with `binds`, then
/// `## Rules` holding `rules`.
fn standard(id: &str, version: u32, binds: &str, rules: &str) -> String {
    format!(
        "---\nid: {id}-x\ntitle: {id}\nversion: {version}\n{binds}---\n\n# {id}\n\n## Rules\n\n\
         {rules}\n## Applies to\n\n- **R99.** Not a rule of this standard.\n"
    )
}

/// `count` rules under one `### Cluster` heading.
fn many(count: u32) -> String {
    let mut rules = String::from("### Cluster\n\n");
    for number in 1..=count {
        let _infallible = writeln!(rules, "- **R{number}.** Rule {number} MUST hold.");
    }
    rules
}

/// One live `rules.toml` table.
fn live(number: u32, cluster: &str, check: &str) -> String {
    let script = if check == "portable" {
        "script = \"checks/a.sh\"\n"
    } else {
        ""
    };
    format!(
        "[R{number}]\nstate = \"live\"\ncluster = \"{cluster}\"\nadded = \"unknown\"\n\
         origin = \"unrecorded\"\ncheck = \"{check}\"\n{script}\n"
    )
}

/// One retired `rules.toml` table, merged into `into`.
fn retired(number: u32, into: &str) -> String {
    format!(
        "[R{number}]\nstate = \"retired\"\ncluster = \"Colour\"\nadded = \"unknown\"\n\
         origin = \"unrecorded\"\ncheck = \"review\"\n\
         retired = {{ version = 2, date = \"2026-12-01\" }}\nmerged_into = \"{into}\"\n\n"
    )
}

/// An adopter of STD-01 (v1, three rules, bound by the tag `cli` and the
/// glob `src/cli/**`), STD-02 and STD-03 (forty rules each, bound by
/// `big`, with no `rules.toml`) and STD-07 (v2, three live rules and R4,
/// retired in v2 and merged into R2, bound by `ui` and two globs). Its
/// `[adopt.binds]` is `extra`.
fn adopter(fx: &Fixture, extra: &str) -> PathBuf {
    let dir = fx
        .elsewhere("adopter/canon.toml")
        .parent()
        .unwrap()
        .to_path_buf();
    write(
        &dir,
        "canon.toml",
        &format!(
            "[adopt]\ncanon = \"https://example.invalid/canon\"\n\
             standards = [\"STD-01\", \"STD-02\", \"STD-03\", \"STD-07\"]\n{extra}"
        ),
    );
    let base = "docs/standards";
    write(
        &dir,
        &format!("{base}/STD-01-alpha/STD-01.md"),
        &standard(
            "STD-01",
            1,
            "binds:\n  tags: [cli]\n  globs: [\"src/cli/**\"]\n",
            "- **R1.** One MUST hold.\n- **R2.** Two MUST hold.\n- **R3.** Three MUST hold.\n",
        ),
    );
    write(
        &dir,
        &format!("{base}/STD-01-alpha/rules.toml"),
        &(1..=3)
            .map(|number| live(number, "Rules", "review"))
            .collect::<String>(),
    );
    for id in ["STD-02", "STD-03"] {
        write(
            &dir,
            &format!("{base}/{id}-big/{id}.md"),
            &standard(id, 1, "binds:\n  tags: [big]\n", &many(40)),
        );
    }
    write(
        &dir,
        &format!("{base}/STD-07-ui/STD-07.md"),
        &standard(
            "STD-07",
            2,
            "binds:\n  tags: [ui]\n  globs: [\"**/*.css\", \"assets/dashboard/**\"]\n",
            "### Layout\n\n\
             - **R1.** *Declared layout.* A page MUST declare its grid. Second sentence.\n\
             - **R2.** Spacing MUST use the scale, e.g. `4px` steps.\n\n\
             ### Colour\n\n\
             - **R3.** Colour MUST come from tokens.\n\
             - **R4.** *Retired in v2.* Merged into R2.\n\
             - **R5.** *Retired in v2.* Merged into R4.\n\
             - **R6.** *Retired in v2.* Merged into R7.\n\
             - **R7.** *Retired in v2.* Merged into R6.\n",
        ),
    );
    write(
        &dir,
        &format!("{base}/STD-07-ui/rules.toml"),
        &format!(
            "{}{}{}{}{}{}{}",
            live(1, "Layout", "portable"),
            live(2, "Layout", "local"),
            live(3, "Colour", "review"),
            retired(4, "R2"),
            retired(5, "R4"),
            retired(6, "R7"),
            retired(7, "R6"),
        ),
    );
    dir
}

/// `canon resolve <args>` in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(&[&["resolve"], args].concat());
    cmd.current_dir(dir);
    cmd.output().unwrap()
}

/// `canon resolve <args> --json` in `dir`, which must succeed.
fn resolve(fx: &Fixture, dir: &Path, args: &[&str]) -> Value {
    let out = run_in(fx, dir, &[args, &["--json"]].concat());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The ids of the binding standards.
fn ids(out: &Value) -> Vec<&str> {
    out["standards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|standard| standard["id"].as_str().unwrap())
        .collect()
}

#[test]
fn a_tag_binds_matching_ignoring_case_with_the_full_index() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let out = resolve(&fx, &dir, &["--tags", "UI"]);
    let shown = serde_json::to_string_pretty(&out).unwrap();
    goldens().assert("output/resolve.json", &format!("{shown}\n"));
    assert_eq!(ids(&out), ["STD-07"]);
    assert_eq!(
        out["standards"][0]["reasons"],
        json!([{"kind": "tag", "tag": "UI"}])
    );
    let rules = &out["standards"][0]["index"]["clusters"];
    assert_eq!(
        rules[0]["rules"][0]["text"],
        "Declared layout. A page MUST declare its grid."
    );
    assert_eq!(rules[0]["rules"][0]["check"], "portable");
    assert_eq!(
        rules[1]["rules"].as_array().unwrap().len(),
        1,
        "R4 is retired"
    );
}

#[test]
fn no_tag_path_or_citation_binds_nothing_with_a_notice() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let out = run_in(&fx, &dir, &["--json"]);
    assert_eq!(out.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["standards"], json!([]));
    assert!(text(&out.stderr).contains("no adopted standard binds"));
}

#[test]
fn a_standalone_standard_selection_returns_its_full_index() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let out = run_in(&fx, &dir, &["--standard", "STD-02", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(
        !text(&out.stderr).contains("no adopted standard binds"),
        "{}",
        text(&out.stderr)
    );

    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(ids(&value), ["STD-02"]);
    assert_eq!(value["standards"][0]["reasons"], json!([]));
    assert_eq!(value["standards"][0]["index"]["form"], "full");
    let rules = &value["standards"][0]["index"]["clusters"][0]["rules"];
    assert_eq!(rules.as_array().unwrap().len(), 40);
    assert_eq!(rules[39]["id"], "R40");
}

/// The adopter with STD-02 vendored at version zero, which the format
/// forbids (format §3.1).
fn zero_version(fx: &Fixture) -> PathBuf {
    let dir = adopter(fx, "");
    write(
        &dir,
        "docs/standards/STD-02-big/STD-02.md",
        &standard("STD-02", 0, "binds:\n  tags: [big]\n", &many(40)),
    );
    dir
}

#[test]
fn a_zero_version_is_standard_invalid_with_no_index_for_a_standalone_selection() {
    let fx = Fixture::new();
    let dir = zero_version(&fx);
    let out = resolve(&fx, &dir, &["--standard", "STD-02"]);
    assert_eq!(out["standards"], json!([]), "{out}");
    assert_eq!(out["errors"].as_array().unwrap().len(), 1, "{out}");
    assert_eq!(out["errors"][0]["code"], "standard_invalid");
    assert_eq!(out["errors"][0]["standard"], "STD-02");
}

#[test]
fn a_zero_version_is_standard_invalid_with_no_index_for_a_binding_lookup() {
    let fx = Fixture::new();
    let dir = zero_version(&fx);
    let out = resolve(&fx, &dir, &["--tags", "big"]);
    assert_eq!(ids(&out), ["STD-03"], "{out}");
    assert_eq!(out["errors"].as_array().unwrap().len(), 1, "{out}");
    assert_eq!(out["errors"][0]["code"], "standard_invalid");
    assert_eq!(out["errors"][0]["standard"], "STD-02");
}

#[test]
fn a_glob_matches_a_file_a_symbol_s_file_a_directory_or_a_bare_path() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    for (path, matched) in [
        ("file:web/a.css", "web/a.css"),
        ("symbol:web/a.css#body:rule", "web/a.css"),
        ("dir:assets", "assets"),
        ("./web/a.css", "web/a.css"),
    ] {
        let out = resolve(&fx, &dir, &["--paths", path]);
        assert_eq!(ids(&out), ["STD-07"], "{path}");
        assert_eq!(out["standards"][0]["reasons"][0]["path"], matched, "{path}");
        assert_eq!(
            out["standards"][0]["reasons"][0]["source"], "canon",
            "{path}"
        );
    }
    let out = resolve(
        &fx,
        &dir,
        &["--paths", "src/cli/main.rs,web/a.css", "--tags", "ui"],
    );
    assert_eq!(ids(&out), ["STD-01", "STD-07"]);
    let kinds: Vec<&str> = out["standards"][1]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|reason| reason["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["tag", "glob"]);
    let none = resolve(&fx, &dir, &["--paths", "web/a.css.map", "--paths", "file:"]);
    assert_eq!(none["standards"], json!([]));
}

/// Each glob repeats a wildcard far past what trying every split could
/// finish, over a path whose last part alone decides the answer.
#[test]
fn repeated_wildcards_match_and_fail_on_their_suffix_alone() {
    let fx = Fixture::new();
    let folders = format!("deep/{}end.rs", "**/".repeat(20));
    let stars = format!("wide/{}*b.rs", "*a".repeat(20));
    let dir = adopter(
        &fx,
        &format!("\n[adopt.binds]\n\"STD-01\" = [\"{folders}\", \"{stars}\"]\n"),
    );
    let deep = format!("deep/{}", "x/".repeat(40));
    let wide = format!("wide/{}", "a".repeat(80));
    for (path, glob) in [
        (format!("{deep}end.rs"), Some(&folders)),
        ("deep/end.rs".to_owned(), Some(&folders)),
        (format!("{deep}end.py"), None),
        (format!("dir:{deep}"), Some(&folders)),
        (format!("{wide}b.rs"), Some(&stars)),
        (format!("{wide}c.rs"), None),
        (format!("wide/{}b.rs", "a".repeat(19)), None),
        (format!("dir:{wide}"), None),
    ] {
        let out = resolve(&fx, &dir, &["--paths", &path]);
        let bound: Vec<&Value> = out["standards"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|standard| standard["id"] == "STD-01")
            .map(|standard| &standard["reasons"][0]["glob"])
            .collect();
        assert_eq!(bound, glob.into_iter().collect::<Vec<_>>(), "{path}");
    }
}

#[test]
fn an_adopter_glob_adds_a_bind_and_never_removes_one() {
    let fx = Fixture::new();
    let dir = adopter(
        &fx,
        "\n[adopt.binds]\n\"STD-01\" = [\"tools/**\"]\n\"STD-07\" = []\n",
    );
    let out = resolve(&fx, &dir, &["--paths", "tools/x.sh"]);
    assert_eq!(
        out["standards"][0]["reasons"],
        json!([{"kind": "glob", "glob": "tools/**", "path": "tools/x.sh", "source": "adopter"}])
    );
    let kept = resolve(&fx, &dir, &["--paths", "a.css"]);
    assert_eq!(kept["standards"][0]["reasons"][0]["source"], "canon");
}

#[test]
fn citations_are_returned_as_cited_and_a_retired_rule_names_its_merge() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let words = "STD-07 §R1, R3 and STD-1 §R2 / R3, STD-07@1 §R1 again; see STD-07 §P3, \
                 STD-07 §R4, STD-01 §R12 and STD-99 §R1.";
    let out = resolve(&fx, &dir, &["--text", words]);
    let cited: Vec<(&str, &str)> = out["citations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cite| {
            (
                cite["standard"].as_str().unwrap(),
                cite["rule"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        cited,
        [
            ("STD-07", "R1"),
            ("STD-07", "R3"),
            ("STD-01", "R2"),
            ("STD-01", "R3"),
            ("STD-07", "R4")
        ]
    );
    assert_eq!(
        out["citations"][4],
        json!({"standard": "STD-07", "rule": "R4", "version": 2, "source": "filer",
               "retired": true, "retired_in": 2, "merged_into": "R2"})
    );
    let errors: Vec<(&str, &str, &Value)> = out["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["code"].as_str().unwrap(),
                entry["rule"].as_str().unwrap(),
                &entry["pin"],
            )
        })
        .collect();
    assert_eq!(
        errors,
        [
            ("rule_not_defined", "R12", &json!(1)),
            ("standard_not_adopted", "R1", &Value::Null)
        ]
    );
    assert_eq!(ids(&out), ["STD-01", "STD-07"]);
    assert_eq!(
        out["standards"][0]["reasons"],
        json!([{"kind": "citation", "rules": ["R2", "R3"]}])
    );
    let human = run_in(&fx, &dir, &["--text", words]);
    assert_eq!(human.status.code(), Some(0));
    goldens().assert("output/resolve.txt", &text(&human.stdout));
    assert!(text(&human.stderr).contains("rule_not_defined: STD-01 §R12 is cited"));
}

#[test]
fn over_the_limit_each_index_is_its_headings_and_one_standard_is_whole() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let out = resolve(&fx, &dir, &["--tags", "big,ui"]);
    assert_eq!(ids(&out), ["STD-02", "STD-03", "STD-07"]);
    assert_eq!(
        out["bound"],
        json!({"limit": 60, "rules": 83, "reduced": true})
    );
    assert_eq!(
        out["standards"][0]["index"],
        json!({
            "form": "headings",
            "clusters": [{"name": "Cluster", "count": 40, "ranges": "R1–R40"}],
        })
    );
    let one = resolve(
        &fx,
        &dir,
        &[
            "--tags",
            "big,ui",
            "--standard",
            "STD-02",
            "--text",
            "STD-07 §R2",
        ],
    );
    assert_eq!(ids(&one), ["STD-02"]);
    assert_eq!(one["standards"][0]["index"]["form"], "full");
    assert_eq!(
        one["standards"][0]["index"]["clusters"][0]["rules"][39]["check"],
        Value::Null
    );
    assert_eq!(one["citations"], json!([]));
    assert_eq!(one["bound"]["reduced"], false);
    let under = resolve(&fx, &dir, &["--tags", "ui,cli"]);
    assert_eq!(under["bound"]["reduced"], false);
}

#[test]
fn a_standard_not_vendored_or_with_broken_binds_is_an_error_entry() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    std::fs::remove_dir_all(dir.join("docs/standards/STD-03-big")).unwrap();
    write(
        &dir,
        "docs/standards/STD-02-big/STD-02.md",
        &standard("STD-02", 1, "binds:\n  colours: [red]\n", &many(1)),
    );
    let out = resolve(&fx, &dir, &["--tags", "big,ui"]);
    assert_eq!(ids(&out), ["STD-07"]);
    let codes: Vec<&str> = out["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["binds_invalid", "standard_not_vendored"]);
}

#[test]
fn an_adopter_without_a_declaration_or_a_vendored_copy_is_refused() {
    let fx = Fixture::new();
    let bare = fx.elsewhere("bare/x").parent().unwrap().to_path_buf();
    let out = run_in(&fx, &bare, &["--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("adopt_not_declared"),
        "{}",
        text(&out.stderr)
    );
    let dir = adopter(&fx, "");
    std::fs::remove_dir_all(dir.join("docs/standards")).unwrap();
    let out = run_in(&fx, &dir, &["--json"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("not_synced") && stderr.contains("canon sync"),
        "{stderr}"
    );
}

#[test]
fn a_merge_chain_is_followed_to_a_live_rule_and_a_loop_ends_nowhere() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let out = resolve(&fx, &dir, &["--text", "STD-07 §R5, R6"]);
    assert_eq!(out["citations"][0]["merged_into"], "R2", "R5 → R4 → R2");
    assert_eq!(out["citations"][1]["retired"], true);
    assert_eq!(out["citations"][1]["merged_into"], Value::Null, "R6 ↔ R7");
}

#[test]
fn rules_toml_decides_whether_a_rule_is_retired() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let facts = dir.join("docs/standards/STD-07-ui/rules.toml");
    let text = std::fs::read_to_string(&facts).unwrap();
    let marked = text.replacen("[R3]\nstate = \"live\"", "[R3]\nstate = \"retired\"", 1);
    std::fs::write(&facts, marked).unwrap();
    let out = resolve(&fx, &dir, &["--tags", "ui", "--text", "STD-07 §R3"]);
    let clusters = &out["standards"][0]["index"]["clusters"];
    assert_eq!(
        clusters.as_array().unwrap().len(),
        1,
        "R3 left the index: {clusters}"
    );
    assert_eq!(out["citations"][0]["retired"], true);
}

#[test]
fn a_path_outside_the_root_or_naming_nothing_is_an_error_entry() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let inside = dir.join("web/a.css").display().to_string();
    let out = resolve(&fx, &dir, &["--paths", &inside]);
    assert_eq!(
        ids(&out),
        ["STD-07"],
        "an absolute path under the root binds"
    );
    assert_eq!(out["standards"][0]["reasons"][0]["path"], "web/a.css");
    for path in [
        "/elsewhere/a.css",
        "../other/x.css",
        "src/../a.css",
        "dir:..",
        "dir:",
    ] {
        let out = resolve(&fx, &dir, &["--paths", path]);
        assert_eq!(out["standards"], json!([]), "{path}");
        assert_eq!(out["errors"][0]["code"], "path_invalid", "{path}");
        assert_eq!(out["errors"][0]["standard"], Value::Null, "{path}");
    }
    let out = resolve(&fx, &dir, &["--paths", "assets/"]);
    assert_eq!(out["standards"][0]["reasons"][0]["path"], "assets");
}

#[test]
fn standard_reads_its_id_like_a_citation_and_reports_one_it_cannot_answer() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    let out = resolve(&fx, &dir, &["--standard", "std-7"]);
    assert_eq!(ids(&out), ["STD-07"]);
    let out = resolve(&fx, &dir, &["--standard", "STD-9"]);
    assert_eq!(out["standards"], json!([]));
    assert_eq!(out["errors"][0]["code"], "standard_not_adopted");
    assert_eq!(out["errors"][0]["standard"], "STD-09");
    let out = resolve(&fx, &dir, &["--standard", "ui"]);
    assert_eq!(out["standards"], json!([]));
    assert_eq!(out["errors"][0]["code"], "standard_id_invalid");

    std::fs::remove_dir_all(dir.join("docs/standards/STD-03-big")).unwrap();
    let out = resolve(&fx, &dir, &["--standard", "STD-03"]);
    assert_eq!(out["standards"], json!([]));
    assert_eq!(out["errors"][0]["code"], "standard_not_vendored");
}

#[test]
fn a_broken_rules_toml_an_ambiguous_id_and_a_huge_rule_are_error_entries() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    write(&dir, "docs/standards/STD-01-alpha/rules.toml", "[R1\n");
    support::copy_dir(
        &dir.join("docs/standards/STD-02-big"),
        &dir.join("docs/standards/STD-02-again"),
    );
    let words = "STD-01 §R99999999999999999999";
    let out = resolve(&fx, &dir, &["--tags", "cli,big", "--text", words]);
    let codes: Vec<(&str, &str)> = out["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["code"].as_str().unwrap(),
                entry["standard"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        [
            ("rules_invalid", "STD-01"),
            ("standard_ambiguous", "STD-02"),
            ("rule_not_defined", "STD-01"),
        ]
    );
    assert_eq!(out["errors"][2]["rule"], "R99999999999999999999");
    assert_eq!(ids(&out), ["STD-01", "STD-03"]);
    let rules = &out["standards"][0]["index"]["clusters"][0]["rules"];
    assert_eq!(rules[0]["check"], Value::Null, "{rules}");
}

#[test]
fn a_malformed_range_is_reported_and_names_no_rule_beside_valid_citations() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    // `R3 to R1` runs backwards, so it names no rule: STD-01 is bound by R2
    // alone, and the citations on either side of the range still resolve.
    let words = "STD-07 §R1 and STD-01 §R3 to R1, STD-01 §R2";
    let out = resolve(&fx, &dir, &["--text", words]);
    let cited: Vec<(&str, &str)> = out["citations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cite| {
            (
                cite["standard"].as_str().unwrap(),
                cite["rule"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(cited, [("STD-07", "R1"), ("STD-01", "R2")], "{out}");
    assert_eq!(ids(&out), ["STD-01", "STD-07"], "{out}");
    assert_eq!(
        out["standards"][0]["reasons"],
        json!([{"kind": "citation", "rules": ["R2"]}])
    );
    let errors = out["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{out}");
    assert_eq!(errors[0]["code"], "citation_range_invalid", "{out}");
    assert_eq!(errors[0]["standard"], "STD-01", "{out}");
    assert_eq!(errors[0]["rule"], Value::Null, "{out}");
    let message = errors[0]["message"].as_str().unwrap();
    assert!(
        message.starts_with("STD-01 R3 to R1 names no rule"),
        "{message}"
    );
}

#[test]
fn a_malformed_range_alone_warns_on_stderr_and_binds_nothing() {
    let fx = Fixture::new();
    let dir = adopter(&fx, "");
    // A backwards range, and one spanning 1001 rules, which is too wide.
    let words = "STD-03 R14 to R11, STD-02 R1 to R1001";
    let out = run_in(&fx, &dir, &["--text", words]);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("citation_range_invalid: STD-03 R14 to R11 names no rule"),
        "{stderr}"
    );
    assert!(
        stderr.contains("citation_range_invalid: STD-02 R1 to R1001 names no rule"),
        "{stderr}"
    );
    assert!(stderr.contains("no adopted standard binds"), "{stderr}");
}

/// Find a rule's `deviation` field in `canon resolve --json` output.
fn rule_deviation(out: &Value, standard: &str, rule: &str) -> Value {
    out["standards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == standard)
        .unwrap_or_else(|| panic!("missing {standard} in {out}"))["index"]["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|cluster| cluster["rules"].as_array().unwrap())
        .find(|entry| entry["id"] == rule)
        .unwrap()["deviation"]
        .clone()
}

#[test]
fn resolve_respects_until_for_reissued_standard_deviations() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("adopter");
    write(
        &dir,
        "canon.toml",
        "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\n\
         standards = [\"STD-01\", \"STD-08\"]\n\n\
         [[adopt.deviation]]\nrule = \"STD-08@2 §R1\"\n\
         decision = \"docs/d.md#old-r1\"\nscope = \"old-r1\"\n\n\
         [[adopt.deviation]]\nrule = \"STD-08@4 §R2\"\n\
         decision = \"docs/d.md#old-r2\"\nscope = \"old-r2\"\n\n\
         [[adopt.deviation]]\nrule = \"STD-08@5 §R2\"\n\
         decision = \"docs/d.md#new-r2\"\nscope = \"new-r2\"\n",
    );
    let base = "docs/standards";
    write(
        &dir,
        &format!("{base}/STD-01-alpha/STD-01.md"),
        &standard(
            "STD-01",
            1,
            "status: active\nbinds:\n  tags: [alpha]\n  globs: []\n",
            "- **R1.** Alpha one MUST hold.\n- **R2.** Alpha two MUST hold.\n",
        ),
    );
    write(
        &dir,
        &format!("{base}/STD-01-alpha/rules.toml"),
        &format!(
            "{}{}",
            live(1, "Rules", "review"),
            live(2, "Rules", "review")
        ),
    );
    write(
        &dir,
        &format!("{base}/STD-08-reissued/STD-08.md"),
        &standard(
            "STD-08",
            5,
            "status: active\nbinds:\n  tags: [alpha]\n  globs: []\n",
            "- **R1.** New one MUST hold.\n- **R2.** New two MUST hold.\n",
        ),
    );
    write(
        &dir,
        &format!("{base}/STD-08-reissued/rules.toml"),
        &format!(
            "{}{}",
            live(1, "Rules", "review"),
            live(2, "Rules", "review")
        ),
    );
    let lock_live = "format = 2\ntool = \"canon 0.0.0\"\n\n\
        [canon]\nurl = \"https://example.invalid/canon\"\nname = \"example\"\n\
        commit = \"0000000000000000000000000000000000000000\"\n\n\
        [forward]\n\
        \"STD-08@4 §R1\" = { successors = [\"STD-01 §R1\"], relocated = [] }\n\
        \"STD-08@4 §R2\" = { successors = [], relocated = [] }\n\n\
        [renumbering]\ndate = \"2027-01-14\"\n\
        map = { \"STD-09\" = \"STD-08\" }\nuntil = { \"STD-08\" = 4 }\n\n\
        [[standard]]\nid = \"STD-01\"\nversion = 1\ntree = \"t1\"\n\n\
        [[standard]]\nid = \"STD-08\"\nversion = 5\ntree = \"t8\"\n";
    write(&dir, &format!("{base}/canon.lock"), lock_live);

    // When reissued STD-08 R1 and R2 are live:
    let out = resolve(&fx, &dir, &["--tags", "alpha"]);
    assert_eq!(rule_deviation(&out, "STD-01", "R1")["scope"], "old-r1");
    assert_eq!(rule_deviation(&out, "STD-08", "R1"), Value::Null);
    assert_eq!(rule_deviation(&out, "STD-08", "R2")["scope"], "new-r2");

    // Without the STD-08@5 §R2 deviation, STD-08@4 §R2 must NOT excuse live STD-08 R2.
    write(
        &dir,
        "canon.toml",
        "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\n\
         standards = [\"STD-01\", \"STD-08\"]\n\n\
         [[adopt.deviation]]\nrule = \"STD-08@2 §R1\"\n\
         decision = \"docs/d.md#old-r1\"\nscope = \"old-r1\"\n\n\
         [[adopt.deviation]]\nrule = \"STD-08@4 §R2\"\n\
         decision = \"docs/d.md#old-r2\"\nscope = \"old-r2\"\n\n\
         [[adopt.deviation]]\nrule = \"STD-08@5 §R1\"\n\
         decision = \"docs/d.md#new-r1\"\nscope = \"new-r1\"\n",
    );
    let out_no_new_r2 = resolve(&fx, &dir, &["--tags", "alpha"]);
    assert_eq!(rule_deviation(&out_no_new_r2, "STD-08", "R2"), Value::Null);
    assert_eq!(
        rule_deviation(&out_no_new_r2, "STD-08", "R1")["scope"],
        "new-r1"
    );

    // When reissued STD-08 retired R1 -> STD-01 §R2:
    write(
        &dir,
        &format!("{base}/STD-08-reissued/STD-08.md"),
        &standard(
            "STD-08",
            6,
            "status: active\nbinds:\n  tags: [alpha]\n  globs: []\n",
            "- **R1.** *Retired in v6.* Moved.\n- **R2.** New two MUST hold.\n",
        ),
    );
    write(
        &dir,
        &format!("{base}/STD-08-reissued/rules.toml"),
        &format!(
            "[R1]\nstate = \"retired\"\ncluster = \"Rules\"\nadded = \"unknown\"\n\
             origin = \"unrecorded\"\ncheck = \"review\"\n\
             retired = {{ version = 6, date = \"2027-01-20\" }}\n\n{}",
            live(2, "Rules", "review")
        ),
    );
    let lock_retired = "format = 2\ntool = \"canon 0.0.0\"\n\n\
        [canon]\nurl = \"https://example.invalid/canon\"\nname = \"example\"\n\
        commit = \"0000000000000000000000000000000000000000\"\n\n\
        [forward]\n\
        \"STD-08 §R1\" = { successors = [\"STD-01 §R2\"], relocated = [] }\n\
        \"STD-08@4 §R1\" = { successors = [\"STD-01 §R1\"], relocated = [] }\n\
        \"STD-08@4 §R2\" = { successors = [], relocated = [] }\n\n\
        [renumbering]\ndate = \"2027-01-14\"\n\
        map = { \"STD-09\" = \"STD-08\" }\nuntil = { \"STD-08\" = 4 }\n\n\
        [[standard]]\nid = \"STD-01\"\nversion = 1\ntree = \"t1\"\n\n\
        [[standard]]\nid = \"STD-08\"\nversion = 6\ntree = \"t8\"\n";
    write(&dir, &format!("{base}/canon.lock"), lock_retired);

    let out_retired = resolve(&fx, &dir, &["--tags", "alpha"]);
    assert_eq!(
        rule_deviation(&out_retired, "STD-01", "R1")["scope"],
        "old-r1"
    );
    assert_eq!(
        rule_deviation(&out_retired, "STD-01", "R2")["scope"],
        "new-r1"
    );
    assert_eq!(rule_deviation(&out_retired, "STD-08", "R2"), Value::Null);
}

#[test]
fn reduced_headings_text_prefixes_subgroup_clusters() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("adopter-two");
    let base = dir.join("docs/standards");
    std::fs::create_dir_all(&base).unwrap();
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../canon-core/tests/fixture/canon-two/standards"),
        &base,
    );
    write(
        &dir,
        "canon.toml",
        "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\n\
         standards = [\"STD-02\", \"STD-03\"]\nprofile = [\"rust\"]\n",
    );
    write(
        &dir,
        "docs/standards/STD-03-big/STD-03.md",
        &standard(
            "STD-03",
            1,
            "status: active\nbinds:\n  tags: [big]\n",
            &many(60),
        ),
    );
    write(
        &dir,
        "docs/standards/STD-03-big/rules.toml",
        &(1..=60)
            .map(|number| live(number, "Cluster", "review"))
            .collect::<String>(),
    );
    write(
        &dir,
        "docs/standards/canon.lock",
        "format = 2\ntool = \"canon 0.0.0\"\n\n\
         [canon]\nurl = \"https://example.invalid/canon\"\nname = \"example\"\n\
         commit = \"0000000000000000000000000000000000000000\"\n\n\
         [[standard]]\nid = \"STD-02\"\nversion = 2\ntree = \"t2\"\n\n\
         [[standard]]\nid = \"STD-03\"\nversion = 1\ntree = \"t3\"\n",
    );

    let json_out = resolve(&fx, &dir, &["--tags", "big,rust", "--paths", "src/lib.rs"]);
    assert_eq!(json_out["bound"]["reduced"], true, "{json_out}");
    let std02 = json_out["standards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == "STD-02")
        .unwrap();
    assert_eq!(std02["index"]["form"], "headings", "{std02}");
    assert_eq!(
        std02["index"]["clusters"],
        json!([
            {"name": "Form", "count": 2, "ranges": "R1–R2"},
            {"subgroup": "rust", "name": "Form", "count": 1, "ranges": "R3"},
        ]),
        "{std02}"
    );

    let human = run_in(&fx, &dir, &["--tags", "big,rust", "--paths", "src/lib.rs"]);
    assert_eq!(human.status.code(), Some(0), "{}", text(&human.stderr));
    let stdout = text(&human.stdout);
    assert!(stdout.contains("\n  Form (2): R1–R2\n"), "{stdout}");
    assert!(stdout.contains("\n  rust/Form (1): R3\n"), "{stdout}");
}
