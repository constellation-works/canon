//! Integration coverage for the module-cycle script.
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
use support::write_executable;

#[test]
fn check_module_cycles_catches_grouped_imports_and_deep_sibling_cycles() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = copy_script("check-module-cycles.sh", root);

    let src = root.join("crates/demo/src");
    fs::create_dir_all(src.join("driver/sqlite")).unwrap();
    fs::write(
        src.join("lib.rs"),
        "//! Demo.\nmod alpha;\nmod beta;\nmod driver;\nmod gamma;\n",
    )
    .unwrap();
    // Grouped import cycle at top level.
    fs::write(src.join("alpha.rs"), "use crate::{beta, gamma};\n").unwrap();
    fs::write(src.join("beta.rs"), "use crate::alpha::Item;\n").unwrap();
    fs::write(src.join("gamma.rs"), "//! Leaf.\n").unwrap();
    // Third-level sibling cycle under driver/sqlite/.
    fs::write(src.join("driver/mod.rs"), "mod sqlite;\n").unwrap();
    fs::write(
        src.join("driver/sqlite/mod.rs"),
        "mod first;\nmod second;\n",
    )
    .unwrap();
    fs::write(
        src.join("driver/sqlite/first.rs"),
        "use super::second::Row;\n",
    )
    .unwrap();
    fs::write(
        src.join("driver/sqlite/second.rs"),
        "use crate::driver::sqlite::{first};\n",
    )
    .unwrap();
    // A semicolon inside an unclosed group ends that statement only.
    fs::write(src.join("left.rs"), "use crate::{right;\n").unwrap();
    fs::write(
        src.join("right.rs"),
        "use other::{gone;\nuse crate::{left};\nconst SAMPLE: &str = \"use a::{b;\";\n",
    )
    .unwrap();

    let out = temp.command(&script).output_with_deadline().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    for expected in [
        "demo: top-level modules: alpha -> beta -> alpha",
        "demo: top-level modules: left -> right -> left",
        "demo: modules of driver/sqlite/: first -> second -> first",
    ] {
        assert!(stderr.contains(expected), "{expected}: {stderr}");
    }
}

#[test]
fn check_module_cycles_sees_a_path_after_a_char_quote_literal() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = copy_script("check-module-cycles.sh", root);

    let src = root.join("crates/quote/src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("lib.rs"), "//! Quote.\nmod alpha;\nmod beta;\n").unwrap();
    // The only edge alpha -> beta follows a '"' char literal. The literal must not
    // open a string that hides the path up to the next double quote.
    fs::write(
        src.join("alpha.rs"),
        "const QUOTE: char = '\"';\npub type Hidden = crate::beta::Item;\nconst NAME: &str = \"alpha\";\n",
    )
    .unwrap();
    fs::write(src.join("beta.rs"), "use crate::alpha::Hidden;\n").unwrap();

    let out = temp.command(&script).output_with_deadline().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let expected = "quote: top-level modules: alpha -> beta -> alpha";
    assert!(stderr.contains(expected), "{expected}: {stderr}");
}

/// Cargo decides the crate list when there is a manifest, so its failure is not
/// a pass; without a manifest it is not run at all.
#[test]
fn check_module_cycles_reports_a_cargo_that_stalls_or_fails() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = copy_script("check-module-cycles.sh", root);
    fs::create_dir_all(root.join("crates/demo/src")).unwrap();
    fs::write(root.join("crates/demo/src/lib.rs"), "//! Demo.\n").unwrap();
    fs::create_dir_all(temp.bin()).unwrap();
    let cargo = temp.bin().join("cargo");

    write_executable(&cargo, "#!/bin/sh\nexec sleep 60\n");
    let run = || {
        let out = temp
            .command(&script)
            .env("CHECK_MODULE_CYCLES_CARGO_TIMEOUT", "1")
            .output_with_deadline()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, stderr) = run();
    assert_eq!(code, Some(0), "no manifest: {stderr}");

    fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
    for (body, expected) in [
        ("exec sleep 60", "did not finish within 1 seconds"),
        (
            "echo broken manifest >&2; exit 101",
            "cargo metadata exited 101: broken manifest",
        ),
        ("echo nonsense", "cargo metadata gave invalid JSON"),
    ] {
        write_executable(&cargo, format!("#!/bin/sh\n{body}\n"));
        let (code, stderr) = run();
        assert_eq!(code, Some(2), "{body}: {stderr}");
        assert!(
            stderr.contains("module-cycles: cannot run:") && stderr.contains(expected),
            "{expected}: {stderr}"
        );
    }
}
