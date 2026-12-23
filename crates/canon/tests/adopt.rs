//! `canon adopt` through the built binary: it edits `[adopt] standards` in
//! `canon.toml` and nothing else, keeping every other byte; it starts the
//! table only with a canon URL; it refuses, writing nothing, a duplicate,
//! an undeclared or a malformed id; it is audited; and `canon lint` then
//! validates the declaration, beside a canon's own table too.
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
    reason = "a test writes canon.toml and config.toml and reads what the binary wrote"
)]

mod support;

use cw_testkit::Goldens;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Output;

use support::Fixture;

/// A declaration with comments, a canon table and a multi-line list.
const DECLARED: &str = "\
# This repository hosts a canon and adopts another.
[canon]
format = 1
name = \"team\"

[adopt]
canon = \"https://example.invalid/canon\" # the upstream canon
standards = [
  \"STD-01\", # cli
  \"STD-02\",
]

[adopt.gates]
\"STD-01 §R5\" = \"make cli-contract\"
";

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A working directory in the fixture holding `config` as `canon.toml`,
/// or no `canon.toml` when `None`.
fn repo(fx: &Fixture, name: &str, config: Option<&str>) -> PathBuf {
    let dir = fx.elsewhere(name);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(config) = config {
        std::fs::write(dir.join("canon.toml"), config).unwrap();
    }
    dir
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output().unwrap()
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// `canon.toml` in `dir`.
fn config(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("canon.toml")).unwrap()
}

