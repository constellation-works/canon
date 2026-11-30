//! `canon init` through the built binary: it writes `canon.toml` and the
//! template and nothing else, the canon it starts lints clean, it is audited
//! in the data directory, and it refuses, writing nothing, when a target
//! exists or an argument is not one the format accepts.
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
    reason = "a test reads what the binary wrote"
)]

mod support;

use cw_testkit::Goldens;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Output;
use support::Fixture;

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output().unwrap()
}

/// Every file under `dir`, relative to it, with its bytes.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let rel = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                found.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// A working directory in the fixture, outside the home and the data root.
fn work(fx: &Fixture) -> std::path::PathBuf {
    let dir = fx.elsewhere("work/.keep").parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn init_writes_the_declaration_and_the_template_and_the_canon_lints_clean() {
    let fx = Fixture::new();
    let work = work(&fx);
    let out = run_in(&fx, &work, &["init", "my-rules", "new", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    goldens().assert("output/init.json", &text(&out.stdout));
    let written: Vec<String> = files(&work.join("new")).into_keys().collect();
    assert_eq!(
        written,
        vec![
            "canon.toml",
            "docs/standards/_template/CHANGELOG.md",
            "docs/standards/_template/STD-nn.md",
            "docs/standards/_template/checks.md",
            "docs/standards/_template/exemplars.md",
            "docs/standards/_template/why.md",
        ]
    );
    let config = std::fs::read_to_string(work.join("new/canon.toml")).unwrap();
    assert_eq!(
        config,
        "[canon]\nformat = 1\nname = \"my-rules\"\npath = \"docs/standards\"\n"
    );
    let lint = run_in(&fx, &work, &["lint", "new"]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
}

#[test]
fn init_is_audited_in_the_data_directory_never_in_the_canon() {
    // The positional directory once shared the global `--root` flag's id, so
    // the canon's directory became the data directory.
    let fx = Fixture::new();
    let work = work(&fx);
    let out = run_in(&fx, &work, &["init", "my-rules", "new"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        !text(&out.stderr).contains("warning"),
        "{}",
        text(&out.stderr)
    );
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["command"], "init");
    assert_eq!(line["status"], "success");
    assert!(!work.join("new/audit.jsonl").exists());
}

#[test]
fn init_takes_a_standards_directory_of_its_own() {
    let fx = Fixture::new();
    let work = work(&fx);
    let out = run_in(&fx, &work, &["init", "my-rules", ".", "--path", "rules"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(work.join("rules/_template/STD-nn.md").is_file());
    assert_eq!(run_in(&fx, &work, &["lint"]).status.code(), Some(0));
}

#[test]
fn init_writes_nothing_over_a_declaration_or_a_template_already_there() {
    let fx = Fixture::new();
    let work = work(&fx);
    for existing in [
        "canon.toml",
        "docs/standards/_template/why.md",
        "docs/standards/_template",
    ] {
        let dir = work.join(existing.replace('/', "-"));
        let target = dir.join(existing);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        if existing.ends_with("_template") {
            std::fs::create_dir_all(&target).unwrap();
        } else {
            std::fs::write(&target, "mine\n").unwrap();
        }
        let before = files(&dir);
        let out = run_in(&fx, &dir, &["init", "my-rules", "--json"]);
        assert_eq!(out.status.code(), Some(1), "{existing}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "canon_exists", "{existing}");
        assert_eq!(files(&dir), before, "{existing}");
    }
}

#[test]
fn init_refuses_a_name_or_a_path_the_format_does_not_accept() {
    let fx = Fixture::new();
    let work = work(&fx);
    let cases: [&[&str]; 6] = [
        &["Bad_Name"],
        &["a\"b"],
        &[""],
        &["ok", "--path", "../out"],
        &["ok", "--path", ""],
        &["ok", "--path", "a/./b"],
    ];
    for args in cases {
        let mut full = vec!["init", "--json"];
        full.extend_from_slice(args);
        let out = run_in(&fx, &work, &full);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "config_invalid", "{args:?}");
        assert!(files(&work).is_empty(), "{args:?}");
    }
}
