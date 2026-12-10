//! `canon certify` through the built binary: in a synced adopter it writes
//! one sorted row per file into `canon.certified/STD-nn.tsv`, with each
//! file's blob id, the pinned version, the UTC date, the result and the
//! reader, and drops the row of a path the standard no longer binds; its
//! JSON and tab-separated output are goldens.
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
    reason = "a test writes an adopter's files and reads the ledger the binary wrote"
)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Output;
use support::{CommandDeadline as _, Fixture, text};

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

#[test]
fn certify_writes_one_row_per_file_and_drops_unbound_rows() {
    let fx = Fixture::new();
    let canon = fx.canon("canon");
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    let url = "https://example.invalid/canon";
    fx.serve(url, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\ncanon = \"{url}\"\nstandards = [\"STD-01\"]\n"),
    )
    .unwrap();
    std::fs::write(dir.join("AGENTS.md"), "# Agents\n").unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(dir.join("src/cli.rs"), "// TODO(<id>): parse.\n").unwrap();
    std::fs::write(dir.join("README.md"), "# Adopter\n").unwrap();
    fx.git(&dir, &["init", "-q", "-b", "main"]);
    let synced = run_in(&fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    // A row by hand for a path STD-01 (bound to src/**) does not bind.
    std::fs::create_dir_all(dir.join("canon.certified")).unwrap();
    let earlier =
        "README.md\t0123456789abcdef0123456789abcdef01234567\t1\tclean\t2026-11-01\tearlier\n";
    std::fs::write(
        dir.join("canon.certified/STD-01.tsv"),
        format!("# canon certified 1 STD-01\n{earlier}"),
    )
    .unwrap();
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopt"]);

    let args = [
        "certify",
        "--standard",
        "STD-01",
        "--by",
        "a-reader",
        "--open",
        "R2",
        "src/main.rs",
        "src/cli.rs",
    ];
    let out = run_in(&fx, &dir, &[&args[..], &["--json"]].concat());

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let mut payload: Value = serde_json::from_slice(&out.stdout).unwrap();
    let date = payload["date"].as_str().unwrap().to_owned();
    assert!(canon_core::format::date::is_date(&date), "{payload}");
    payload["date"] = json!("<today>");
    goldens().assert(
        "output/certify.json",
        &format!("{}\n", serde_json::to_string_pretty(&payload).unwrap()),
    );
    let ledger = std::fs::read_to_string(dir.join("canon.certified/STD-01.tsv")).unwrap();
    let rows: Vec<String> = payload["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            format!(
                "{}\t{}\t1\topen:R2\t{date}\ta-reader\n",
                row["path"].as_str().unwrap(),
                row["blob"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        ledger,
        format!("# canon certified 1 STD-01\n{}", rows.concat())
    );

    let again = run_in(&fx, &dir, &args);

    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    goldens().assert("output/certify.txt", &text(&again.stdout));
}

#[test]
fn certify_refuses_a_format_two_subgroup_with_malformed_binds_and_writes_nothing() {
    let fx = Fixture::new();
    let canon = fx.elsewhere("canon");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &canon,
    );
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    let url = "https://example.invalid/canon";
    fx.serve(url, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\nformat = 2\ncanon = \"{url}\"\nstandards = [\"STD-02\"]\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/code.rs"), "fn main() {}\n").unwrap();
    fx.git(&dir, &["init", "-q", "-b", "main"]);
    let synced = run_in(&fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopt"]);
    let args = [
        "certify",
        "--standard",
        "STD-02",
        "--by",
        "a-reader",
        "src/code.rs",
    ];
    let first = run_in(&fx, &dir, &args);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let ledger = dir.join("canon.certified/STD-02.tsv");
    let before = std::fs::read_to_string(&ledger).unwrap();
    // The subgroup the file binds through is read in place of the canon's.
    let rules = dir.join("docs/standards/STD-02-todo-comments/rust/rules.md");
    let written = std::fs::read_to_string(&rules).unwrap();
    assert!(written.contains("globs: [\"**/*.rs\"]"));
    std::fs::write(
        &rules,
        written.replacen("globs: [\"**/*.rs\"]", "colours: [red]", 1),
    )
    .unwrap();

    let resolved = run_in(&fx, &dir, &["resolve", "--paths", "src/code.rs", "--json"]);
    let payload: Value = serde_json::from_slice(&resolved.stdout).unwrap();
    assert_eq!(payload["errors"][0]["code"], "binds_invalid", "{payload}");
    let out = run_in(&fx, &dir, &[&args[..], &["--json"]].concat());

    assert_ne!(out.status.code(), Some(0), "{}", text(&out.stdout));
    assert!(
        text(&out.stderr).contains("binds_invalid"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(std::fs::read_to_string(&ledger).unwrap(), before);
}