#[test]
fn adopt_edits_only_the_list_and_keeps_every_other_byte() {
    let fx = Fixture::new();
    let dir = repo(&fx, "repo", Some(DECLARED));

    let out = run_in(&fx, &dir, &["adopt", "STD-05", "--json"]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    goldens().assert("output/adopt.json", &text(&out.stdout));
    assert_eq!(
        config(&dir),
        DECLARED.replace("  \"STD-02\",\n", "  \"STD-02\", \"STD-05\",\n")
    );
    let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    assert_eq!(entries.len(), 1, "adopt vendors nothing: {entries:?}");

    let removed = run_in(&fx, &dir, &["adopt", "--remove", "STD-01", "STD-05"]);

    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    assert_eq!(
        config(&dir),
        DECLARED.replace(
            "  \"STD-01\", # cli\n  \"STD-02\",\n",
            "   # cli\n  \"STD-02\" \n"
        )
    );
}

#[test]
fn removing_standards_preserves_independent_comments() {
    let fx = Fixture::new();
    for (name, list, remove, expected) in [
        (
            "last",
            "[\n  # adoption policy\n  \"STD-01\",\n]",
            "STD-01",
            vec![],
        ),
        (
            "first",
            "[\n  \"STD-01\",\n  # adoption policy\n  \"STD-02\",\n]",
            "STD-01",
            vec!["STD-02"],
        ),
        (
            "second",
            "[\n  \"STD-01\",\n  # adoption policy\n  \"STD-02\"\n]",
            "STD-02",
            vec!["STD-01"],
        ),
    ] {
        let source = format!("[adopt]\ncanon = \"u\"\nstandards = {list}\n");
        let dir = repo(&fx, name, Some(&source));
        let out = run_in(&fx, &dir, &["adopt", "--remove", remove]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let result = config(&dir);
        assert!(result.contains("# adoption policy"), "{result}");
        let parsed = canon_core::format::config::parse(&result).unwrap();
        assert_eq!(parsed.adopt.unwrap().standards, expected);
    }
}

#[test]
fn adopt_starts_the_table_only_when_given_the_canon_url() {
    let fx = Fixture::new();
    let canon_only = "[canon]\nformat = 1\nname = \"team\"\n";
    let dir = repo(&fx, "repo", Some(canon_only));
    let empty = repo(&fx, "empty", None);

    let refused = run_in(&fx, &dir, &["adopt", "STD-01", "--json"]);
    let started = run_in(
        &fx,
        &dir,
        &[
            "adopt",
            "STD-01",
            "--canon-url",
            "https://example.invalid/canon",
        ],
    );
    let created = run_in(
        &fx,
        &empty,
        &[
            "adopt",
            "STD-01",
            "--canon-url",
            "https://example.invalid/canon",
        ],
    );

    let error: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "adopt_not_declared");
    assert_eq!(started.status.code(), Some(0), "{}", text(&started.stderr));
    assert_eq!(
        config(&dir),
        format!(
            "{canon_only}\n[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n"
        )
    );
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    assert!(text(&created.stderr).contains("created canon.toml"));
}

#[test]
fn adopt_starts_no_table_with_a_url_sync_would_refuse() {
    let fx = Fixture::new();
    let adopt = |dir: &Path, url: &str| {
        let flag = format!("--canon-url={url}");
        run_in(&fx, dir, &["adopt", "STD-09", &flag, "--json"])
    };
    let invalid = ("canon_url_invalid", 2);
    for (index, (url, (code, exit))) in [
        ("https://user:canary@example.invalid/canon", invalid),
        ("https://canary@example.invalid/canon", invalid),
        ("git:canary@example.invalid:canon", invalid),
        ("ext::canary", invalid),
        ("-canary", invalid),
        // A pasted line break is refused earlier, as a declaration error.
        (
            "https://user:canary@example.invalid/canon\n",
            ("config_invalid", 1),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = repo(&fx, &format!("refused-{index}"), None);
        let out = adopt(&dir, url);
        assert_eq!(
            out.status.code(),
            Some(exit),
            "{url}: {}",
            text(&out.stderr)
        );
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{url}");
        assert!(!text(&out.stderr).contains("canary"), "{url} was printed");
        assert!(!dir.join("canon.toml").exists(), "{url} was written");
    }
    for (index, url) in [
        "git@example.invalid:canon.git",
        "ssh://git@example.invalid/canon",
        "../canon",
    ]
    .into_iter()
    .enumerate()
    {
        let dir = repo(&fx, &format!("accepted-{index}"), None);
        let out = adopt(&dir, url);
        assert_eq!(out.status.code(), Some(0), "{url}: {}", text(&out.stderr));
        assert!(config(&dir).contains(url), "{url}");
    }
    // A declared table keeps its own URL, so the flag's is not judged.
    let declared = repo(&fx, "declared", Some(DECLARED));
    let out = adopt(&declared, "ext::canary");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(!config(&declared).contains("canary"));
}

#[test]
fn no_command_prints_the_line_a_malformed_declaration_breaks_on() {
    let fx = Fixture::new();
    let url = "https://user:canary@example.invalid/canon";
    for (name, declared) in [
        (
            "unclosed",
            format!("[adopt]\ncanon = \"{url}\nstandards = []\n"),
        ),
        (
            "mistyped",
            format!("[adopt]\ncanon = [\"{url}\"]\nstandards = []\n"),
        ),
        (
            "misplaced",
            format!("[adopt]\nstandards = \"{url}\"\ncanon = \"x\"\n"),
        ),
    ] {
        let dir = repo(&fx, name, Some(&declared));
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["config", "user.name", "test"]);
        fx.git(&dir, &["config", "user.email", "test@example.invalid"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", "a declaration"]);
        for args in [
            &["lint", "."][..],
            &["adopt", "STD-09"],
            &["sync"],
            &["fetch"],
            &["check"],
            &["resolve"],
            &["due"],
            &["status", "."],
            &["gap", "--rule", "new", "--text", "x"],
            &["inbox", "list", "."],
        ] {
            for mode in [&["--json"][..], &[]] {
                let out = run_in(&fx, &dir, &[args, mode].concat());
                let shown = format!("{}{}", text(&out.stdout), text(&out.stderr));
                assert_ne!(out.status.code(), Some(0), "{name} {args:?}: {shown}");
                assert!(!shown.contains("canary"), "{name} {args:?}: {shown}");
                assert!(shown.contains("line 2, column"), "{name} {args:?}: {shown}");
            }
        }
    }
    // The host's own file, whose inbox command may hold a token.
    let dir = repo(&fx, "host", None);
    let host = fx.root().join("config.toml");
    std::fs::write(&host, "[inbox]\ncommand = \"canary\"\n").unwrap();
    std::fs::set_permissions(&host, std::fs::Permissions::from_mode(0o600)).unwrap();
    let out = run_in(&fx, &dir, &["inbox", "list", ".", "--json"]);
    let shown = text(&out.stderr);
    assert_ne!(out.status.code(), Some(0), "{shown}");
    assert!(!shown.contains("canary"), "{shown}");
    assert!(shown.contains("line 2, column"), "{shown}");
}

#[test]
fn adopt_refuses_a_duplicate_an_undeclared_or_a_malformed_id_writing_nothing() {
    let fx = Fixture::new();
    let dir = repo(&fx, "repo", Some(DECLARED));
    // A malformed id is a usage error (exit 2); the others are refusals.
    let cases: [(&[&str], &str, i32); 5] = [
        (&["STD-01"], "standard_duplicate", 1),
        (&["STD-07", "STD-07"], "standard_duplicate", 1),
        (&["--remove", "STD-07"], "standard_not_adopted", 1),
        (&["STD-7"], "standard_invalid", 2),
        (&["STD-05", "std-06"], "standard_invalid", 2),
    ];

    for (args, code, exit) in cases {
        let mut full = vec!["adopt", "--json"];
        full.extend_from_slice(args);
        let out = run_in(&fx, &dir, &full);

        assert_eq!(out.status.code(), Some(exit), "{args:?}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}");
        assert_eq!(config(&dir), DECLARED, "{args:?} wrote");
    }
}

#[test]
fn adopt_is_audited_in_the_data_directory() {
    let fx = Fixture::new();
    let dir = repo(&fx, "repo", Some(DECLARED));

    let out = run_in(&fx, &dir, &["adopt", "STD-05"]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["command"], "adopt");
    assert_eq!(line["status"], "success");
    assert!(
        !audit.contains("STD-05"),
        "the audit line carries no argument"
    );
}

#[test]
fn lint_validates_the_declaration_alone_and_beside_a_canon() {
    let fx = Fixture::new();
    let adopter = repo(
        &fx,
        "adopter",
        Some("[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n"),
    );
    let broken = DECLARED
        .replace("\"STD-02\",", "\"STD-2\",")
        .replace("\"STD-01 §R5\"", "\"STD-01 R5\"");
    let both = repo(&fx, "both", Some(&broken));
    std::fs::create_dir_all(both.join("docs/standards")).unwrap();

    let clean = run_in(&fx, &adopter, &["lint", "--json"]);
    let failed = run_in(&fx, &both, &["lint", "--json"]);

    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean.stderr));
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed.stderr));
    let report: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    let problems: Vec<(String, String)> = report["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            (
                problem["standard"].as_str().unwrap().to_owned(),
                problem["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        problems,
        [
            ("adopt".to_owned(), "standard_invalid".to_owned()),
            ("adopt".to_owned(), "gate_invalid".to_owned()),
        ]
    );
}
