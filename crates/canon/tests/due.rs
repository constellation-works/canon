//! `canon due` through the built binary: in a synced adopter it counts each
//! standard's ledger and returns the coldest due files, a directory's files
//! together, within its bounds; a file certified and then changed is due
//! again; a ledger that cannot be parsed fails; a shallow clone is ordered
//! by path; and in a format 2 adopter a rule added since a row is due
//! alone, with the adopter's deviation shown. It writes nothing. Its JSON
//! and text output are goldens.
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
    reason = "a test writes an adopter's files and reads what the binary left"
)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{CommandDeadline as _, Fixture, text, tree};

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output_with_deadline().unwrap()
}

/// The binary with `args` and `--json`, run in `dir`; it must succeed.
fn json_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Value {
    let out = run_in(fx, dir, &[args, &["--json"]].concat());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// Commit everything in `dir` with author and committer dated `day`, noon
/// UTC.
fn commit_at(fx: &Fixture, dir: &Path, day: &str) {
    fx.git(dir, &["add", "-A"]);
    let stamp = format!("{day}T12:00:00Z");
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(["commit", "-q", "-m", day])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env("GIT_AUTHOR_DATE", &stamp)
        .env("GIT_COMMITTER_DATE", &stamp)
        .output_with_deadline()
        .unwrap();
    assert!(out.status.success(), "commit: {out:?}");
}

/// Certify `paths` against STD-01 in `dir`, with `open` when given.
fn certify(fx: &Fixture, dir: &Path, open: Option<&str>, paths: &[&str]) {
    let mut args = vec!["certify", "--standard", "STD-01", "--by", "a-reader"];
    if let Some(open) = open {
        args.extend(["--open", open]);
    }
    args.extend(paths);
    let out = run_in(fx, dir, &args);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
}

/// An adopter of the fixture canon's STD-01 (bound to `src/**`, R2 read by
/// a reader), which also binds `docs/**` so the vendored copy under
/// `docs/standards` matches a glob. Its files, committed on 2026-01-05:
/// `docs/guide.md`, `src/old.rs` and `src/deep/x.rs`; on 2026-03-01:
/// `src/main.rs` and `src/cli.rs`.
fn adopter(fx: &Fixture) -> PathBuf {
    let canon = fx.canon("canon");
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    let url = "https://example.invalid/canon";
    fx.serve(url, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src/deep")).unwrap();
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "[adopt]\ncanon = \"{url}\"\nstandards = [\"STD-01\"]\n\n\
             [adopt.binds]\n\"STD-01\" = [\"docs/**\"]\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("AGENTS.md"), "# Agents\n").unwrap();
    std::fs::write(dir.join("docs/guide.md"), "# Guide\n\nRead me.\n").unwrap();
    std::fs::write(dir.join("src/old.rs"), "fn old() {}\n").unwrap();
    std::fs::write(dir.join("src/deep/x.rs"), "fn x() {}\nfn y() {}\n").unwrap();
    fx.git(&dir, &["init", "-q", "-b", "main"]);
    let synced = run_in(fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    commit_at(fx, &dir, "2026-01-05");
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(
        dir.join("src/cli.rs"),
        "// TODO(<id>): parse.\npub fn run() {}\n",
    )
    .unwrap();
    commit_at(fx, &dir, "2026-03-01");
    dir
}

/// The batch's paths, in order.
fn paths(due: &Value) -> Vec<String> {
    due["batch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn due_counts_the_ledger_and_returns_the_coldest_due_files_together() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    certify(&fx, &dir, Some("R2"), &["src/cli.rs"]);
    certify(&fx, &dir, None, &["src/old.rs"]);
    let before = tree(&dir);
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();

    let due = json_in(&fx, &dir, &["due"]);
    let shown = run_in(&fx, &dir, &["due"]);

    goldens().assert(
        "output/due.json",
        &format!("{}\n", serde_json::to_string_pretty(&due).unwrap()),
    );
    assert_eq!(shown.status.code(), Some(0), "{}", text(&shown.stderr));
    goldens().assert("output/due.txt", &text(&shown.stdout));
    let standard = &due["standards"][0];
    assert_eq!(
        [
            &standard["bound"],
            &standard["clean"],
            &standard["open"],
            &standard["due"]
        ],
        [&json!(5), &json!(1), &json!(1), &json!(3)]
    );
    assert_eq!(
        paths(&due),
        ["docs/guide.md", "src/deep/x.rs", "src/main.rs"]
    );
    assert!(
        !paths(&due)
            .iter()
            .any(|path| path.starts_with("docs/standards")),
        "{due}"
    );
    assert_eq!(tree(&dir), before, "due wrote to the working tree");
    assert_eq!(
        std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap(),
        audit,
        "due left an audit line"
    );
}

#[test]
fn a_certified_file_that_changes_is_due_again() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    certify(&fx, &dir, None, &["src/main.rs"]);
    let certified = json_in(&fx, &dir, &["due", "--standard", "STD-01"]);
    std::fs::write(dir.join("src/main.rs"), "fn main() { run(); }\n").unwrap();

    let changed = json_in(&fx, &dir, &["due", "--standard", "STD-01"]);

    assert_eq!(certified["standards"][0]["clean"], 1);
    assert!(!paths(&certified).contains(&"src/main.rs".to_owned()));
    assert_eq!(changed["standards"][0]["clean"], 0);
    let file = changed["batch"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == "src/main.rs")
        .unwrap();
    assert_eq!(
        file["standards"],
        json!([{"standard": "STD-01", "reason": "content", "all": true, "rules": ["R2"]}])
    );
}

#[test]
fn a_merge_that_changes_a_file_is_its_last_changed_commit() {
    let fx = Fixture::new();
    let dir = adopter(&fx);

    fx.git(&dir, &["switch", "-c", "feature"]);
    std::fs::write(dir.join("src/main.rs"), "fn main() { feature(); }\n").unwrap();
    commit_at(&fx, &dir, "2026-04-01");
    fx.git(&dir, &["switch", "main"]);
    std::fs::write(dir.join("src/old.rs"), "fn old() { main(); }\n").unwrap();
    commit_at(&fx, &dir, "2026-04-15");

    let stamp = "2026-05-01T12:00:00Z";
    let merged = fx
        .command("git")
        .arg("-C")
        .arg(&dir)
        .args(["merge", "--no-ff", "--no-edit", "feature"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env("GIT_AUTHOR_DATE", stamp)
        .env("GIT_COMMITTER_DATE", stamp)
        .output_with_deadline()
        .unwrap();
    assert!(merged.status.success(), "merge: {merged:?}");

    let due = json_in(&fx, &dir, &["due"]);
    let files = due["batch"].as_array().unwrap();
    let old = files
        .iter()
        .position(|file| file["path"] == "src/old.rs")
        .unwrap();
    let main = files
        .iter()
        .position(|file| file["path"] == "src/main.rs")
        .unwrap();
    assert!(old < main, "{due}");
    assert_eq!(files[main]["changed"], "2026-05-01", "{due}");
}

#[test]
fn the_batch_keeps_to_its_bounds_and_its_skips() {
    let fx = Fixture::new();
    let dir = adopter(&fx);

    let skipped = json_in(
        &fx,
        &dir,
        &["due", "--skip", "docs/**", "--skip", "src/deep/**"],
    );
    let one = json_in(&fx, &dir, &["due", "--limit", "1"]);
    let lone = json_in(&fx, &dir, &["due", "--lines", "2"]);

    assert_eq!(paths(&skipped), ["src/old.rs", "src/cli.rs", "src/main.rs"]);
    assert_eq!(skipped["standards"][0]["due"], 5, "skips leave the totals");
    assert_eq!(paths(&one), ["docs/guide.md"]);
    // docs/guide.md has 3 lines, past the budget of 2, so it comes alone.
    assert_eq!(paths(&lone), ["docs/guide.md"]);
    assert_eq!(lone["batch"][0]["lines"], 3);
}

#[test]
fn a_ledger_that_cannot_be_parsed_fails_and_names_the_line() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    std::fs::create_dir_all(dir.join("canon.certified")).unwrap();
    std::fs::write(
        dir.join("canon.certified/STD-01.tsv"),
        "# canon certified 1 STD-01\nsrc/main.rs\tnot-a-blob\n",
    )
    .unwrap();

    let out = run_in(&fx, &dir, &["due", "--json"]);

    assert_ne!(out.status.code(), Some(0));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "ledger_invalid");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("canon.certified/STD-01.tsv: line 2:"),
        "{error}"
    );
}

#[test]
fn a_shallow_clone_says_so_and_orders_by_path() {
    let fx = Fixture::new();
    let dir = adopter(&fx);
    let clone = fx.elsewhere("shallow");
    let source = format!("file://{}", dir.display());
    fx.git(
        clone.parent().unwrap(),
        &["clone", "-q", "--depth", "1", &source, "shallow"],
    );

    let out = run_in(&fx, &clone, &["due", "--json"]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let due: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(due["shallow"], true);
    assert!(
        text(&out.stderr).contains("this clone is shallow"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(
        paths(&due),
        [
            "docs/guide.md",
            "src/cli.rs",
            "src/main.rs",
            "src/old.rs",
            "src/deep/x.rs"
        ]
    );
    assert!(due["batch"][0]["changed"].is_null(), "{due}");
}

#[test]
fn a_rule_added_since_a_row_is_due_alone_beside_its_deviation() {
    let fx = Fixture::new();
    let canon = fx.elsewhere("canon");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &canon,
    );
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon"]);
    let url = "https://example.invalid/canon";
    fx.serve(url, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "[adopt]\nformat = 2\nprofile = [\"rs\"]\ncanon = \"{url}\"\n\
             standards = [\"STD-02\"]\n\n\
             [[adopt.deviation]]\nrule = \"STD-02@2 §R2\"\nkind = \"debt\"\n\
             scope = \"src/legacy/**\"\ndecision = \"decision.md\"\n\
             until = \"TEAM-12\"\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    fx.git(&dir, &["init", "-q", "-b", "main"]);
    let synced = run_in(&fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    commit_at(&fx, &dir, "2026-01-05");
    let wrote = run_in(
        &fx,
        &dir,
        &[
            "certify",
            "--standard",
            "STD-02",
            "--by",
            "a-reader",
            "src/main.rs",
        ],
    );
    assert_eq!(wrote.status.code(), Some(0), "{}", text(&wrote.stderr));
    // The row as a reader at version 1 would have left it, before R3.
    let ledger = dir.join("canon.certified/STD-02.tsv");
    let rows = std::fs::read_to_string(&ledger).unwrap();
    std::fs::write(&ledger, rows.replace("\t2\tclean\t", "\t1\tclean\t")).unwrap();

    let due = json_in(&fx, &dir, &["due"]);

    let standard = &due["standards"][0];
    assert_eq!(standard["due"], 1, "{due}");
    assert_eq!(
        due["batch"][0]["standards"],
        json!([{"standard": "STD-02", "reason": "rules", "all": false, "rules": ["R3"]}])
    );
    let rules = standard["rules"].as_array().unwrap();
    assert_eq!(
        rules.iter().map(|rule| &rule["id"]).collect::<Vec<_>>(),
        [&json!("R2"), &json!("R3")]
    );
    assert_eq!(
        rules[0]["deviation"],
        json!({"kind": "debt", "scope": "src/legacy/**", "decision": "decision.md"})
    );
}

#[test]
fn a_certified_root_path_starting_with_a_quote_stays_clean() {
    let fx = Fixture::new();
    let canon = fx.canon("canon");
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    let url = "https://example.invalid/canon";
    fx.serve(url, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "[adopt]\ncanon = \"{url}\"\nstandards = [\"STD-01\"]\n\n\
             [adopt.binds]\n\"STD-01\" = [\"**/*.rs\"]\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("AGENTS.md"), "# Agents\n").unwrap();
    let quoted = "\"rootquote\".rs";
    std::fs::write(dir.join(quoted), "fn quoted() {}\n").unwrap();
    fx.git(&dir, &["init", "-q", "-b", "main"]);
    let synced = run_in(&fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    commit_at(&fx, &dir, "2026-01-05");
    certify(&fx, &dir, None, &[quoted]);

    let due = json_in(&fx, &dir, &["due", "--standard", "STD-01"]);

    assert_eq!(due["standards"][0]["clean"], 1, "{due}");
    assert_eq!(due["standards"][0]["due"], 0, "{due}");
    assert!(!paths(&due).contains(&quoted.to_owned()), "{due}");

    // A sibling matching the unquoted prefix must not change the hash.
    std::fs::write(dir.join("rootquote"), "fn other() {}\n").unwrap();
    let again = json_in(&fx, &dir, &["due", "--standard", "STD-01"]);

    assert_eq!(again["standards"][0]["clean"], 1, "{again}");
    assert_eq!(again["standards"][0]["due"], 0, "{again}");
    assert!(!paths(&again).contains(&quoted.to_owned()), "{again}");
}
