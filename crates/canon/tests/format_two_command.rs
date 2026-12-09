//! Format 2 through the offline CLI, from the source commit to an adopter's checks.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "integration fixtures read and write their own files"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixture setup must succeed"
)]

mod support;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use support::Fixture;

const STD: &str = "standards/STD-02-todo-comments";

struct Repos {
    fx: Fixture,
    canon: PathBuf,
    adopter: PathBuf,
}

impl Repos {
    fn new(profile: Option<&str>) -> Self {
        let fx = Fixture::new();
        let canon = fx.elsewhere("canon");
        support::copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
            &canon,
        );
        edit(
            &canon.join("canon.toml"),
            "retired = [",
            "retired = [{ id = \"STD-04\", rules = { R1 = [\"STD-03 §R1\"], R2 = [] }, relocated = { R2 = \"runbook.md\" } }, ",
        );
        edit(
            &canon.join(STD).join("rules.toml"),
            "check = \"review\"\nsubgroup",
            "check = \"portable\"\nscript = \"checks/rust.sh\"\nsubgroup",
        );
        std::fs::write(canon.join(STD).join("checks/rust.sh"), ": > ran-rust\n").unwrap();
        fx.git(&canon, &["init", "-q"]);
        fx.serve("https://example.invalid/canon", &canon);
        let adopter = fx.elsewhere("clones/example-app");
        std::fs::create_dir_all(&adopter).unwrap();
        let profile = profile
            .map(|list| format!("format = 2\nprofile = {list}\n"))
            .unwrap_or_default();
        let record = format!(
            "[adopt]\n{profile}canon = \"https://example.invalid/canon\"\n\
             standards = [\"STD-02\", \"STD-04\"]\n"
        );
        std::fs::write(adopter.join("canon.toml"), record).unwrap();
        fx.git(&adopter, &["init", "-q"]);
        let repos = Self { fx, canon, adopter };
        repos.commit(&repos.canon);
        repos
    }

    fn commit(&self, dir: &Path) {
        self.fx.git(dir, &["add", "-A"]);
        self.fx.git(dir, &["commit", "-qm", "fixture revision"]);
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self
            .fx
            .cmd(args)
            .arg("--json")
            .current_dir(&self.adopter)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn sync(&self) -> Value {
        self.json(&["sync", "--canon", self.canon.to_str().unwrap()])
    }

    fn check(&self) -> Value {
        self.json(&["check", "--canon", self.canon.to_str().unwrap()])
    }

    fn status(&self) -> Value {
        self.json(&[
            "status",
            self.canon.to_str().unwrap(),
            "--clones",
            self.adopter.parent().unwrap().to_str().unwrap(),
        ])
    }
}

fn edit(file: &Path, from: &str, to: &str) {
    let before = std::fs::read_to_string(file).unwrap();
    assert!(before.contains(from), "{file:?} lacks {from:?}");
    std::fs::write(file, before.replacen(from, to, 1)).unwrap();
}

