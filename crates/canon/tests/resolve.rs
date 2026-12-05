//! `canon resolve` through the built binary (design §6.1 and §15, Resolve):
//! tags match ignoring case and keep the change's spelling; globs are
//! anchored at the root and an adopter's globs add and never remove; a
//! citation is returned as cited, a retired rule with the live rule it was
//! merged into, and a rule the pin lacks or a standard not adopted is an
//! error entry; over the limit each index is its cluster headings, and
//! naming one standard lists it whole.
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
             - **R4.** *Retired in v2.* Merged into R2.\n",
        ),
    );
    write(
        &dir,
        &format!("{base}/STD-07-ui/rules.toml"),
        &format!(
            "{}{}{}[R4]\nstate = \"retired\"\ncluster = \"Colour\"\nadded = \"unknown\"\n\
             origin = \"unrecorded\"\ncheck = \"review\"\n\
             retired = {{ version = 2, date = \"2026-12-01\" }}\nmerged_into = \"R2\"\n",
            live(1, "Layout", "portable"),
            live(2, "Layout", "local"),
            live(3, "Colour", "review"),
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
