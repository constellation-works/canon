//! `Script::run`'s combined stdout and stderr cap when stdout has no
//! trailing newline.
//!
//! STD-04 R23: the generated `check.sh` reprints a script's captured stdout
//! with `printf '%s\n'`, so no CLI input presents non-newline-terminated
//! stdout under the cap; `Script::run` is the boundary that captures and
//! trims both streams, and the only place the missing newline is observable.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture scripts; production code may not"
)]

use cw_testkit::TempRoot;
use std::ffi::OsString;

use crate::script::{OUTPUT_CAP, Ran, Script};

/// Run `check.sh` with `body` under a fresh root and return what it ran.
fn run(body: &str) -> Ran {
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir_all(root.join("vendored")).unwrap();
    std::fs::write(root.join("vendored").join("check.sh"), body).unwrap();
    let mut vars = Vec::new();
    for name in ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            vars.push((OsString::from(name), value));
        }
    }
    let (ran, _) = Script::new(root, vars)
        .run("vendored", |stderr: &str| stderr.to_owned())
        .unwrap();
    ran
}

/// A script printing `ones` `1` bytes without a newline on stdout, `e` and a
/// newline on stderr, then exiting 0.
fn ones_script(ones: usize) -> String {
    format!(
        "#!/bin/sh\nawk 'BEGIN {{ for (i = 0; i < {ones}; i++) printf \"1\" }}'\nprintf 'e\\n' >&2\nexit 0\n"
    )
}

#[test]
fn non_newline_stdout_keeps_its_last_byte_under_the_cap() {
    let ran = run("#!/bin/sh\nprintf 'alpha TAILZ'\nprintf 'stderr-note\\n' >&2\nexit 0\n");
    assert_eq!(ran.lines, ["alpha TAILZ", "stderr-note"]);
    assert_eq!(ran.stdout_lines(), ["alpha TAILZ"]);
    assert!(!ran.truncated);
}

#[test]
fn non_newline_stdout_keeps_its_last_byte_when_the_separator_exactly_fits() {
    // Captured bytes plus the join separator equal the cap exactly:
    // OUTPUT_CAP - 3 bytes of stdout and 2 bytes of stderr.
    let ran = run(&ones_script(OUTPUT_CAP - 3));
    assert_eq!(ran.lines.len(), 2);
    assert_eq!(ran.lines[0].len(), OUTPUT_CAP - 3);
    assert!(ran.lines[0].bytes().all(|byte| byte == b'1'));
    assert_eq!(ran.lines[1], "e");
    assert!(!ran.truncated);
}

#[test]
fn non_newline_stdout_loses_the_separator_byte_at_the_cap_and_is_marked_cut() {
    // Captured bytes alone equal the cap, so the separator does not fit:
    // OUTPUT_CAP - 2 bytes of stdout and 2 bytes of stderr. One stdout byte
    // is trimmed for the separator and the run is marked truncated.
    let ran = run(&ones_script(OUTPUT_CAP - 2));
    assert_eq!(ran.lines.len(), 2);
    assert_eq!(ran.lines[0].len(), OUTPUT_CAP - 3);
    assert!(ran.lines[0].bytes().all(|byte| byte == b'1'));
    assert_eq!(ran.lines[1], "e");
    assert!(ran.truncated);
}

#[test]
fn non_newline_stdout_past_the_cap_loses_the_separator_byte_and_is_marked_cut() {
    let ran = run(&ones_script(OUTPUT_CAP + 100_000));
    assert_eq!(ran.lines.len(), 2);
    assert_eq!(ran.lines[0].len(), OUTPUT_CAP - 3);
    assert!(ran.lines[0].bytes().all(|byte| byte == b'1'));
    assert_eq!(ran.lines[1], "e");
    assert!(ran.truncated);
}
