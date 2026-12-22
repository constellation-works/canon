//! Integration coverage for the documentation line-citation script.
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use std::fs;

use support::CommandDeadline;
use support::script::copy_script;

#[test]
fn check_doc_line_citations_allows_only_the_baselined_line_numbers() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    fs::create_dir_all(root.join("docs/standards")).unwrap();
    let script = copy_script("check-doc-line-citations.py", &root);
    fs::write(
        root.join("scripts/doc-line-citations.baseline"),
        "# comment\ndocs/guide.md\tcrates/x.rs:7\ndocs/guide.md\t:9–11\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/standards/rule.md"),
        "Vendored: `crates/x.rs:12`, `:40`.\n",
    )
    .unwrap();
    let baselined = "Old: `crates/x.rs:7`, `:9–11`.\n";

    // The document's text, then every finding it must produce.
    let cases: &[(&str, &[&str])] = &[
        (&format!("{baselined}New: `crates/x.rs#name`.\n"), &[]),
        (
            &format!("{baselined}New: crates/x.rs:12.\n"),
            &["docs/guide.md:2: new line citation crates/x.rs:12"],
        ),
        (
            &format!("{baselined}New: `:40`.\n"),
            &["docs/guide.md:2: new line citation :40"],
        ),
        (
            &format!("{baselined}Again: `crates/x.rs:7`.\n"),
            &["docs/guide.md:2: new line citation crates/x.rs:7"],
        ),
        (
            "Old: `crates/x.rs:8`, `:9–12`.\n",
            &[
                "docs/guide.md:1: new line citation crates/x.rs:8",
                "docs/guide.md:1: new line citation :9–12",
                "stale baseline entry, remove it: docs/guide.md crates/x.rs:7",
                "stale baseline entry, remove it: docs/guide.md :9–11",
            ],
        ),
        (
            "Old: `crates/x.rs#name`, `:9–11`.\n",
            &["stale baseline entry, remove it: docs/guide.md crates/x.rs:7"],
        ),
    ];
    for (text, findings) in cases {
        fs::write(root.join("docs/guide.md"), text).unwrap();
        let out = temp
            .command("python3")
            .arg(&script)
            .output_with_deadline()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let expected = i32::from(!findings.is_empty());
        assert_eq!(out.status.code(), Some(expected), "{text}: {stderr}");
        for finding in *findings {
            assert!(stderr.contains(finding), "{finding}: {stderr}");
        }
        let reported = stderr
            .lines()
            .filter(|line| line.contains("new line citation") || line.contains("stale baseline"))
            .count();
        assert_eq!(reported, findings.len(), "{text}: {stderr}");
    }
}
