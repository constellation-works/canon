//! `canon migrate` through the built binary: it gives a canon in the old
//! layout its `canon.toml` and one `rules.toml` per standard, read from the
//! prose, and the result lints clean; it is audited in the data directory;
//! and it refuses, writing nothing, when a target exists, no standard is
//! found, an argument is not one the format accepts, or the migrated canon
//! would not pass the lint. Each test copies `tests/fixture/legacy/`.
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
    reason = "a test reads what the binary wrote and locks a directory's mode"
)]

mod support;

use cw_testkit::Goldens;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Output;
use support::Fixture;

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A fixture with a copy of the legacy canon at `legacy/`.
fn legacy() -> (Fixture, PathBuf) {
    let fx = Fixture::new();
    let dir = fx.legacy("legacy");
    (fx, dir)
}

/// The binary with `args`, run in `dir`, so the output names it `.`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output().unwrap()
}

/// `migrate` of the fixture as `example`, and any further `args`.
fn migrate_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut full = vec!["migrate", "example"];
    full.extend_from_slice(args);
    run_in(fx, dir, &full)
}

/// Every file under `dir`, relative to it, with its bytes, never following
/// a link.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                pending.push(path);
                continue;
            }
            let rel = path
                .strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            found.insert(rel, std::fs::read(&path).unwrap());
        }
    }
    found
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// The error object a `--json` failure printed on stderr.
fn error(out: &Output) -> serde_json::Value {
    serde_json::from_slice(&out.stderr).unwrap()
}

#[test]
fn migrate_writes_the_declaration_and_an_index_per_standard_that_lint_clean() {
    let (fx, dir) = legacy();
    let before = files(&dir);
    let out = migrate_in(&fx, &dir, &["--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    goldens().assert("output/migrate.json", &text(&out.stdout));
    let after = files(&dir);
    let added: Vec<&String> = after
        .keys()
        .filter(|key| !before.contains_key(*key))
        .collect();
    assert_eq!(
        added,
        [
            "canon.toml",
            "docs/standards/STD-01-todo-comments/rules.toml",
            "docs/standards/STD-02-commit-messages/rules.toml",
        ]
    );
    for (path, bytes) in &before {
        assert_eq!(after.get(path), Some(bytes), "{path} changed");
    }
    assert_eq!(
        text(&after["canon.toml"]),
        "[canon]\nformat = 1\nname = \"example\"\npath = \"docs/standards\"\n"
    );
    goldens().assert(
        "migrate/STD-01-rules.toml",
        &text(&after["docs/standards/STD-01-todo-comments/rules.toml"]),
    );
    let lint = run_in(&fx, &dir, &["lint"]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
}

#[test]
fn migrate_shows_one_row_per_standard_and_names_what_it_wrote() {
    let (fx, dir) = legacy();
    let out = migrate_in(&fx, &dir, &["--format", "table"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    goldens().assert("output/migrate.table.txt", &text(&out.stdout));
    assert_eq!(
        text(&out.stderr),
        ".: migrated 2 standard(s), 3 file(s) written; run 'canon lint' next\n"
    );
}

#[test]
fn migrate_is_audited_in_the_data_directory_never_in_the_canon() {
    let (fx, dir) = legacy();
    let out = migrate_in(&fx, &dir, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["command"], "migrate");
    assert_eq!(line["status"], "success");
    assert!(!dir.join("docs/standards/audit.jsonl").exists());
}

#[test]
fn a_canon_already_migrated_in_whole_or_in_part_is_refused_and_nothing_is_written() {
    for existing in [
        "canon.toml",
        "docs/standards/STD-02-commit-messages/rules.toml",
    ] {
        let (fx, dir) = legacy();
        std::fs::write(dir.join(existing), "mine\n").unwrap();
        let before = files(&dir);
        let out = migrate_in(&fx, &dir, &["--json"]);
        assert_eq!(out.status.code(), Some(1), "{existing}");
        assert_eq!(error(&out)["code"], "canon_exists", "{existing}");
        assert!(
            error(&out)["error"].as_str().unwrap().contains(existing),
            "{existing}: {}",
            error(&out)
        );
        assert_eq!(files(&dir), before, "{existing}");
    }
}

#[test]
fn a_migration_that_would_not_lint_clean_prints_the_lint_and_writes_nothing() {
    let (fx, dir) = legacy();
    let why = dir.join("docs/standards/STD-02-commit-messages/why.md");
    std::fs::write(&why, "# Why: commit messages\n").unwrap();
    let before = files(&dir);
    let out = migrate_in(&fx, &dir, &["--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(error(&out)["code"], "migrate_unclean");
    assert_eq!(
        error(&out)["error"],
        ".: after migration the canon would have 1 lint error(s); nothing was written"
    );
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["problems"][0]["code"], "why_missing");
    assert_eq!(payload["problems"][0]["standard"], "STD-02");
    assert_eq!(files(&dir), before);
    // The audit line once called the refused run a success.
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["command"], "migrate");
    assert_eq!(line["status"], "failure");
    assert_eq!(line["error_code"], "migrate_unclean");
}

#[test]
fn a_directory_without_standards_is_named() {
    let (fx, dir) = legacy();
    for path in ["none", "docs/standards/STD-02-commit-messages"] {
        let out = run_in(&fx, &dir, &["migrate", "example", "--path", path, "--json"]);
        assert_eq!(out.status.code(), Some(1), "{path}");
        assert_eq!(error(&out)["code"], "standards_missing", "{path}");
        assert_eq!(
            error(&out)["error"],
            format!(".: {path} holds no standard to migrate")
        );
    }
    assert!(!dir.join("canon.toml").exists());
}

#[test]
fn migrate_refuses_a_name_or_a_path_the_format_does_not_accept() {
    let (fx, dir) = legacy();
    let before = files(&dir);
    let cases: [&[&str]; 4] = [
        &["Bad_Name"],
        &["ok", "--path", "../docs"],
        &["ok", "--path", "a/.git"],
        &["ok", "--path", ""],
    ];
    for args in cases {
        let mut full = vec!["migrate", "--json"];
        full.extend_from_slice(args);
        let out = run_in(&fx, &dir, &full);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert_eq!(error(&out)["code"], "config_invalid", "{args:?}");
    }
    assert_eq!(files(&dir), before);
}

#[test]
fn a_failure_while_writing_removes_what_migrate_wrote() {
    use std::os::unix::fs::PermissionsExt as _;
    let (fx, dir) = legacy();
    let locked = dir.join("docs/standards/STD-02-commit-messages");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let probe = locked.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        std::fs::remove_file(probe).unwrap();
        let reason = concat!(
            "skip: this caller can bypass directory mode 0555 (for example, via ",
            "CAP_DAC_OVERRIDE); the rollback assertions did not run",
        );
        assert!(std::env::var_os("CI").is_none(), "{reason}");
        writeln!(std::io::stderr().lock(), "{reason}").unwrap();
        return;
    }
    let before = files(&dir);
    let out = migrate_in(&fx, &dir, &["--json"]);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(files(&dir), before);
    let retry = migrate_in(&fx, &dir, &[]);
    assert_eq!(retry.status.code(), Some(0), "{}", text(&retry.stderr));
}
