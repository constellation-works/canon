//! Integration coverage for the documentation frontmatter script.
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

use support::CommandDeadline;

use std::fs;
use support::script::copy_script;

#[test]
fn design_templates_leave_last_validated_as_a_placeholder() {
    let root = support::script::repo_root();
    for relative_path in [
        "docs/design/_templates/references/glossary.md",
        "docs/design/_templates/specs/_mechanism.md",
    ] {
        let document = fs::read_to_string(root.join(relative_path)).unwrap();
        let frontmatter = document
            .strip_prefix("---\n")
            .and_then(|document| document.split_once("\n---\n"))
            .map(|(frontmatter, _)| frontmatter)
            .unwrap_or_else(|| panic!("{relative_path} must start with YAML frontmatter"));
        let last_validated = frontmatter
            .lines()
            .filter_map(|line| {
                line.split_once(':')
                    .and_then(|(key, value)| (key == "last_validated").then_some(value.trim()))
            })
            .collect::<Vec<_>>();

        assert_eq!(
            last_validated.as_slice(),
            ["YYYY-MM-DD"],
            "{relative_path} must not claim a validation date before a feature is checked"
        );
    }
}

#[test]
fn check_doc_frontmatter_exempts_agent_instruction_files_under_docs() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = copy_script("check-doc-frontmatter.py", root);

    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs/AGENTS.md"), "# Writing guide\n").unwrap();
    fs::write(root.join("docs/CLAUDE.md"), "@AGENTS.md\n").unwrap();

    let instructions_out = temp
        .command("python3")
        .arg(&script)
        .output_with_deadline()
        .unwrap();
    let instructions_stderr = String::from_utf8_lossy(&instructions_out.stderr);
    assert_eq!(
        instructions_out.status.code(),
        Some(0),
        "{instructions_stderr}"
    );
    assert!(
        String::from_utf8_lossy(&instructions_out.stdout).contains("ok (0 document(s))"),
        "{}",
        String::from_utf8_lossy(&instructions_out.stdout)
    );

    fs::write(root.join("docs/notes.md"), "# Notes\n").unwrap();
    let notes_out = temp
        .command("python3")
        .arg(&script)
        .output_with_deadline()
        .unwrap();
    let notes_stderr = String::from_utf8_lossy(&notes_out.stderr);
    assert_eq!(notes_out.status.code(), Some(1), "{notes_stderr}");
    assert!(
        notes_stderr.contains("docs/notes.md: no YAML frontmatter"),
        "{notes_stderr}"
    );
    assert!(!notes_stderr.contains("docs/AGENTS.md"), "{notes_stderr}");
    assert!(!notes_stderr.contains("docs/CLAUDE.md"), "{notes_stderr}");
}

#[test]
fn check_doc_frontmatter_refuses_invalid_yaml() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = copy_script("check-doc-frontmatter.py", root);

    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(
        root.join("docs/colon.md"),
        "---\ntype: guide\nsummary: How to run demo: its commands.\n\
         created_date: 2026-01-01\nupdated_date: 2026-01-01\n---\n\n# Guide\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/unclosed.md"),
        "---\ntype: guide\nsummary: \"unclosed quote\n\
         created_date: 2026-01-01\nupdated_date: 2026-01-01\n---\n\n# Unclosed\n",
    )
    .unwrap();

    // Run once with the default Python environment (PyYAML if installed) and
    // once with `yaml` blocked so the built-in stdlib parser is exercised too.
    let default_out = temp
        .command("python3")
        .arg(&script)
        .output_with_deadline()
        .unwrap();
    let default_stderr = String::from_utf8_lossy(&default_out.stderr);
    assert_eq!(default_out.status.code(), Some(1), "{default_stderr}");
    assert!(
        default_stderr.contains("docs/colon.md:") && default_stderr.contains("YAML"),
        "{default_stderr}"
    );
    assert!(
        default_stderr.contains("docs/unclosed.md:") && default_stderr.contains("YAML"),
        "{default_stderr}"
    );

    let fallback_out = temp.command("python3")
        .args([
            "-I",
            "-c",
            "import runpy, sys; sys.modules['yaml'] = None; runpy.run_path(sys.argv[1], run_name='__main__')",
        ])
        .arg(&script)
        .output_with_deadline()
        .unwrap();
    let fallback_stderr = String::from_utf8_lossy(&fallback_out.stderr);
    assert_eq!(fallback_out.status.code(), Some(1), "{fallback_stderr}");
    assert!(
        fallback_stderr.contains("docs/colon.md:") && fallback_stderr.contains("YAML"),
        "{fallback_stderr}"
    );
    assert!(
        fallback_stderr.contains("docs/unclosed.md:") && fallback_stderr.contains("YAML"),
        "{fallback_stderr}"
    );
}
