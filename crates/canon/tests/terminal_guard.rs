//! Integration coverage for the terminal ownership script.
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
fn check_terminal_guard_catches_imported_stdout_and_stderr() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = copy_script("check-terminal-guard.sh", root);

    fs::create_dir_all(root.join("crates/canon/src")).unwrap();
    fs::write(
        root.join("crates/canon/src/cli.rs"),
        "use std::io::{Write, stdout};\nfn write_out() { let _ = stdout(); }\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon/src/error.rs"),
        "use std::io::{stderr as err_stream};\nfn write_err() { let _ = err_stream(); }\n",
    )
    .unwrap();

    // An unclosed group ends at its semicolon; a comment marker inside a string
    // hides nothing after it; a variable name is a breach inside a literal.
    for (name, source) in [
        (
            "semicolon.rs",
            "use other::{gone;\nuse std::io::{stdout};\n",
        ),
        (
            "marker.rs",
            "const URL: &str = \"https://x\"; use std::io::stderr;\n",
        ),
        ("variable.rs", "const NAME: &str = \"NO_COLOR\";\n"),
    ] {
        fs::write(root.join("crates/canon/src").join(name), source).unwrap();
    }
    // Sample code in strings and comments is neither an import nor a hang.
    fs::write(
        root.join("crates/canon/src/sample.rs"),
        "const A: &str = \"use std::io::{stdout; more\";\nconst B: &str = r#\"\nuse std::io::stderr;\n\"#;\n// use std::io::stdout; \"TERM\"\n",
    )
    .unwrap();

    let out = temp.command(&script).output_with_deadline().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    for expected in ["semicolon.rs:2:", "marker.rs:1:", "variable.rs:1:"] {
        assert!(stderr.contains(expected), "{expected}: {stderr}");
    }
    assert!(!stderr.contains("sample.rs"), "{stderr}");
    assert!(
        stderr.contains("crates/canon/src/cli.rs"),
        "expected cli.rs in {stderr}"
    );
    assert!(
        stderr.contains("crates/canon/src/error.rs"),
        "expected error.rs in {stderr}"
    );
}