#[test]
fn detects_undeclared_source_and_verifies_an_excluded_script_before_running_any_check() {
    let repos = Repos::new(Some("[]"));
    let synced = repos.sync();
    assert!(
        synced["retirements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row.as_str().unwrap().contains("STD-04 §R1: STD-01 §R1"))
    );
    let paths = ["resolve", "--paths", "src/change.rs"];
    let resolved = repos.json(&paths);
    assert_eq!(resolved["standards"][0]["parts"], json!(["common"]));
    assert_eq!(resolved["bound"]["rules"], 2);
    repos.check();
    assert!(!repos.adopter.join("ran-rust").exists());
    let script = repos.adopter.join("docs").join(STD).join("checks/rust.sh");
    std::fs::write(&script, ": > tampered-script-ran\n").unwrap();
    let out = repos
        .fx
        .cmd(&["check"])
        .current_dir(&repos.adopter)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(!repos.adopter.join("tampered-script-ran").exists());
    std::fs::write(repos.adopter.join("main.rs"), "fn main() {}").unwrap();
    let resolved = repos.json(&paths);
    assert_eq!(resolved["errors"][0]["code"], "profile_undeclared");
    assert_eq!(resolved["standards"][0]["parts"], json!(["common", "rust"]));
    assert_eq!(resolved["bound"]["rules"], 3);
    repos.sync();
    repos.check();
    assert!(repos.adopter.join("ran-rust").exists());
}

#[test]
fn an_unspecified_profile_uses_subgroup_binds_and_follows_two_hops_offline() {
    let repos = Repos::new(None);
    repos.sync();
    let plain = repos.json(&["resolve", "--paths", "src/code.py"]);
    assert_eq!(plain["bound"]["rules"], 2);
    let rust = repos.json(&["resolve", "--paths", "src/code.rs"]);
    assert_eq!(rust["bound"]["rules"], 3);
    repos.check();
    assert!(repos.adopter.join("ran-rust").is_file());
    let resolved = repos.json(&["resolve", "--text", "STD-04 §R1, R2 and STD-03 §R2"]);
    assert_eq!(resolved["errors"], json!([]));
    assert_eq!(
        resolved["forwarded"][0]["successors"],
        json!(["STD-01 §R1"])
    );
    assert_eq!(resolved["forwarded"][1]["relocated"], json!(["runbook.md"]));
    assert_eq!(resolved["forwarded"][2]["successors"], json!(["CP-1"]));
}

#[test]
fn generator_only_changes_keep_tree_ids_and_drift_compares_both_versions() {
    let repos = Repos::new(Some("[]"));
    repos.sync();
    repos.commit(&repos.adopter);
    repos.fx.git(
        &repos.adopter,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let standard = repos.canon.join(STD);
    let status = repos.status();
    let pin = status["standards"][1]["tree"].clone();
    assert_eq!(status["adopters"][0]["principles_distance"], "current");
    edit(&standard.join("INDEX.md"), "generator 2:", "generator 3:");
    repos.commit(&repos.canon);
    assert_eq!(repos.status()["standards"][1]["tree"], pin);
    assert_eq!(repos.check()["standards"][0]["distance"], "current");
    edit(&standard.join("STD-02.md"), "version: 2", "version: 3");
    edit(
        &standard.join("rules.toml"),
        "subgroup = \"rust\"",
        "subgroup = \"rust\"\nchanged = { version = 3, date = \"2026-11-20\" }",
    );
    repos.commit(&repos.canon);
    let distance = || repos.status()["adopters"][0]["pins"][0]["distance"].clone();
    assert_eq!(distance(), "inapplicable");
    assert_eq!(repos.check()["standards"][0]["distance"], "inapplicable");
    let lock = repos.adopter.join("docs/standards/canon.lock");
    let saved = std::fs::read_to_string(&lock).unwrap();
    let missing = saved
        .lines()
        .map(|line| {
            if line.starts_with("commit = ") {
                format!("commit = \"{}\"", "a".repeat(40))
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&lock, missing).unwrap();
    repos.commit(&repos.adopter);
    repos.fx.git(
        &repos.adopter,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    assert_eq!(distance(), "behind");
    std::fs::write(lock, saved).unwrap();
    repos.commit(&repos.adopter);
    repos.fx.git(
        &repos.adopter,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    assert_eq!(distance(), "inapplicable");
    let line = "- **R2.** A TODO SHOULD say what is left in one sentence.";
    edit(&standard.join("STD-02.md"), line, "");
    edit(
        &standard.join("rust/rules.md"),
        "### Form",
        &format!("### Form\n\n{line}"),
    );
    edit(
        &standard.join("rules.toml"),
        "[R2]",
        "[R2]\nsubgroup = \"rust\"",
    );
    repos.commit(&repos.canon);
    assert_eq!(distance(), "behind");
    repos.sync();
    repos.commit(&repos.adopter);
    repos.fx.git(
        &repos.adopter,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    edit(&standard.join("STD-02.md"), "version: 3", "version: 4");
    edit(
        &standard.join("STD-02.md"),
        "### Form",
        &format!("### Form\n\n{line}"),
    );
    edit(&standard.join("rust/rules.md"), line, "");
    edit(
        &standard.join("rules.toml"),
        "[R2]\nsubgroup = \"rust\"",
        "[R2]",
    );
    repos.commit(&repos.canon);
    assert_eq!(distance(), "behind");
    let principles = repos.canon.join("standards/principles/principles.md");
    edit(&principles, "version: 2", "version: 3");
    repos.commit(&repos.canon);
    assert_eq!(
        repos.status()["adopters"][0]["principles_distance"],
        "behind"
    );
}

#[test]
fn reviewed_parts_follow_local_globs_declines_and_lifecycle() {
    let repos = Repos::new(Some("[\"rs\"]"));
    let config = repos.adopter.join("canon.toml");
    let record = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        format!("{record}\n[adopt.binds]\n\"STD-02/rs\" = [\"templates/**\"]\n"),
    )
    .unwrap();
    repos.sync();
    let resolved = repos.json(&["resolve", "--paths", "templates/input"]);
    assert_eq!(resolved["standards"][0]["parts"], json!(["common", "rust"]));
    assert_eq!(
        repos.json(&["resolve", "--topic", "rust"])["bound"]["rules"],
        1
    );
    let record = std::fs::read_to_string(&config).unwrap();
    let declined = r#"
[[adopt.declined]]
standard = "STD-02"
subgroup = "rs"
version = 1
reason = "Separate Rust review"
decision = "decision.md"

[[adopt.deviation]]
rule = "STD-02@2 §R1"
kind = "debt"
decision = "decision.md"
until = "TEAM-12"
"#;
    std::fs::write(&config, format!("{record}{declined}")).unwrap();
    let refused = repos
        .fx
        .cmd(&["check", "--json"])
        .current_dir(&repos.adopter)
        .output()
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&refused.stderr).unwrap()["code"],
        "checks_stale"
    );
    repos.sync();
    let resolved = repos.json(&["resolve", "--paths", "src/main.rs"]);
    assert_eq!(resolved["standards"][0]["parts"], json!(["common"]));
    let rule = &resolved["standards"][0]["index"]["clusters"][0]["rules"][0];
    assert_eq!(rule["deviation"]["decision"], "decision.md");
    repos.commit(&repos.adopter);
    repos.fx.git(
        &repos.adopter,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let status = repos.json(&[
        "status",
        repos.canon.to_str().unwrap(),
        "--clones",
        repos.adopter.parent().unwrap().to_str().unwrap(),
        "--closed-task",
        "TEAM-12",
    ]);
    let findings = status["adopters"][0]["findings"].as_array().unwrap();
    for code in ["debt_due", "decline_due"] {
        assert!(
            findings.iter().any(|finding| finding["code"] == code),
            "{findings:?}"
        );
    }
    std::fs::write(&config, record).unwrap();
    edit(
        &repos.canon.join(STD).join("rust/rules.md"),
        "status: active",
        "status: draft",
    );
    repos.commit(&repos.canon);
    repos.sync();
    let resolved = repos.json(&["resolve", "--paths", "src/main.rs"]);
    assert_eq!(resolved["standards"][0]["parts"], json!(["common"]));
    repos.check();
    assert!(!repos.adopter.join("ran-rust").exists());
}
