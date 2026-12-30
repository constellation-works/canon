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
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use support::CommandDeadline;
use support::script::copy_script;

const DOC_OLD: &str = "---\ntype: guide\nsummary: A guide.\ncreated_date: 2026-01-01\n\
                       updated_date: 2026-02-01\n---\n\n# Guide\n\nOld body.\n";

const DOC_OTHER: &str = "---\ntype: note\nsummary: An unrelated note.\ncreated_date: 2026-01-01\n\
                         updated_date: 2026-02-01\n---\n\n# Scratch\n\nCompletely unrelated \
                         scratch notes on another topic.\n";

const EMPTY_BLOB_OID: &str = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";

struct ReadOnlyDirGuard {
    saved: Vec<(PathBuf, fs::Permissions)>,
}

impl ReadOnlyDirGuard {
    fn lock(root: &Path) -> Self {
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        collect_paths(root, &mut dirs, &mut files);
        let mut saved = Vec::with_capacity(dirs.len() + files.len());
        for path in &files {
            let perms = fs::metadata(path).unwrap().permissions();
            saved.push((path.clone(), perms));
            fs::set_permissions(path, fs::Permissions::from_mode(0o444)).unwrap();
        }
        for path in dirs.iter().rev() {
            let perms = fs::metadata(path).unwrap().permissions();
            saved.push((path.clone(), perms));
            fs::set_permissions(path, fs::Permissions::from_mode(0o555)).unwrap();
        }
        Self { saved }
    }
}

impl Drop for ReadOnlyDirGuard {
    fn drop(&mut self) {
        // Restore directories before files so nested paths stay accessible.
        for (path, perms) in self.saved.iter().rev() {
            let _ = fs::set_permissions(path, perms.clone());
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FileSnapshot {
    rel: PathBuf,
    bytes: Vec<u8>,
    ino: u64,
    mtime: i64,
    mtime_nsec: i64,
}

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

    // Each of these once ended the run with a traceback, or passed.
    let rest = "created_date: 2026-01-01\nupdated_date: 2026-01-01\n---\n";
    for (name, field) in [
        ("sequence-key", "? [a, b]\n: c\n"),
        ("flow-key", "[a, b]: c\n"),
        ("hex", "title: \"\\xZZ\"\n"),
        ("signed-hex", "title: \"\\x+1\"\n"),
        ("unicode", "title: \"\\uZZZZ\"\n"),
        ("past-unicode", "title: \"\\UFFFFFFFF\"\n"),
    ] {
        fs::write(
            root.join(format!("docs/{name}.md")),
            format!("---\ntype: guide\nsummary: One.\n{field}{rest}"),
        )
        .unwrap();
    }
    fs::write(root.join("docs/latin.md"), b"---\ntype: \xe9\n---\n").unwrap();
    fs::write(
        root.join("docs/date.md"),
        "---\ntype: guide\nsummary: One.\ncreated_date: 2025-02-29\nupdated_date: 2025-02-30\n---\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/leap.md"),
        "---\ntype: guide\nsummary: One.\ncreated_date: 2024-02-29\nupdated_date: 2024-02-29\n---\n",
    )
    .unwrap();
    let assert_each_reported = |stderr: &str| {
        for name in [
            "sequence-key",
            "flow-key",
            "hex",
            "signed-hex",
            "unicode",
            "past-unicode",
        ] {
            let expected = format!("docs/{name}.md: invalid YAML frontmatter:");
            assert!(stderr.contains(&expected), "{expected}: {stderr}");
        }
        for expected in [
            "docs/latin.md: not UTF-8 text",
            "docs/date.md: `created_date` is not a calendar date: '2025-02-29' (STD-09 R29)",
            "docs/date.md: `updated_date` is not a calendar date: '2025-02-30' (STD-09 R29)",
        ] {
            assert!(stderr.contains(expected), "{expected}: {stderr}");
        }
        assert!(!stderr.contains("Traceback"), "{stderr}");
        assert!(!stderr.contains("docs/leap.md"), "{stderr}");
    };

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

    assert_each_reported(&default_stderr);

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
    assert_each_reported(&fallback_stderr);
}

fn git(temp: &cw_testkit::TempRoot, args: &[&str]) {
    git_in(temp, temp.path(), args);
}

fn git_in(temp: &cw_testkit::TempRoot, dir: &std::path::Path, args: &[&str]) {
    let out = temp
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output_with_deadline()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// A repository whose `agent-main` branch holds `docs/guide.md` and the
/// script, with the checkout on that commit.
fn base_repo() -> (cw_testkit::TempRoot, std::path::PathBuf) {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let script = base_repo_in(&temp, temp.path());
    (temp, script)
}

/// [`base_repo`]'s repository, made in `dir` (an existing directory under
/// `temp`) instead of the temp root itself; returns the script's path.
fn base_repo_in(temp: &cw_testkit::TempRoot, dir: &std::path::Path) -> std::path::PathBuf {
    let script = copy_script("check-doc-frontmatter.py", dir);
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/guide.md"), DOC_OLD).unwrap();
    git_in(temp, dir, &["init", "-q", "-b", "agent-main"]);
    git_in(temp, dir, &["add", "-A"]);
    git_in(temp, dir, &["commit", "-q", "-m", "base"]);
    script
}

fn run_check(temp: &cw_testkit::TempRoot, script: &std::path::Path) -> (i32, String, String) {
    let out = temp
        .command("python3")
        .arg(script)
        .output_with_deadline()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn decision_lines_are_required_only_for_new_or_changed_entries() {
    let (temp, script) = base_repo();
    let docs = temp.path().join("docs/design");
    let file = |slug: &str| docs.join(slug).join("4_decisions.md");
    let document = |slug: &str, body: &str| {
        format!(
            "---\ntitle: Decisions\nowner: team\nstatus: Accepted\nfeature: {slug}\n\
             doc_role: decisions\ntype: design\nsummary: Decision log.\ncreated_date: 2026-01-01\n\
             updated_date: 2026-02-01\n---\n\n# Decisions\n\n{body}\n"
        )
    };
    let legacy = "## Legacy\n\nOld text.";
    for slug in ["kit", "0-canon", "_templates", "fresh"] {
        fs::create_dir_all(docs.join(slug)).unwrap();
    }
    for slug in ["kit", "0-canon"] {
        fs::write(file(slug), document(slug, legacy)).unwrap();
    }
    git(&temp, &["add", "docs/design"]);
    git(&temp, &["commit", "-q", "-m", "legacy entries"]);
    let edit = |body: &str| document("kit", body).replace("2026-02-01", "2026-03-01");
    let valid = "## New\n\n**Principles:** CP-2 over CP-3\n\n- Cost: extra storage.";
    let tab_valid = "##\tTab valid\n\n**Principles:** CP-1\n\n- Cost: small.";
    let fence_comment =
        "## Fence comment\n\n```md\n<!--\n```\n\n**Principles:** CP-1\n\n- Cost: real.";
    let comment_fence =
        "## Comment fence\n\n<!--\n```md\n-->\n\n**Principles:** CP-1\n\n- Cost: real.";
    fs::write(file("_templates"), document("_templates", legacy)).unwrap();
    fs::write(
        file("kit"),
        edit(&format!(
            "{legacy}\n\n{valid}\n\n{tab_valid}\n\n## Task References\n"
        )),
    )
    .unwrap();
    fs::write(
        file("fresh"),
        document(
            "fresh",
            &format!(
                "{}\n\n<!--\n\n## Commented heading\n-->\n\n{fence_comment}\n\n\
                 {comment_fence}\n\n\
                 ## After blank\n\nSee <!-- above.\n\n**Principles:** CP-1\n- Cost: small.\n\n\
                 ## Before list\n\nUnmatched ` then <!--\n**Principles:** CP-2\n\
                 - Cost: visible.\n-->\n\n\
                 ## After break\n\nSee <!-- note\n***\n**Principles:** CP-1 -->\n\n\
                 - Cost: small.\n\n##\tTask References\n",
                valid
                    .replace("CP-3", "CP-3 <!-- note -->")
                    .replace("- Cost:", "**Cost:**")
            ),
        ),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");

    fs::write(
        file("0-canon"),
        document(
            "0-canon",
            &format!("{legacy}\n\n##\tTab after legacy\n\nNo fields."),
        )
        .replace("2026-02-01", "2026-03-01"),
    )
    .unwrap();
    fs::write(
        file("fresh"),
        document(
            "fresh",
            &format!(
                "## No principles\n\n- Cost: storage.\n\n{valid}\n\n\
                 ##\tTab after valid\n\nNo fields.\n\n\
                 ## Commented fields\n\n<!--\n**Principles:** CP-1\n- Cost: hidden.\n-->\n\n\
                 ## Inline comment fields\n\n<!-- **Principles:** CP-1 -->\n\
                 **Principles:** <!-- CP-2 -->\n<!-- - Cost: hidden. -->\n\n\
                 ## Literals\n\n**Principles:** CP-1\n\n- Cost: small.\n\n\
                 A Markdown comment starts with `<!--`.\n\n\
                 ## After literal\n\nA longer span can contain `` ` <!-- ``.\n\n\
                 ## After longer span\n\nUnmatched ` then <!-- **Principles:** CP-2 -->\n\n\
                 ## Closed inline\n\nUnmatched ` then <!--\n**Principles:** CP-2\n\
                 Cost: hidden.\n-->\n\n\
                 ## Indented continuation\n\nSee <!-- note\n    continued\n\
                 **Principles:** CP-1 -->\n\n- Cost: small.\n\n\
                 {valid}\n\nTo hide text, start with <!-- in the source.\n\n\
                 ## After prose\n\nNo fields.\n\n\
                 {valid} <!--\n## After cost\n\nNo fields. -->\n\n\
                 {valid}\n\nAn opener <!--\n```\n-->\n```\n\
                 ## After fence\n\nNo fields.\n\n\
                 ```foo```\n\n## After inline backtick span\n\nNo fields."
            ),
        ),
    )
    .unwrap();
    let changed = "## Legacy\n\n**Superseded by:** Later\n\nEdited.";
    let costless =
        "## No cost\n\n**Principles:** CP-1\n\n  ```md\n## Sample\n- Cost: example\n  ```";
    let costless_tilde =
        "## No tilde cost\n\n**Principles:** CP-1\n\n  ~~~md\n## Sample\n- Cost: example\n  ~~~";
    let malformed = "## Bad token\n\n**Principles:** CP-1x\n\n- Cost: extra work.";
    fs::write(
        file("kit"),
        edit(&format!(
            "{changed}\n\n{costless}\n\n{costless_tilde}\n\n{malformed}\n\n{valid}"
        )),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    for (slug, heading, field) in [
        ("0-canon", "Tab after legacy", "Principles:"),
        ("0-canon", "Tab after legacy", "Cost:"),
        ("fresh", "No principles", "Principles:"),
        ("fresh", "Tab after valid", "Principles:"),
        ("fresh", "Tab after valid", "Cost:"),
        ("fresh", "Commented fields", "Principles:"),
        ("fresh", "Commented fields", "Cost:"),
        ("fresh", "Inline comment fields", "Principles:"),
        ("fresh", "Inline comment fields", "Cost:"),
        ("fresh", "After literal", "Principles:"),
        ("fresh", "After literal", "Cost:"),
        ("fresh", "After longer span", "Principles:"),
        ("fresh", "After longer span", "Cost:"),
        ("fresh", "Closed inline", "Principles:"),
        ("fresh", "Closed inline", "Cost:"),
        ("fresh", "Indented continuation", "Principles:"),
        ("fresh", "After prose", "Principles:"),
        ("fresh", "After prose", "Cost:"),
        ("fresh", "After cost", "Principles:"),
        ("fresh", "After cost", "Cost:"),
        ("fresh", "After fence", "Principles:"),
        ("fresh", "After fence", "Cost:"),
        ("fresh", "After inline backtick span", "Principles:"),
        ("fresh", "After inline backtick span", "Cost:"),
        ("kit", "Legacy", "Principles:"),
        ("kit", "Legacy", "Cost:"),
        ("kit", "No cost", "Cost:"),
        ("kit", "No tilde cost", "Cost:"),
        ("kit", "Bad token", "Principles:"),
    ] {
        let entry = format!("docs/design/{slug}/4_decisions.md: ## {heading}:");
        assert!(
            stderr
                .lines()
                .any(|line| line.contains(&entry) && line.contains(field)),
            "{stderr}"
        );
    }
    assert_eq!(
        stderr
            .lines()
            .filter(|line| line.contains("4_decisions.md"))
            .count(),
        29,
        "{stderr}"
    );
}

#[test]
fn check_doc_frontmatter_requires_updated_date_with_a_content_edit() {
    let (temp, script) = base_repo();
    let guide = temp.path().join("docs/guide.md");

    // Unstaged body edit, date unchanged.
    fs::write(&guide, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/guide.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );

    // Still rejected once committed on a branch off agent-main.
    git(&temp, &["checkout", "-q", "-b", "topic"]);
    git(&temp, &["commit", "-q", "-am", "edit"]);
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("updated_date unchanged"), "{stderr}");

    // An earlier date is not a bump.
    fs::write(
        &guide,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-01-15"),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("precedes the base value"), "{stderr}");

    // A later date passes.
    fs::write(
        &guide,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-03-01"),
    )
    .unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("ok (1 document(s))"), "{stdout}");
    assert!(!stdout.contains("skip"), "{stdout}");
}

/// A body edit keeps a date within a day of UTC today (STD-09@9 §R29's
/// same-day rule, with the recorded STD-06@8 §R4 and time-zone deviations in
/// `docs/design/kit/4_decisions.md`), a future date never passes, and only a
/// frontmatter-only change moves one back.
#[test]
fn check_doc_frontmatter_accepts_a_same_day_edit_and_refuses_a_future_date() {
    let (temp, script) = base_repo();
    let guide = temp.path().join("docs/guide.md");
    let on = |today: &str| {
        run_check_os_env(
            &temp,
            &script,
            &[(OsStr::new("CHECK_DOC_FRONTMATTER_TODAY"), OsStr::new(today))],
        )
    };
    let edited = |date: &str| {
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("updated_date: 2026-02-01", &format!("updated_date: {date}"))
    };
    // The base's 2026-02-01, unchanged under a body edit: (today, passes, breach).
    for (today, ok, breach) in [
        ("2026-02-01", true, ""),
        ("2026-02-02", true, ""),
        ("2026-01-31", true, ""),
        ("2026-02-03", false, "updated_date unchanged"),
        ("2026-01-30", false, "updated_date unchanged"),
    ] {
        fs::write(&guide, edited("2026-02-01")).unwrap();
        let (code, _, stderr) = on(today);
        assert_eq!(code == 0, ok, "today {today}: {stderr}");
        assert!(stderr.contains(breach), "today {today}: {stderr}");
    }
    // A date after tomorrow fails in an edit and on its own.
    fs::write(&guide, edited("2026-02-05")).unwrap();
    let (code, _, stderr) = on("2026-02-03");
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("`updated_date` 2026-02-05 is after today, 2026-02-03 UTC (STD-09 R29)"),
        "{stderr}"
    );
    let (code, _, stderr) = on("2026-02-04");
    assert_eq!(code, 0, "tomorrow is within the slack: {stderr}");

    // A base dated in the future: a frontmatter-only correction back to a real
    // date passes; a body edit may still not move the date back.
    fs::write(&guide, DOC_OLD.replace("2026-02-01", "2026-03-01")).unwrap();
    git(&temp, &["commit", "-q", "-am", "future"]);
    fs::write(&guide, DOC_OLD.replace("2026-02-01", "2026-02-10")).unwrap();
    let (code, _, stderr) = on("2026-02-10");
    assert_eq!(code, 0, "{stderr}");
    fs::write(
        &guide,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-02-10"),
    )
    .unwrap();
    let (code, _, stderr) = on("2026-02-10");
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("precedes the base value 2026-03-01"),
        "{stderr}"
    );
    let (code, _, stderr) = on("2026-02-10x");
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("CHECK_DOC_FRONTMATTER_TODAY must be YYYY-MM-DD"),
        "{stderr}"
    );
}

#[test]
fn check_doc_frontmatter_ignores_edits_that_leave_the_body_alone() {
    let (temp, script) = base_repo();
    let guide = temp.path().join("docs/guide.md");

    // A frontmatter-only change keeps the body equal to the base's.
    fs::write(
        &guide,
        DOC_OLD.replace("summary: A guide.", "summary: A better guide."),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");

    // A document new against the base has nothing to compare with.
    fs::write(&guide, DOC_OLD).unwrap();
    fs::write(temp.path().join("docs/fresh.md"), DOC_OLD).unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("ok (2 document(s))"), "{stdout}");

    // Untouched documents pass.
    fs::remove_file(temp.path().join("docs/fresh.md")).unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");
}

#[test]
fn check_doc_frontmatter_follows_a_renamed_document_to_its_base() {
    let (temp, script) = base_repo();
    git(&temp, &["checkout", "-q", "-b", "topic"]);
    let renamed = temp.path().join("docs/renamed.md");

    // A rename with the body edited and the date unchanged is a content edit.
    git(&temp, &["mv", "docs/guide.md", "docs/renamed.md"]);
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );

    // The same holds once it is committed, and for an unstaged rename.
    git(&temp, &["commit", "-q", "-am", "rename and edit"]);
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited"),
        "{stderr}"
    );
    git(&temp, &["reset", "-q", "--hard", "agent-main"]);
    fs::rename(temp.path().join("docs/guide.md"), &renamed).unwrap();
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited"),
        "{stderr}"
    );

    // A bumped date passes.
    fs::write(
        &renamed,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-03-01"),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");

    // A rename that leaves the body alone passes, as does a new document.
    fs::write(&renamed, DOC_OLD).unwrap();
    fs::write(temp.path().join("docs/fresh.md"), DOC_OLD).unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
}

#[test]
fn check_doc_frontmatter_compares_tracked_edits_beside_an_ignored_document() {
    let (temp, script) = base_repo();
    // A valid document that Git's ignore rules cover; it is untracked.
    fs::write(temp.path().join(".gitignore"), "docs/scratch.md\n").unwrap();
    git(&temp, &["add", ".gitignore"]);
    git(&temp, &["commit", "-q", "-m", "ignore scratch notes"]);
    fs::write(temp.path().join("docs/scratch.md"), DOC_OLD).unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("ok (2 document(s))"), "{stdout}");

    // The ignored document does not hide an edited tracked one with an unchanged date.
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/guide.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    assert!(!stderr.contains("git failed"), "{stderr}");
}

#[test]
fn check_doc_frontmatter_skips_the_content_check_without_a_base_ref() {
    // No git repository at all.
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let script = copy_script("check-doc-frontmatter.py", temp.path());
    fs::create_dir_all(temp.path().join("docs")).unwrap();
    fs::write(temp.path().join("docs/guide.md"), DOC_OLD).unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout.matches("skip").count(), 1, "{stdout}");

    // A repository with neither origin/agent-main nor agent-main.
    git(&temp, &["init", "-q", "-b", "trunk"]);
    git(&temp, &["add", "-A"]);
    git(&temp, &["commit", "-q", "-m", "base"]);
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout.matches("skip").count(), 1, "{stdout}");
}

#[test]
fn check_doc_frontmatter_ignores_git_trace_and_unrelated_broken_refs() {
    let (temp, script) = base_repo();
    let plain = run_check(&temp, &script);
    assert_eq!(plain.0, 0, "{}", plain.2);
    let traced = temp
        .command("python3")
        .arg(&script)
        .env("GIT_TRACE", "1")
        .output_with_deadline()
        .unwrap();
    assert_eq!(
        traced.status.code(),
        Some(plain.0),
        "{}",
        String::from_utf8_lossy(&traced.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&traced.stdout), plain.1);

    let descendant = temp
        .path()
        .join(".git/refs/remotes/origin/agent-main/topic");
    fs::create_dir_all(descendant.parent().unwrap()).unwrap();
    fs::write(descendant, "not an object id\n").unwrap();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("updated_date unchanged"), "{stderr}");
}

#[test]
fn check_doc_frontmatter_fails_when_base_ref_is_malformed_or_points_to_a_missing_object() {
    for relative_ref in ["heads/agent-main", "remotes/origin/agent-main"] {
        let (temp, script) = base_repo();
        fs::write(
            temp.path().join("docs/guide.md"),
            DOC_OLD.replace("Old body.", "New body."),
        )
        .unwrap();
        let ref_path = temp.path().join(".git/refs").join(relative_ref);
        fs::create_dir_all(ref_path.parent().unwrap()).unwrap();
        for contents in [
            "not an object id\n".to_owned(),
            format!("{}\n", "a".repeat(40)),
            format!("{}\n", "0".repeat(40)),
        ] {
            fs::write(&ref_path, contents).unwrap();
            let (code, stdout, stderr) = run_check(&temp, &script);
            assert_eq!(code, 1, "{stdout}{stderr}");
            assert!(
                stderr.contains("content-edit check: git failed")
                    && (stderr.contains("symbolic-ref")
                        || stderr.contains("show-ref --verify")
                        || stderr.contains("rev-parse --verify")),
                "{stderr}"
            );
            assert!(
                !stdout.contains("skip") && !stdout.contains("ok ("),
                "{stdout}"
            );
        }
    }
}

#[test]
fn check_doc_frontmatter_rejects_dangling_comparison_refs() {
    for relative_ref in ["remotes/origin/agent-main", "heads/agent-main"] {
        let (temp, script) = base_repo();
        git(&temp, &["checkout", "-q", "-b", "topic"]);
        fs::write(
            temp.path().join("docs/guide.md"),
            DOC_OLD.replace("Old body.", "New body."),
        )
        .unwrap();
        git(&temp, &["commit", "-q", "-am", "edit"]);
        // A healthy local fallback at HEAD would conceal the committed edit.
        if relative_ref.starts_with("remotes/") {
            git(&temp, &["branch", "-f", "agent-main", "HEAD"]);
        }
        let ref_path = temp.path().join(".git/refs").join(relative_ref);
        fs::create_dir_all(ref_path.parent().unwrap()).unwrap();
        fs::write(ref_path, "ref: refs/heads/does-not-exist\n").unwrap();
        let (code, stdout, stderr) = run_check(&temp, &script);
        assert_eq!(code, 1, "{relative_ref}: {stdout}{stderr}");
        assert!(
            stderr.contains("content-edit check: git failed")
                && stderr.contains("rev-parse --verify"),
            "{stderr}"
        );
        assert!(
            !stdout.contains("skip") && !stdout.contains("ok ("),
            "{stdout}"
        );
    }
}

/// The fixture's `PATH` with a `git` wrapper first. The wrapper runs `action`
/// (shell) when `subcommand` is among its arguments and is the real git
/// otherwise. The returned root owns the wrapper and must outlive the run.
fn git_that(
    temp: &cw_testkit::TempRoot,
    subcommand: &str,
    action: &str,
) -> (cw_testkit::TempRoot, std::ffi::OsString) {
    let inherited = temp
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap();
    let real = std::env::split_paths(&inherited)
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .unwrap();
    let wrapper = cw_testkit::TempRoot::new("CANON").unwrap();
    let bin = wrapper.path().join("git");
    support::write_executable(
        &bin,
        format!(
            "#!/bin/sh\nfor a; do\n  if [ \"$a\" = {subcommand} ]; then {action}; fi\ndone\nexec {real:?} \"$@\"\n"
        ),
    );
    let mut path = wrapper.path().as_os_str().to_owned();
    path.push(":");
    path.push(inherited);
    (wrapper, path)
}

/// Run the check with a wrapped `PATH` and extra environment.
fn run_check_with(
    temp: &cw_testkit::TempRoot,
    script: &std::path::Path,
    path: &std::ffi::OsStr,
    env: &[(&str, &str)],
) -> (i32, String, String) {
    let out = temp
        .command("python3")
        .arg(script)
        .env("PATH", path)
        .envs(env.iter().copied())
        .output_with_deadline()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn check_doc_frontmatter_fails_when_git_cannot_read_the_base_document() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (_wrapper, path) = git_that(&temp, "show", "echo 'fatal: bad object' >&2; exit 128");
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &[]);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("docs/guide.md: git cannot read the base version")
            && stderr.contains("exited 128")
            && stderr.contains("fatal: bad object"),
        "{stderr}"
    );
    assert!(!stdout.contains("ok ("), "{stdout}");
}

#[test]
fn check_doc_frontmatter_fails_when_git_cannot_compare_renames() {
    let (temp, script) = base_repo();
    let (_wrapper, path) = git_that(&temp, "diff", "echo 'fatal: broken' >&2; exit 128");
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &[]);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("content-edit check: git failed") && stderr.contains("exited 128"),
        "{stderr}"
    );
}

#[test]
fn check_doc_frontmatter_fails_when_git_cannot_stage_the_scratch_index() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (_wrapper, path) = git_that(
        &temp,
        "add",
        "printf 'fatal: index broken\\nhint: first hint\\nhint: second hint\\n' >&2; exit 128",
    );
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &[]);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("content-edit check: git failed")
            && stderr.contains("exited 128")
            && stderr.contains("fatal: index broken\\nhint: first hint\\nhint: second hint"),
        "{stderr}"
    );
    assert_eq!(
        stderr
            .matches("doc-frontmatter: content-edit check: git failed")
            .count(),
        1,
        "{stderr}"
    );
    assert!(stderr.contains("doc-frontmatter: 1 breach(es)"), "{stderr}");
    assert!(
        !stderr.lines().any(|line| line.starts_with("hint:")),
        "{stderr}"
    );
    assert!(!stdout.contains("ok ("), "{stdout}");
}

#[test]
fn check_doc_frontmatter_fails_when_git_cannot_resolve_the_base() {
    let (temp, script) = base_repo();
    let (_wrapper, path) = git_that(&temp, "merge-base", "echo 'fatal: broken' >&2; exit 128");
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &[]);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(stderr.contains("exited 128"), "{stderr}");
    assert!(!stdout.contains("ok ("), "{stdout}");
}

#[test]
fn check_doc_frontmatter_fails_when_git_times_out() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (_wrapper, path) = git_that(&temp, "show", "exec sleep 30");
    let env = [("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT", "1")];
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &env);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("docs/guide.md: git cannot read the base version")
            && stderr.contains("did not finish within 1 seconds"),
        "{stderr}"
    );
    assert!(!stdout.contains("ok ("), "{stdout}");
}

#[test]
fn check_doc_frontmatter_refuses_a_timeout_the_deadline_cannot_hold_before_git() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    // A stub Git that leaves a marker on its first call: the refusal must come
    // at load, before any Git process starts.
    let marker = temp.path().join("git-started");
    let (_wrapper, path) = git_that(&temp, "rev-parse", &format!("touch '{}'", marker.display()));
    // One more than the largest double, so `time.monotonic() + timeout` cannot be computed.
    let timeout = format!("1{}", "0".repeat(309));
    let env = [("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT", timeout.as_str())];
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &env);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT") && !stderr.contains("Traceback"),
        "{stderr}"
    );
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        !marker.exists(),
        "Git started before the timeout was refused"
    );
}

#[test]
fn check_doc_frontmatter_accepts_a_large_timeout_the_deadline_can_hold() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("updated_date: 2026-02-01", "updated_date: 2026-03-01"),
    )
    .unwrap();
    // One tenth of the refused value: a double, so the deadline arithmetic holds it.
    let timeout = format!("1{}", "0".repeat(308));
    let out = temp
        .command("python3")
        .arg(&script)
        .env("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT", &timeout)
        .output_with_deadline()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("ok (1 document(s))"), "{stdout}");
}

#[test]
fn check_doc_frontmatter_fails_closed_when_git_stdout_passes_the_limit() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    // A prefix of the real blob, with the dates a comparison would pass on, so
    // using the partial output would hide the breach.
    let action = "printf -- '---\\ntype: guide\\nsummary: A guide.\\ncreated_date: 2026-01-01\\n\
                  updated_date: 2026-01-01\\n---\\n\\nOld body.\\n'; \\
                  head -c 20000 /dev/zero | tr '\\0' x; exit 0";
    let (_wrapper, path) = git_that(&temp, "show", action);
    let env = [("CHECK_DOC_FRONTMATTER_GIT_OUTPUT_LIMIT", "4096")];
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &env);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("docs/guide.md: git cannot read the base version")
            && stderr.contains("more than 4096 bytes to stdout"),
        "{stderr}"
    );
    assert!(!stdout.contains("ok ("), "{stdout}");
}

#[test]
fn check_doc_frontmatter_bounds_git_stderr_and_stops_the_group() {
    let (temp, script) = base_repo();
    let helper = temp.path().join("helper.py");
    fs::write(
        &helper,
        "import signal, sys, time\n\
         signal.signal(signal.SIGTERM, signal.SIG_IGN)\n\
         with open(sys.argv[1], 'ab', buffering=0) as beats:\n    \
             for _ in range(1200):\n        beats.write(b'.')\n        time.sleep(0.05)\n",
    )
    .unwrap();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    // Linux needs one sweep. Darwin sweeps again for a child that was being forked,
    // and a refusal of that second sweep must not mask the limit error below.
    // Only a sweep killpg accepts is counted as a real sweep, so a Darwin
    // refusal that bounded_run retries is not mistaken for one.
    let recorder = r#"
import os, runpy, signal, sys
killpg = os.killpg
swept = set()
def record(pid, sig):
    if sig == signal.SIGKILL:
        assert sys.platform == 'darwin' or pid not in swept, 'duplicate Git group sweep'
        result = killpg(pid, sig)
        swept.add(pid)
        return result
    return killpg(pid, sig)
os.killpg = record
runpy.run_path(sys.argv[1], run_name='__main__')
"#;
    // The helper runs in the group and is started either after Git's stderr
    // passes the limit, or before it and already beating.
    for helper_first in [false, true] {
        let beats = temp.path().join(format!("helper-beats-{helper_first}"));
        let start = format!("python3 {helper:?} {beats:?} </dev/null >/dev/null 2>&1");
        let flood = "head -c 200000 /dev/zero | tr '\\0' e >&2";
        let action = if helper_first {
            format!("{start} & while [ ! -s {beats:?} ]; do sleep 0.01; done; {flood}; wait")
        } else {
            format!("{flood}; {start}")
        };
        let (_wrapper, path) = git_that(&temp, "show", &action);
        let out = temp
            .command("python3")
            .args(["-c", recorder])
            .arg(&script)
            .env("PATH", &path)
            .output_with_deadline()
            .unwrap();
        let code = out.status.code().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(code, 1, "{stdout}{stderr}");
        assert!(
            stderr.contains("docs/guide.md: git cannot read the base version")
                && stderr.contains("more than 8192 bytes to stderr")
                && stderr.contains("(truncated)"),
            "{stderr}"
        );
        assert!(
            stderr.len() < 20_000,
            "diagnostic must stay bounded: {} bytes",
            stderr.len()
        );
        let beats = || fs::read(&beats).map_or(0, |bytes| bytes.len());
        let at_return = beats();
        if helper_first {
            // The helper was beating, so it had already set SIGTERM to be ignored.
            assert!(at_return > 0, "the helper must beat before the flood");
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        // Helper first: fails if the group was only TERMed or not stopped.
        // Flood first: fails only if a helper is beating after the return. The
        // group can be signalled before the helper starts or ignores SIGTERM, so
        // this case does not tell SIGTERM from SIGKILL. It is the order that can
        // catch a child forked during the kill on Darwin.
        assert_eq!(
            beats(),
            at_return,
            "helper outlived its group (helper first: {helper_first})"
        );
    }
}

#[test]
fn check_doc_frontmatter_stops_git_helpers_on_timeout() {
    let (temp, script) = base_repo();
    let helper = temp.path().join("helper.py");
    let marker = temp.path().join("helper-exit");
    fs::write(
        &helper,
        "import pathlib, signal, sys\n\
         marker = pathlib.Path(sys.argv[1])\n\
         def finish(signum, frame):\n    marker.write_text(str(signum))\n    sys.exit(0)\n\
         signal.signal(signal.SIGTERM, finish)\n\
         signal.signal(signal.SIGALRM, finish)\n\
         signal.alarm(5)\n\
         signal.pause()\n",
    )
    .unwrap();
    let action = format!("python3 {helper:?} {marker:?} </dev/null >/dev/null 2>&1");
    let (_wrapper, path) = git_that(&temp, "show", &action);
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (code, stdout, stderr) = run_check_with(
        &temp,
        &script,
        &path,
        &[("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT", "1")],
    );
    // The helper's alarm bounds even the failing baseline and records why it exited.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while !marker.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let signal = fs::read_to_string(&marker).expect("helper must exit within its alarm");
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("did not finish within 1 seconds"),
        "{stderr}"
    );
    assert_eq!(signal, "15", "helper must receive SIGTERM at timeout");
}

#[test]
fn check_doc_frontmatter_timeout_does_not_wait_for_detached_writers() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let script = base_repo_in(&temp, temp.path());
    detached_writers_do_not_delay_the_timeout(&temp, temp.path(), &script);
}

/// Linux's `sockaddr_un.sun_path` field holds 108 bytes, of which Python's
/// pathname `AF_UNIX` API leaves 107 usable bytes, so the handoff must not
/// depend on the length of the fixture's absolute path.
#[test]
fn check_doc_frontmatter_timeout_does_not_wait_for_detached_writers_under_a_long_root() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let long = temp.path().join("a".repeat(60)).join("b".repeat(60));
    fs::create_dir_all(&long).unwrap();
    assert!(long.as_os_str().len() > 108, "{long:?}");
    let script = base_repo_in(&temp, &long);
    detached_writers_do_not_delay_the_timeout(&temp, &long, &script);
}

/// Run the checker in the repository at `dir` (under `temp`) with each stream
/// in turn retained by a process outside the git leader's group.
fn detached_writers_do_not_delay_the_timeout(
    temp: &cw_testkit::TempRoot,
    dir: &std::path::Path,
    script: &std::path::Path,
) {
    fs::write(
        dir.join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    // The test owns the process that retains the stream, so no cleanup depends
    // on a bare PID. The holder is a child of this test: `ChildGuard` kills and
    // reaps it on every path, and its alarm bounds even a guard that never runs.
    let holder_script = dir.join("retained-holder.py");
    fs::write(
        &holder_script,
        r#"import array, signal, socket, sys
signal.alarm(8)  # Bounds the old, broken implementation too.
server = socket.socket(socket.AF_UNIX)
server.bind(sys.argv[1])
server.listen(1)
conn, _ = server.accept()
_, ancillary, _, _ = conn.recvmsg(1, socket.CMSG_SPACE(array.array('i').itemsize))
held = [
    fd
    for level, kind, data in ancillary
    if level == socket.SOL_SOCKET and kind == socket.SCM_RIGHTS
    for fd in array.array('i', data[: len(data) - len(data) % array.array('i').itemsize])
]
assert len(held) == 1, held
# The stream is held only from here on: say so, then release the leader.
print('held', flush=True)
conn.sendall(b'k')
signal.pause()
"#,
    )
    .unwrap();
    // The git leader hands the holder the stream under test, then waits until
    // the holder reports it holds it, so the checker's timeout always starts
    // with the stream retained outside the leader's group.
    let helper = dir.join("retained-writer.py");
    fs::write(
        &helper,
        r#"import array, signal, socket, sys, time
path, stream = sys.argv[1], sys.argv[2]
signal.alarm(8)
sock = socket.socket(socket.AF_UNIX)
deadline = time.monotonic() + 5
while True:
    try:
        sock.connect(path)
        break
    except (FileNotFoundError, ConnectionRefusedError):
        if time.monotonic() > deadline:
            raise
        time.sleep(0.01)
fd = 1 if stream == 'stdout' else 2
sock.sendmsg([b'f'], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array('i', [fd]))])
sock.recv(1)
signal.pause()
"#,
    )
    .unwrap();
    let recorder = r#"
import os, runpy, subprocess, sys
real_popen = subprocess.Popen
children = []
def spawn(*args, **kwargs):
    child = real_popen(*args, **kwargs)
    children.append(child)
    return child
subprocess.Popen = spawn
try:
    runpy.run_path(sys.argv[1], run_name='__main__')
finally:
    leader = next(child for child in children if 'show' in child.args)
    assert leader.returncode is not None, 'leader was not reaped'
    try:
        os.waitpid(leader.pid, os.WNOHANG)
    except ChildProcessError:
        pass
    else:
        raise AssertionError('leader remains waitable')
"#;
    for stream in ["stdout", "stderr"] {
        // Relative to the working directory every process below shares, so the
        // name stays within the socket path limit however long `dir` is.
        let socket = format!("hold-{stream}.sock");
        let mut holder = temp
            .command("python3")
            .current_dir(dir)
            .arg(&holder_script)
            .arg(&socket)
            .spawn_guarded()
            .unwrap();
        let action = format!("exec python3 {helper:?} {socket:?} {stream}");
        let (_wrapper, path) = git_that(temp, "show", &action);
        let started = std::time::Instant::now();
        let out = temp
            .command("python3")
            .current_dir(dir)
            .args(["-c", recorder])
            .arg(script)
            .env("PATH", &path)
            .env("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT", "1")
            .output_with_deadline()
            .unwrap();
        let elapsed = started.elapsed();
        // The holder printed this only after it received the stream, and it must
        // still hold it now that the checker has returned.
        assert_eq!(
            holder.read_line(),
            "held\n",
            "{stream}: stream not handed over"
        );
        assert!(
            holder.child().try_wait().unwrap().is_none(),
            "{stream}: the holder exited before the checker returned"
        );
        // Kill and reap the owned holder before judging the checker.
        drop(holder);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains("did not finish within 1 seconds"),
            "{stderr}"
        );
        assert!(!stderr.contains("leader was not reaped"), "{stderr}");
        assert!(!stderr.contains("leader remains waitable"), "{stderr}");
        assert!(
            elapsed < std::time::Duration::from_secs(6),
            "{stream}: {elapsed:?}"
        );
    }
}

#[test]
fn check_doc_frontmatter_treats_an_absent_base_path_as_a_new_document() {
    let (temp, script) = base_repo();
    fs::remove_file(temp.path().join("docs/guide.md")).unwrap();
    let fresh = "---\ntype: note\nsummary: Something unrelated.\ncreated_date: 2026-03-01\n\
                 updated_date: 2026-03-01\n---\n\n# Fresh\n\nEntirely different text here.\n\
                 More lines so no similarity with the base document remains.\n";
    fs::write(temp.path().join("docs/fresh.md"), fresh).unwrap();
    // `show` is never reached for a path the base tree lacks.
    let (_wrapper, path) = git_that(&temp, "show", "echo 'fatal: bad' >&2; exit 128");
    let (code, stdout, stderr) = run_check_with(&temp, &script, &path, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("ok (1 document(s))"), "{stdout}");
}

#[test]
fn check_doc_frontmatter_sweeps_git_before_reaping_on_success_and_failure() {
    let (temp, script) = base_repo();
    let recorder = r#"
import ctypes, errno, os, runpy, signal, subprocess, sys
scenario = sys.argv[2] if len(sys.argv) > 2 else 'normal'
real_killpg = os.killpg
real_popen = subprocess.Popen
merge_base = {}
setup_sweeps = []
sweeps = []
waits = []
def spawn(*args, **kwargs):
    process = real_popen(*args, **kwargs)
    if args[0][0] == 'git' and args[0][3] == 'merge-base':
        merge_base[process.pid] = process
        real_wait = process.wait
        def wait(*wait_args, **wait_kwargs):
            waits.append(process.pid)
            return real_wait(*wait_args, **wait_kwargs)
        process.wait = wait
    return process
subprocess.Popen = spawn
if scenario == 'refused':
    real_run = subprocess.run
    def process_table(args, **kwargs):
        if not merge_base:
            return real_run(args, **kwargs)
        pid = next(iter(merge_base))
        # Keep Darwin's zombie-only exception from swallowing the injected refusal.
        return subprocess.CompletedProcess(args, 0, f'{pid} {pid} Z\n{pid + 1} {pid} S\n', '')
    subprocess.run = process_table
def record(pid, sig):
    if pid in merge_base:
        assert pid not in waits, 'signal after reaping'
    if pid in merge_base and sig == signal.SIGKILL:
        # WNOWAIT observes the kernel's child state without reaping it.
        if hasattr(os, 'waitid'):
            assert os.waitid(os.P_PID, pid, os.WEXITED | os.WNOHANG | os.WNOWAIT), 'leader not exited'
        else:
            assert sys.platform == 'darwin'
            info = (ctypes.c_long * 32)()
            waitid = ctypes.CDLL(None, use_errno=True).waitid
            assert waitid(1, pid, ctypes.byref(info), 0x04 | 0x01 | 0x20) == 0, 'leader already reaped'
            assert ctypes.cast(info, ctypes.POINTER(ctypes.c_int))[3] == pid, 'leader not exited'
        sweeps.append(pid)
        if scenario == 'refused':
            raise PermissionError(errno.EPERM, 'synthetic final sweep denial')
    elif pid not in merge_base and sig == signal.SIGKILL:
        setup_sweeps.append(pid)
    return real_killpg(pid, sig)
os.killpg = record
try:
    runpy.run_path(sys.argv[1], run_name='__main__')
finally:
    assert setup_sweeps, 'expected setup sweeps'
    assert len(merge_base) == 1 and sweeps == list(merge_base), 'missing merge-base sweep despite setup sweeps'
    if scenario == 'refused':
        pid, process = next(iter(merge_base.items()))
        assert waits == [pid], f'leader was not waited after the refused sweep: {waits}'
        assert process.returncode is not None, 'leader was not reaped before the cleanup error escaped'
        try:
            os.waitpid(pid, os.WNOHANG)
        except ChildProcessError:
            pass
        else:
            raise AssertionError('leader remains waitable after the cleanup error escaped')
"#;
    // The sweep lives in the runner package the checker imports.
    let runner = temp.path().join("scripts/bounded_run/__init__.py");
    let original = fs::read_to_string(&runner).unwrap();
    let sweep = concat!(
        "                    _kill_git_group(process)\n",
        "                except OSError:"
    );
    assert_eq!(original.matches(sweep).count(), 1);
    let mutant = original.replace(
        sweep,
        "                    if not (len(argv) > 3 and argv[0] == 'git' and argv[1] == '-C' and argv[3] == 'merge-base'):\n                        _kill_git_group(process)\n                except OSError:",
    );
    for (action, expected, scenario) in [
        (":", 0, "normal"),
        ("echo 'fatal: broken' >&2; exit 128", 1, "normal"),
        (":", 1, "refused"),
    ] {
        let (_wrapper, path) = git_that(&temp, "merge-base", action);
        let mutations = if scenario == "refused" {
            vec![false]
        } else {
            vec![false, true]
        };
        for mutated in mutations {
            fs::write(&runner, if mutated { &mutant } else { &original }).unwrap();
            let out = temp
                .command("python3")
                .args(["-c", recorder])
                .arg(&script)
                .arg(scenario)
                .env("PATH", &path)
                .output_with_deadline()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            if mutated {
                assert_eq!(out.status.code(), Some(1), "{stdout}{stderr}");
                assert!(
                    stderr.contains("missing merge-base sweep despite setup sweeps"),
                    "{stderr}"
                );
                continue;
            }
            assert_eq!(out.status.code(), Some(expected), "{stdout}{stderr}");
            if scenario == "refused" {
                assert!(
                    stderr.contains("synthetic final sweep denial"),
                    "cleanup error did not propagate after reaping: {stderr}"
                );
                continue;
            }
            if expected == 0 {
                assert!(stdout.contains("ok (1 document(s))"), "{stdout}");
            } else {
                assert!(
                    stderr.contains("exited 128") && stderr.contains("fatal: broken"),
                    "{stderr}"
                );
            }
        }
    }
}

#[test]
fn check_doc_frontmatter_distinguishes_darwin_zombies_from_refused_sweeps() {
    let (temp, script) = base_repo();
    let recorder = r#"
import errno, os, runpy, signal, subprocess, sys
scenario = sys.argv[2]
real_killpg = os.killpg
real_popen = subprocess.Popen
children = {}
def spawn(*args, **kwargs):
    child = real_popen(*args, **kwargs)
    children[child.pid] = child
    return child
def killpg(pid, sig):
    assert children[pid].returncode is None, 'signal after reap'
    if sig == signal.SIGKILL:
        raise PermissionError(errno.EPERM, 'denied')
    return real_killpg(pid, sig)
def ps(args, **kwargs):
    pid = next(reversed(children))
    if scenario == 'unavailable':
        raise subprocess.TimeoutExpired(args, 2)
    rows = {'zombie': f'{pid} {pid} Z\n',
            'live': f'{pid} {pid} Z\n{pid + 1} {pid} S\n',
            'unknown': 'malformed\n'}
    return subprocess.CompletedProcess(args, 0, rows[scenario], '')
subprocess.Popen = spawn
subprocess.run = ps
os.killpg = killpg
sys.platform = 'darwin'
runpy.run_path(sys.argv[1], run_name='__main__')
"#;
    for (scenario, action, expected, detail) in [
        ("zombie", ":", 0, "ok (1 document(s))"),
        ("zombie", "echo fatal >&2; exit 128", 1, "exited 128"),
        (
            "zombie",
            "exec sleep 30",
            1,
            "did not finish within 1 seconds",
        ),
        ("live", ":", 1, "denied"),
        ("unknown", ":", 1, "denied"),
        ("unavailable", ":", 1, "denied"),
    ] {
        let (_wrapper, path) = git_that(&temp, "merge-base", action);
        let out = temp
            .command("python3")
            .args(["-c", recorder])
            .arg(&script)
            .arg(scenario)
            .env("PATH", path)
            .env("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT", "1")
            .output_with_deadline()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(expected),
            "{scenario}: {stdout}{stderr}"
        );
        assert!(
            stdout.contains(detail) || stderr.contains(detail),
            "{scenario}: {stdout}{stderr}"
        );
    }
}

#[test]
fn check_doc_frontmatter_keeps_the_limit_error_when_darwin_refuses_the_sweep() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    // The leader of `git show` outlives the output limit, so the first sweep
    // finds it not yet exited. Except under `alive`, the second sweep really
    // kills it; every sweep is reported as refused.
    let recorder = r#"
import errno, os, runpy, signal, subprocess, sys
scenario = sys.argv[2]
real_killpg = os.killpg
real_popen = subprocess.Popen
children = []
shows = {}
sweeps = []
def spawn(*args, **kwargs):
    child = real_popen(*args, **kwargs)
    children.append(child.pid)
    if 'show' in child.args:
        shows[child.pid] = child
    return child
def killpg(pid, sig):
    if sig != signal.SIGKILL:
        return real_killpg(pid, sig)
    if pid not in shows:
        # `rev-parse` runs before `show` and has exited; Darwin refuses its sweep.
        raise PermissionError(errno.EPERM, 'denied')
    assert shows[pid].returncode is None, 'signal after reap'
    sweeps.append(pid)
    if len(sweeps) == 2 and scenario != 'alive':
        real_killpg(pid, sig)
    raise PermissionError(errno.EPERM, 'synthetic sweep denial')
def ps(args, **kwargs):
    # The runner asks only about a group whose leader has exited: report that
    # leader as a zombie, and add a live helper to the `show` group under `helper`.
    rows = ''.join(f'{pid} {pid} Z\n' for pid in children)
    if scenario == 'helper':
        rows += ''.join(f'{pid + 1} {pid} S\n' for pid in shows)
    return subprocess.CompletedProcess(args, 0, rows, '')
subprocess.Popen = spawn
subprocess.run = ps
os.killpg = killpg
sys.platform = 'darwin'
try:
    runpy.run_path(sys.argv[1], run_name='__main__')
finally:
    assert shows, 'git show never ran'
    for pid, child in shows.items():
        if child.returncode is None:
            real_killpg(pid, signal.SIGKILL)
            child.wait()
"#;
    let action = "head -c 20000 /dev/zero; exec sleep 30";
    let (_wrapper, path) = git_that(&temp, "show", action);
    for (scenario, refused) in [("exiting", false), ("helper", true), ("alive", true)] {
        let out = temp
            .command("python3")
            .args(["-c", recorder])
            .arg(&script)
            .arg(scenario)
            .env("PATH", &path)
            .env("CHECK_DOC_FRONTMATTER_GIT_OUTPUT_LIMIT", "4096")
            .output_with_deadline()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{scenario}: {stdout}{stderr}");
        assert!(
            stderr.contains("docs/guide.md: git cannot read the base version")
                && stderr.contains("more than 4096 bytes to stdout"),
            "{scenario}: {stderr}"
        );
        assert_eq!(
            stderr.contains("the final kill of its process group was refused")
                && stderr.contains("synthetic sweep denial"),
            refused,
            "{scenario}: {stderr}"
        );
    }
}

#[test]
fn check_doc_frontmatter_stops_and_reaps_git_when_cancelled() {
    let (temp, script) = base_repo();
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    // The Git leader exits politely on SIGTERM and records it. Its helper
    // ignores SIGTERM, so only the SIGKILL escalation stops it. Alarms bound
    // both if the checker never cleans up.
    let helper = temp.path().join("cancel-helper.py");
    fs::write(
        &helper,
        r#"import os, pathlib, signal, sys, time
ready, marker, survivor = map(pathlib.Path, sys.argv[1:4])
if os.fork() == 0:
    for name in ('SIGTERM', 'SIGHUP', 'SIGINT'):
        signal.signal(getattr(signal, name), signal.SIG_IGN)
    signal.alarm(8)
    survivor.write_text(str(os.getpid()))
    while True:
        signal.pause()
def finish(signum, frame):
    marker.write_text(str(signum))
    os._exit(0)
signal.signal(signal.SIGTERM, finish)
signal.alarm(8)
while not survivor.exists():
    time.sleep(0.01)
ready.write_text('1')
while True:
    signal.pause()
"#,
    )
    .unwrap();
    // Runs in the checker's own process: the group must get one SIGTERM, then
    // SIGKILL, both before the leader is reaped, and the leader must be reaped.
    // Linux gets one SIGKILL; Darwin gets more while a process is still exiting.
    // The driver's cancellation signals must reach the checker, so they start
    // at SIG_DFL whatever the test process inherited (a `nohup` parent ignores
    // SIGHUP, and the checker keeps ignored signals ignored).
    let recorder = r#"
import os, runpy, signal, subprocess, sys
for name in ('SIGTERM', 'SIGHUP', 'SIGINT'):
    signal.signal(getattr(signal, name), signal.SIG_DFL)
real_killpg = os.killpg
real_popen = subprocess.Popen
children = {}
signals = []
def spawn(*args, **kwargs):
    process = real_popen(*args, **kwargs)
    children[process.pid] = process
    return process
subprocess.Popen = spawn
def record(pid, sig):
    assert children[pid].returncode is None, 'signal after reaping'
    signals.append((pid, sig))
    return real_killpg(pid, sig)
os.killpg = record
try:
    runpy.run_path(sys.argv[1], run_name='__main__')
finally:
    leader = next(child for child in children.values() if 'show' in child.args)
    term, *kills = [sig for pid, sig in signals if pid == leader.pid]
    assert term == signal.SIGTERM and set(kills) == {signal.SIGKILL}, signals
    assert sys.platform == 'darwin' or len(kills) == 1, signals
    assert leader.returncode is not None, 'leader was not reaped'
    try:
        os.waitpid(leader.pid, os.WNOHANG)
    except ChildProcessError:
        pass
    else:
        raise AssertionError('leader remains waitable')
"#;
    let driver = r#"
import os, pathlib, signal, subprocess, sys, time
recorder, script, signame, ready, marker, survivor = sys.argv[1:7]
ready, marker, survivor = map(pathlib.Path, (ready, marker, survivor))
checker = subprocess.Popen(
    [sys.executable, '-c', recorder, script],
    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True,
)
def alive(pid):
    state = subprocess.run(['ps', '-o', 'stat=', '-p', str(pid)], capture_output=True, text=True).stdout.strip()
    return bool(state) and not state.startswith('Z')
try:
    deadline = time.monotonic() + 8
    while not ready.exists():
        assert checker.poll() is None and time.monotonic() < deadline, 'git never started'
        time.sleep(0.01)
    started = time.monotonic()
    os.kill(checker.pid, getattr(signal, signame))
    out, err = checker.communicate(timeout=10)
    elapsed = time.monotonic() - started
finally:
    if checker.poll() is None:
        os.killpg(checker.pid, signal.SIGKILL)
        checker.wait()
pid = int(survivor.read_text())
settle = time.monotonic() + 2
while alive(pid) and time.monotonic() < settle:
    time.sleep(0.02)
try:
    assert not alive(pid), 'a SIGTERM-ignoring survivor outlived the checker'
    assert marker.read_text() == str(signal.SIGTERM.value), 'the leader never got SIGTERM'
    assert checker.returncode == 128 + getattr(signal, signame).value, (checker.returncode, err)
    assert 'ok (' not in out, out
    assert 'cancelled' in err and 'AssertionError' not in err, err
    assert elapsed < 6, elapsed
finally:
    if alive(pid):
        os.kill(pid, signal.SIGKILL)
print('driver-ok')
"#;
    for signame in ["SIGTERM", "SIGINT", "SIGHUP"] {
        let ready = temp.path().join(format!("ready-{signame}"));
        let marker = temp.path().join(format!("marker-{signame}"));
        let survivor = temp.path().join(format!("survivor-{signame}"));
        let action = format!("exec python3 {helper:?} {ready:?} {marker:?} {survivor:?}");
        let (_wrapper, path) = git_that(&temp, "show", &action);
        let out = temp
            .command("python3")
            .args(["-c", driver, recorder])
            .arg(&script)
            .args([signame])
            .args([&ready, &marker, &survivor])
            .env("PATH", &path)
            .output_with_deadline()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && stdout.contains("driver-ok"),
            "{signame}: {stdout}{stderr}"
        );
    }
}

fn commit_body_edit(temp: &cw_testkit::TempRoot) {
    git(temp, &["checkout", "-q", "-b", "topic"]);
    fs::write(
        temp.path().join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    git(temp, &["commit", "-q", "-am", "edit"]);
}

#[test]
fn check_doc_frontmatter_compares_with_the_branch_when_a_tag_shares_its_short_name() {
    let (temp, script) = base_repo();
    commit_body_edit(&temp);
    git(&temp, &["tag", "agent-main", "HEAD"]);
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("docs/guide.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );

    // A missing object behind the branch fails even though the tag is readable.
    fs::write(
        temp.path().join(".git/refs/heads/agent-main"),
        format!("{}\n", "a".repeat(40)),
    )
    .unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("content-edit check: git failed") && stderr.contains("rev-parse --verify"),
        "{stderr}"
    );
}

#[test]
fn check_doc_frontmatter_prefers_the_remote_tracking_ref_over_a_same_named_local_branch() {
    let (temp, script) = base_repo();
    git(
        &temp,
        &["update-ref", "refs/remotes/origin/agent-main", "HEAD"],
    );
    commit_body_edit(&temp);
    git(&temp, &["branch", "-f", "agent-main", "HEAD"]);
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("docs/guide.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
}

fn collect_paths(dir: &Path, dirs: &mut Vec<PathBuf>, files: &mut Vec<PathBuf>) {
    dirs.push(dir.to_path_buf());
    let mut entries = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    entries.sort();
    for path in entries {
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            collect_paths(&path, dirs, files);
        } else {
            files.push(path);
        }
    }
}

fn snapshot_tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    collect_paths(root, &mut dirs, &mut files);
    files
        .into_iter()
        .map(|path| {
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            let bytes = fs::read(&path).unwrap();
            (rel, bytes)
        })
        .collect()
}

fn git_in_with_os_env(
    temp: &cw_testkit::TempRoot,
    dir: &Path,
    args: &[&str],
    env: &[(&OsStr, &OsStr)],
) -> std::process::Output {
    temp.command("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .envs(env.iter().copied())
        .output_with_deadline()
        .unwrap()
}

fn git_in_with_env(
    temp: &cw_testkit::TempRoot,
    dir: &Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> std::process::Output {
    let os_env: Vec<(&OsStr, &OsStr)> = env
        .iter()
        .map(|(key, val)| (OsStr::new(key), OsStr::new(val)))
        .collect();
    git_in_with_os_env(temp, dir, args, &os_env)
}

fn assert_lacks_empty_blob_os_env(
    temp: &cw_testkit::TempRoot,
    dir: &Path,
    env: &[(&OsStr, &OsStr)],
) {
    let out = git_in_with_os_env(temp, dir, &["cat-file", "-e", EMPTY_BLOB_OID], env);
    assert!(
        !out.status.success(),
        "fixture must lack the empty blob {EMPTY_BLOB_OID}"
    );
}

fn assert_lacks_empty_blob(temp: &cw_testkit::TempRoot, dir: &Path, env: &[(&str, &str)]) {
    let os_env: Vec<(&OsStr, &OsStr)> = env
        .iter()
        .map(|(key, val)| (OsStr::new(key), OsStr::new(val)))
        .collect();
    assert_lacks_empty_blob_os_env(temp, dir, &os_env);
}

fn run_check_os_env(
    temp: &cw_testkit::TempRoot,
    script: &Path,
    env: &[(&OsStr, &OsStr)],
) -> (i32, String, String) {
    let out = temp
        .command("python3")
        .arg(script)
        .envs(env.iter().copied())
        .output_with_deadline()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn run_check_env(
    temp: &cw_testkit::TempRoot,
    script: &Path,
    env: &[(&str, &str)],
) -> (i32, String, String) {
    let os_env: Vec<(&OsStr, &OsStr)> = env
        .iter()
        .map(|(key, val)| (OsStr::new(key), OsStr::new(val)))
        .collect();
    run_check_os_env(temp, script, &os_env)
}

#[test]
fn check_doc_frontmatter_reads_only_from_the_real_index_and_object_store() {
    let (temp, script) = base_repo();
    let root = temp.path();
    fs::write(root.join(".gitignore"), "docs/scratch.md\n").unwrap();
    git(&temp, &["add", ".gitignore"]);
    git(&temp, &["commit", "-q", "-m", "ignore scratch"]);
    assert_lacks_empty_blob(&temp, root, &[]);

    let scratch_doc = root.join("docs/scratch.md");
    let fresh_doc = root.join("docs/fresh.md");
    let guide = root.join("docs/guide.md");
    let renamed = root.join("docs/renamed.md");
    fs::write(&scratch_doc, DOC_OTHER).unwrap();
    fs::write(&fresh_doc, DOC_OTHER).unwrap();

    let index_before = fs::read(root.join(".git/index")).unwrap();
    let objects_before = snapshot_tree(&root.join(".git/objects"));

    // Writable .git: verify ignored + untracked docs never write the empty blob
    // or mutate the real index.
    fs::write(&guide, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/guide.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index_before);
    assert!(
        snapshot_tree(&root.join(".git/objects")) == objects_before,
        "real object store was modified"
    );
    assert_lacks_empty_blob(&temp, root, &[]);

    // Read-only .git lacking the empty blob: tracked edit beside ignored +
    // untracked docs.
    let guard = ReadOnlyDirGuard::lock(&root.join(".git"));
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/guide.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    assert!(!stderr.contains("git failed"), "{stderr}");

    fs::write(
        &guide,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-01-15"),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("precedes the base value"), "{stderr}");

    fs::write(
        &guide,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-03-01"),
    )
    .unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("ok (3 document(s))"), "{stdout}");

    // Unstaged rename under the same read-only .git beside ignored + untracked docs.
    fs::rename(&guide, &renamed).unwrap();
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    assert!(!stderr.contains("git failed"), "{stderr}");

    fs::write(
        &renamed,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-01-15"),
    )
    .unwrap();
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited, updated_date 2026-01-15 precedes"),
        "{stderr}"
    );

    fs::write(
        &renamed,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-03-01"),
    )
    .unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("ok (3 document(s))"), "{stdout}");

    drop(guard);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index_before);
    assert!(
        snapshot_tree(&root.join(".git/objects")) == objects_before,
        "real object store was modified"
    );
    assert_lacks_empty_blob(&temp, root, &[]);
}

#[test]
fn check_doc_frontmatter_isolates_writes_in_linked_worktrees_and_alternates() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let main_repo = temp.path().join("main");
    let wt_dir = temp.path().join("linked-wt");
    fs::create_dir_all(&main_repo).unwrap();
    base_repo_in(&temp, &main_repo);
    assert_lacks_empty_blob(&temp, &main_repo, &[]);

    git_in(
        &temp,
        &main_repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "topic",
            wt_dir.to_str().unwrap(),
            "agent-main",
        ],
    );
    let wt_script = copy_script("check-doc-frontmatter.py", &wt_dir);
    let wt_gitdir_raw = git_in_with_env(
        &temp,
        &wt_dir,
        &["rev-parse", "--path-format=absolute", "--git-dir"],
        &[],
    );
    assert!(wt_gitdir_raw.status.success());
    let wt_gitdir = PathBuf::from(String::from_utf8_lossy(&wt_gitdir_raw.stdout).trim());
    let wt_index_before = fs::read(wt_gitdir.join("index")).unwrap();
    let main_objects_before = snapshot_tree(&main_repo.join(".git/objects"));

    {
        let _main_guard = ReadOnlyDirGuard::lock(&main_repo.join(".git"));
        fs::write(wt_dir.join(".gitignore"), "docs/scratch.md\n").unwrap();
        fs::write(wt_dir.join("docs/scratch.md"), DOC_OTHER).unwrap();
        fs::write(wt_dir.join("docs/fresh.md"), DOC_OTHER).unwrap();
        let wt_renamed = wt_dir.join("docs/renamed.md");
        fs::rename(wt_dir.join("docs/guide.md"), &wt_renamed).unwrap();
        fs::write(&wt_renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();

        let (code, _, stderr) = run_check(&temp, &wt_script);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        assert!(!stderr.contains("git failed"), "{stderr}");

        fs::write(
            &wt_renamed,
            DOC_OLD
                .replace("Old body.", "New body.")
                .replace("2026-02-01", "2026-03-01"),
        )
        .unwrap();
        let (code, stdout, stderr) = run_check(&temp, &wt_script);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (3 document(s))"), "{stdout}");
    }
    assert_eq!(fs::read(wt_gitdir.join("index")).unwrap(), wt_index_before);
    assert!(
        snapshot_tree(&main_repo.join(".git/objects")) == main_objects_before,
        "linked worktree real object store was modified"
    );
    assert_lacks_empty_blob(&temp, &main_repo, &[]);

    // Existing alternate via relative objects/info/alternates path.
    let head_sha_out = git_in_with_env(&temp, &main_repo, &["rev-parse", "HEAD"], &[]);
    assert!(head_sha_out.status.success());
    let head_sha = String::from_utf8_lossy(&head_sha_out.stdout)
        .trim()
        .to_owned();

    let down_rel = temp.path().join("down-rel");
    fs::create_dir_all(&down_rel).unwrap();
    git_in(&temp, &down_rel, &["init", "-q", "-b", "agent-main"]);
    fs::write(
        down_rel.join(".git/objects/info/alternates"),
        "../../../main/.git/objects\n",
    )
    .unwrap();
    git_in(
        &temp,
        &down_rel,
        &["update-ref", "refs/heads/agent-main", &head_sha],
    );
    git_in(&temp, &down_rel, &["checkout", "-q", "agent-main"]);
    let down_rel_script = copy_script("check-doc-frontmatter.py", &down_rel);
    assert_lacks_empty_blob(&temp, &down_rel, &[]);

    {
        let _alt_guard = ReadOnlyDirGuard::lock(&main_repo.join(".git"));
        let _down_guard = ReadOnlyDirGuard::lock(&down_rel.join(".git"));
        fs::write(down_rel.join("docs/fresh.md"), DOC_OTHER).unwrap();
        let rel_renamed = down_rel.join("docs/renamed.md");
        fs::rename(down_rel.join("docs/guide.md"), &rel_renamed).unwrap();
        fs::write(&rel_renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
        let (code, _, stderr) = run_check(&temp, &down_rel_script);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        fs::write(
            &rel_renamed,
            DOC_OLD
                .replace("Old body.", "New body.")
                .replace("2026-02-01", "2026-03-01"),
        )
        .unwrap();
        let (code, stdout, stderr) = run_check(&temp, &down_rel_script);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    }

    // Inherited GIT_ALTERNATE_OBJECT_DIRECTORIES and GIT_OBJECT_DIRECTORY.
    let down_env = temp.path().join("down-env");
    fs::create_dir_all(&down_env).unwrap();
    git_in(&temp, &down_env, &["init", "-q", "-b", "agent-main"]);
    let alt_objects = main_repo.join(".git/objects");
    let alt_env = [(
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        alt_objects.to_str().unwrap(),
    )];
    assert!(
        git_in_with_env(
            &temp,
            &down_env,
            &["update-ref", "refs/heads/agent-main", &head_sha],
            &alt_env
        )
        .status
        .success()
    );
    assert!(
        git_in_with_env(
            &temp,
            &down_env,
            &["checkout", "-q", "agent-main"],
            &alt_env
        )
        .status
        .success()
    );
    let down_env_script = copy_script("check-doc-frontmatter.py", &down_env);
    assert_lacks_empty_blob(&temp, &down_env, &alt_env);

    {
        let _alt_guard = ReadOnlyDirGuard::lock(&main_repo.join(".git"));
        let _down_guard = ReadOnlyDirGuard::lock(&down_env.join(".git"));
        fs::write(down_env.join("docs/fresh.md"), DOC_OTHER).unwrap();
        let env_renamed = down_env.join("docs/renamed.md");
        fs::rename(down_env.join("docs/guide.md"), &env_renamed).unwrap();
        fs::write(&env_renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();

        let (code, _, stderr) = run_check_env(&temp, &down_env_script, &alt_env);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );

        let obj_env = [("GIT_OBJECT_DIRECTORY", alt_objects.to_str().unwrap())];
        let (code, _, stderr) = run_check_env(&temp, &down_env_script, &obj_env);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );

        fs::write(
            &env_renamed,
            DOC_OLD
                .replace("Old body.", "New body.")
                .replace("2026-02-01", "2026-03-01"),
        )
        .unwrap();
        let (code, stdout, stderr) = run_check_env(&temp, &down_env_script, &alt_env);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    }
}

#[test]
fn check_doc_frontmatter_keeps_staged_and_committed_renames_under_read_only_git() {
    // Staged rename beside an ignored document under read-only .git lacking empty blob.
    let (temp, script) = base_repo();
    let root = temp.path();
    fs::write(root.join(".gitignore"), "docs/scratch.md\n").unwrap();
    git(&temp, &["add", ".gitignore"]);
    git(&temp, &["commit", "-q", "-m", "ignore scratch"]);
    git(&temp, &["checkout", "-q", "-b", "topic"]);
    git(&temp, &["mv", "docs/guide.md", "docs/renamed.md"]);
    let renamed = root.join("docs/renamed.md");
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    fs::write(root.join("docs/scratch.md"), DOC_OTHER).unwrap();
    assert_lacks_empty_blob(&temp, root, &[]);

    {
        let _guard = ReadOnlyDirGuard::lock(&root.join(".git"));
        let (code, _, stderr) = run_check(&temp, &script);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        fs::write(
            &renamed,
            DOC_OLD
                .replace("Old body.", "New body.")
                .replace("2026-02-01", "2026-03-01"),
        )
        .unwrap();
        let (code, stdout, stderr) = run_check(&temp, &script);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    }

    // Committed rename beside an untracked document under read-only .git lacking empty blob.
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    git(&temp, &["commit", "-q", "-am", "committed rename edit"]);
    assert_lacks_empty_blob(&temp, root, &[]);
    {
        let _guard = ReadOnlyDirGuard::lock(&root.join(".git"));
        let (code, _, stderr) = run_check(&temp, &script);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
    }
    fs::write(
        &renamed,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-03-01"),
    )
    .unwrap();
    git(&temp, &["commit", "-q", "-am", "committed rename bump"]);
    {
        let _guard = ReadOnlyDirGuard::lock(&root.join(".git"));
        let (code, stdout, stderr) = run_check(&temp, &script);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    }
}

#[test]
fn check_doc_frontmatter_cleans_scratch_on_success_and_failure() {
    let (temp, script) = base_repo();
    let root = temp.path();
    let scratch_parent = temp.elsewhere("tmpdir");
    fs::create_dir_all(&scratch_parent).unwrap();
    let tmp_env = [("TMPDIR", scratch_parent.to_str().unwrap())];
    fs::write(root.join("docs/fresh.md"), DOC_OTHER).unwrap();

    // Success path leaves no scratch directory behind.
    let (code, stdout, stderr) = run_check_env(&temp, &script, &tmp_env);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(fs::read_dir(&scratch_parent).unwrap().count(), 0);

    // Content-edit breach path leaves no scratch directory behind.
    fs::write(
        root.join("docs/guide.md"),
        DOC_OLD.replace("Old body.", "New body."),
    )
    .unwrap();
    let (code, _, stderr) = run_check_env(&temp, &script, &tmp_env);
    assert_eq!(code, 1, "{stderr}");
    assert_eq!(fs::read_dir(&scratch_parent).unwrap().count(), 0);

    // Staging failure path cleans scratch and fails visibly.
    let (_add_wrap, add_path) = git_that(&temp, "add", "echo 'fatal: stage failed' >&2; exit 128");
    let (code, _, stderr) = run_check_with(&temp, &script, &add_path, &tmp_env);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("content-edit check: git failed"),
        "{stderr}"
    );
    assert_eq!(fs::read_dir(&scratch_parent).unwrap().count(), 0);

    // Diff failure path cleans scratch and fails visibly.
    let (_diff_wrap, diff_path) =
        git_that(&temp, "diff", "echo 'fatal: diff failed' >&2; exit 128");
    let (code, _, stderr) = run_check_with(&temp, &script, &diff_path, &tmp_env);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("content-edit check: git failed"),
        "{stderr}"
    );
    assert_eq!(fs::read_dir(&scratch_parent).unwrap().count(), 0);

    // Unreadable real index fails closed rather than silently comparing an empty index.
    let index_path = root.join(".git/index");
    let saved_perms = fs::metadata(&index_path).unwrap().permissions();
    fs::set_permissions(&index_path, fs::Permissions::from_mode(0o000)).unwrap();
    let (code, stdout, stderr) = run_check_env(&temp, &script, &tmp_env);
    fs::set_permissions(&index_path, saved_perms).unwrap();
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("content-edit check: git failed")
            && stderr.contains("could not copy git index"),
        "{stderr}"
    );
    assert_eq!(fs::read_dir(&scratch_parent).unwrap().count(), 0);
}

// APFS refuses a file name that is not UTF-8 (EILSEQ), so the paths this
// test needs cannot exist on macOS; the Linux job runs it.
#[cfg(not(target_os = "macos"))]
#[test]
fn check_doc_frontmatter_round_trips_non_utf8_git_object_and_index_paths() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let script = base_repo_in(&temp, &repo);

    // Move the real objects directory and index file to paths containing byte
    // 0xff (including `:` in the objects path to also exercise alternate quoting).
    let objects_dir = temp.path().join(PathBuf::from(OsString::from_vec(
        b"objects:\xffdir".to_vec(),
    )));
    let index_dir = temp
        .path()
        .join(PathBuf::from(OsString::from_vec(b"index\xffdir".to_vec())));
    let index_file = index_dir.join(PathBuf::from(OsString::from_vec(b"index\xff".to_vec())));
    fs::create_dir_all(&index_dir).unwrap();
    fs::rename(repo.join(".git/objects"), &objects_dir).unwrap();
    fs::rename(repo.join(".git/index"), &index_file).unwrap();

    let git_env = [
        (OsStr::new("GIT_OBJECT_DIRECTORY"), objects_dir.as_os_str()),
        (OsStr::new("GIT_INDEX_FILE"), index_file.as_os_str()),
    ];
    assert_lacks_empty_blob_os_env(&temp, &repo, &git_env);
    let objects_before = snapshot_tree(&objects_dir);
    let index_before = fs::read(&index_file).unwrap();

    let guide = repo.join("docs/guide.md");
    let fresh = repo.join("docs/fresh.md");
    let renamed = repo.join("docs/renamed.md");
    fs::write(&fresh, DOC_OTHER).unwrap();

    // Valid repository with two documents passes under read-only Git storage.
    {
        let _git_guard = ReadOnlyDirGuard::lock(&repo.join(".git"));
        let _obj_guard = ReadOnlyDirGuard::lock(&objects_dir);
        let (code, stdout, stderr) = run_check_os_env(&temp, &script, &git_env);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (2 document(s))"), "{stdout}");

        // Real body edit with unchanged updated_date is rejected, not masked or broken.
        fs::write(&guide, DOC_OLD.replace("Old body.", "New body.")).unwrap();
        let (code, _, stderr) = run_check_os_env(&temp, &script, &git_env);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/guide.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        assert!(!stderr.contains("git failed"), "{stderr}");

        // Unstaged rename with body edit and unchanged updated_date is rejected.
        fs::rename(&guide, &renamed).unwrap();
        let (code, _, stderr) = run_check_os_env(&temp, &script, &git_env);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        assert!(!stderr.contains("git failed"), "{stderr}");

        // Bumping updated_date passes.
        fs::write(
            &renamed,
            DOC_OLD
                .replace("Old body.", "New body.")
                .replace("2026-02-01", "2026-03-01"),
        )
        .unwrap();
        let (code, stdout, stderr) = run_check_os_env(&temp, &script, &git_env);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    }

    assert_eq!(fs::read(&index_file).unwrap(), index_before);
    assert!(
        snapshot_tree(&objects_dir) == objects_before,
        "real non-UTF-8 object store was modified"
    );
    assert_lacks_empty_blob_os_env(&temp, &repo, &git_env);

    // An unreadable non-UTF-8 index path fails closed rather than hitting FileNotFoundError.
    let saved_perms = fs::metadata(&index_file).unwrap().permissions();
    fs::set_permissions(&index_file, fs::Permissions::from_mode(0o000)).unwrap();
    let (code, stdout, stderr) = run_check_os_env(&temp, &script, &git_env);
    fs::set_permissions(&index_file, saved_perms).unwrap();
    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(
        stderr.contains("content-edit check: git failed")
            && stderr.contains("could not copy git index"),
        "{stderr}"
    );
}

#[test]
fn check_doc_frontmatter_preserves_newline_terminated_git_storage_paths() {
    for suffix in ["\n", "\r"] {
        let temp = cw_testkit::TempRoot::new("CANON").unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let script = base_repo_in(&temp, &repo);
        let objects = temp.path().join(format!("objects{suffix}"));
        let index = temp.path().join(format!("index{suffix}"));
        fs::rename(repo.join(".git/objects"), &objects).unwrap();
        fs::rename(repo.join(".git/index"), &index).unwrap();
        let env = [
            (OsStr::new("GIT_OBJECT_DIRECTORY"), objects.as_os_str()),
            (OsStr::new("GIT_INDEX_FILE"), index.as_os_str()),
        ];
        let objects_before = snapshot_tree_with_metadata(&objects);
        let index_before = fs::read(&index).unwrap();
        let (code, stdout, stderr) = run_check_os_env(&temp, &script, &env);
        assert_eq!(code, 0, "{stdout}{stderr}");
        let renamed = repo.join("docs/renamed.md");
        fs::rename(repo.join("docs/guide.md"), &renamed).unwrap();
        fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
        let (code, _, stderr) = run_check_os_env(&temp, &script, &env);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        assert_eq!(fs::read(&index).unwrap(), index_before);
        assert_eq!(snapshot_tree_with_metadata(&objects), objects_before);
    }
}

#[test]
fn check_doc_frontmatter_preserves_cr_lf_git_common_dir() {
    for suffix in ["\n", "\r"] {
        let temp = cw_testkit::TempRoot::new("CANON").unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let script = base_repo_in(&temp, &repo);
        let git_dir = temp.path().join(format!("gitdir{suffix}"));
        fs::rename(repo.join(".git"), &git_dir).unwrap();
        let env = [(OsStr::new("GIT_DIR"), git_dir.as_os_str())];
        let index_before = fs::read(git_dir.join("index")).unwrap();
        let objects_before = snapshot_tree_with_metadata(&git_dir.join("objects"));
        let (code, stdout, stderr) = run_check_os_env(&temp, &script, &env);
        assert_eq!(code, 0, "{stdout}{stderr} suffix={suffix:?}");
        assert!(stdout.contains("ok (1 document(s))"), "{stdout}");
        assert!(!stderr.contains("git failed"), "{stderr}");
        let renamed = repo.join("docs/renamed.md");
        fs::rename(repo.join("docs/guide.md"), &renamed).unwrap();
        fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
        let (code, _, stderr) = run_check_os_env(&temp, &script, &env);
        assert_eq!(code, 1, "{stderr} suffix={suffix:?}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        assert!(!stderr.contains("git failed"), "{stderr}");
        assert_eq!(fs::read(git_dir.join("index")).unwrap(), index_before);
        assert_eq!(
            snapshot_tree_with_metadata(&git_dir.join("objects")),
            objects_before
        );
    }
}

fn snapshot_tree_with_metadata(root: &Path) -> Vec<FileSnapshot> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    collect_paths(root, &mut dirs, &mut files);
    files
        .into_iter()
        .map(|path| {
            let meta = fs::symlink_metadata(&path).unwrap();
            FileSnapshot {
                rel: path.strip_prefix(root).unwrap().to_path_buf(),
                bytes: fs::read(&path).unwrap(),
                ino: meta.ino(),
                mtime: meta.mtime(),
                mtime_nsec: meta.mtime_nsec(),
            }
        })
        .collect()
}

fn snapshot_shared_indexes(git_dir: &Path) -> Vec<FileSnapshot> {
    let mut entries = fs::read_dir(git_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("sharedindex."))
        })
        .collect::<Vec<_>>();
    entries.sort();
    entries
        .into_iter()
        .map(|path| {
            let meta = fs::symlink_metadata(&path).unwrap();
            FileSnapshot {
                rel: PathBuf::from(path.file_name().unwrap()),
                bytes: fs::read(&path).unwrap(),
                ino: meta.ino(),
                mtime: meta.mtime(),
                mtime_nsec: meta.mtime_nsec(),
            }
        })
        .collect()
}

fn set_old_mtime(path: &Path) {
    let saved_perms = fs::metadata(path).unwrap().permissions();
    if saved_perms.readonly() {
        let mut writable = saved_perms.clone();
        writable.set_mode(saved_perms.mode() | 0o200);
        fs::set_permissions(path, writable).unwrap();
    }
    let old_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(old_time).unwrap();
    drop(file);
    if saved_perms.readonly() {
        fs::set_permissions(path, saved_perms).unwrap();
    }
}

#[test]
fn check_doc_frontmatter_leaves_existing_empty_blob_unmodified() {
    let (temp, script) = base_repo();
    let root = temp.path();

    // Write the empty blob into the real object store and into an inherited
    // alternate, then rewind their mtimes to an old timestamp.
    let scratch = temp.elsewhere("empty-input");
    fs::create_dir_all(&scratch).unwrap();
    let empty_input = scratch.join("empty");
    fs::write(&empty_input, b"").unwrap();
    let empty_input_str = empty_input.to_str().unwrap();
    git(&temp, &["hash-object", "-w", empty_input_str]);

    let loose_empty = root
        .join(".git/objects")
        .join(&EMPTY_BLOB_OID[..2])
        .join(&EMPTY_BLOB_OID[2..]);
    assert!(loose_empty.is_file(), "expected loose empty blob");
    set_old_mtime(&loose_empty);

    let alt_objects = temp.elsewhere("alt-objects");
    fs::create_dir_all(&alt_objects).unwrap();
    let alt_env = [("GIT_OBJECT_DIRECTORY", alt_objects.to_str().unwrap())];
    assert!(
        git_in_with_env(
            &temp,
            root,
            &["hash-object", "-w", empty_input_str],
            &alt_env
        )
        .status
        .success()
    );
    let alt_empty = alt_objects
        .join(&EMPTY_BLOB_OID[..2])
        .join(&EMPTY_BLOB_OID[2..]);
    assert!(alt_empty.is_file(), "expected alternate loose empty blob");
    set_old_mtime(&alt_empty);

    let objects_before = snapshot_tree_with_metadata(&root.join(".git/objects"));
    let alt_before = snapshot_tree_with_metadata(&alt_objects);

    // Add a new document beside the tracked guide, then rename and edit the
    // guide; neither the real object store nor the alternate may be refreshed.
    fs::write(root.join("docs/fresh.md"), DOC_OTHER).unwrap();
    let alt_env_run = [(
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        alt_objects.to_str().unwrap(),
    )];
    let (code, stdout, stderr) = run_check_env(&temp, &script, &alt_env_run);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    assert_eq!(
        snapshot_tree_with_metadata(&root.join(".git/objects")),
        objects_before,
        "real object directory entries, contents, or mtime changed"
    );
    assert_eq!(
        snapshot_tree_with_metadata(&alt_objects),
        alt_before,
        "alternate object directory entries, contents, or mtime changed"
    );

    // Rename with body edit and unchanged date is caught, then passes when bumped.
    let renamed = root.join("docs/renamed.md");
    fs::rename(root.join("docs/guide.md"), &renamed).unwrap();
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    let (code, _, stderr) = run_check_env(
        &temp,
        &script,
        &[(
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            alt_objects.to_str().unwrap(),
        )],
    );
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    fs::write(
        &renamed,
        DOC_OLD
            .replace("Old body.", "New body.")
            .replace("2026-02-01", "2026-03-01"),
    )
    .unwrap();
    let (code, stdout, stderr) = run_check_env(
        &temp,
        &script,
        &[(
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            alt_objects.to_str().unwrap(),
        )],
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    assert_eq!(
        snapshot_tree_with_metadata(&root.join(".git/objects")),
        objects_before,
        "real object directory changed after rename check"
    );
    assert_eq!(
        snapshot_tree_with_metadata(&alt_objects),
        alt_before,
        "alternate object directory changed after rename check"
    );

    // Make the empty blob reachable before repacking; hash-object above only
    // created a loose object that repack would otherwise leave loose.
    fs::write(root.join("empty-blob-fixture"), b"").unwrap();
    git(&temp, &["add", "empty-blob-fixture"]);
    git(&temp, &["commit", "-q", "-m", "include empty blob fixture"]);

    // Packed empty blob in the real object store is not refreshed either.
    git(&temp, &["repack", "-adq"]);
    let mut pack_dirs = Vec::new();
    let mut pack_files = Vec::new();
    collect_paths(
        &root.join(".git/objects/pack"),
        &mut pack_dirs,
        &mut pack_files,
    );
    assert!(!pack_files.is_empty(), "expected pack files after repack");
    assert!(
        !loose_empty.exists(),
        "expected repack to remove the packed empty blob's loose primary copy"
    );
    let pack_indexes = pack_files
        .iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "idx"))
        .collect::<Vec<_>>();
    assert!(!pack_indexes.is_empty(), "expected pack index after repack");
    let empty_blob_is_packed = pack_indexes.iter().any(|index| {
        let index = index.to_str().unwrap();
        let output = git_in_with_env(&temp, root, &["verify-pack", "-v", index], &[]);
        assert!(
            output.status.success(),
            "git verify-pack failed for {index}: {output:?}"
        );
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line.starts_with(&format!("{EMPTY_BLOB_OID} blob ")))
    });
    assert!(
        empty_blob_is_packed,
        "expected verify-pack to list empty blob {EMPTY_BLOB_OID}"
    );
    for path in &pack_files {
        set_old_mtime(path);
    }
    let packed_objects_before = snapshot_tree_with_metadata(&root.join(".git/objects"));
    let (code, stdout, stderr) = run_check_env(&temp, &script, &alt_env_run);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    assert_eq!(
        snapshot_tree_with_metadata(&root.join(".git/objects")),
        packed_objects_before,
        "packed object store changed"
    );
    assert_eq!(
        snapshot_tree_with_metadata(&alt_objects),
        alt_before,
        "alternate object directory changed with packed real store"
    );
}

#[test]
fn check_doc_frontmatter_preserves_split_index_and_rename_checks() {
    let (temp, script) = base_repo();
    let root = temp.path();

    // Enable split index and prewrite the empty blob, rewinding mtimes of both.
    // A commit can start detached `git maintenance`, whose repack reads the
    // shared index and refreshes its mtime while this test compares it.
    git(&temp, &["config", "maintenance.auto", "false"]);
    git(&temp, &["config", "core.splitIndex", "true"]);
    git(&temp, &["update-index", "--split-index"]);
    let scratch = temp.elsewhere("empty-input");
    fs::create_dir_all(&scratch).unwrap();
    let empty_input = scratch.join("empty");
    fs::write(&empty_input, b"").unwrap();
    git(&temp, &["hash-object", "-w", empty_input.to_str().unwrap()]);
    let loose_empty = root
        .join(".git/objects")
        .join(&EMPTY_BLOB_OID[..2])
        .join(&EMPTY_BLOB_OID[2..]);
    set_old_mtime(&loose_empty);

    let git_dir = root.join(".git");
    let initial_shared = snapshot_shared_indexes(&git_dir);
    assert_eq!(
        initial_shared.len(),
        1,
        "expected one shared index after --split-index"
    );
    for entry in &initial_shared {
        set_old_mtime(&git_dir.join(&entry.rel));
    }
    let shared_before = snapshot_shared_indexes(&git_dir);
    let objects_before = snapshot_tree_with_metadata(&root.join(".git/objects"));
    let index_before = fs::read(git_dir.join("index")).unwrap();

    // New document beside tracked guide under writable .git.
    fs::write(root.join("docs/fresh.md"), DOC_OTHER).unwrap();
    let (code, stdout, stderr) = run_check(&temp, &script);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    assert_eq!(
        snapshot_shared_indexes(&git_dir),
        shared_before,
        "split index entries or metadata changed"
    );
    assert_eq!(
        snapshot_tree_with_metadata(&root.join(".git/objects")),
        objects_before,
        "object store changed under split index"
    );
    assert_eq!(fs::read(git_dir.join("index")).unwrap(), index_before);

    // Unstaged rename with body edit and unchanged date (then earlier, then bumped),
    // also exercised under a read-only .git directory.
    let renamed = root.join("docs/renamed.md");
    fs::rename(root.join("docs/guide.md"), &renamed).unwrap();
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    {
        let _guard = ReadOnlyDirGuard::lock(&git_dir);
        let (code, _, stderr) = run_check(&temp, &script);
        assert_eq!(code, 1, "{stderr}");
        assert!(
            stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
            "{stderr}"
        );
        assert!(!stderr.contains("git failed"), "{stderr}");

        fs::write(
            &renamed,
            DOC_OLD
                .replace("Old body.", "New body.")
                .replace("2026-02-01", "2026-01-15"),
        )
        .unwrap();
        let (code, _, stderr) = run_check(&temp, &script);
        assert_eq!(code, 1, "{stderr}");
        assert!(stderr.contains("precedes the base value"), "{stderr}");

        fs::write(
            &renamed,
            DOC_OLD
                .replace("Old body.", "New body.")
                .replace("2026-02-01", "2026-03-01"),
        )
        .unwrap();
        let (code, stdout, stderr) = run_check(&temp, &script);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.contains("ok (2 document(s))"), "{stdout}");
    }
    assert_eq!(snapshot_shared_indexes(&git_dir), shared_before);
    assert_eq!(
        snapshot_tree_with_metadata(&root.join(".git/objects")),
        objects_before
    );
    assert_eq!(fs::read(git_dir.join("index")).unwrap(), index_before);

    // Staged and committed renames with split index keep sharedindex.* untouched.
    git(&temp, &["checkout", "-q", "-b", "topic"]);
    git(&temp, &["add", "-A"]);
    fs::write(&renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    let staged_shared_before = snapshot_shared_indexes(&git_dir);
    for entry in &staged_shared_before {
        set_old_mtime(&git_dir.join(&entry.rel));
    }
    let staged_shared_before = snapshot_shared_indexes(&git_dir);
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    assert_eq!(snapshot_shared_indexes(&git_dir), staged_shared_before);

    git(&temp, &["commit", "-q", "-am", "committed rename edit"]);
    let committed_shared_before = snapshot_shared_indexes(&git_dir);
    for entry in &committed_shared_before {
        set_old_mtime(&git_dir.join(&entry.rel));
    }
    let committed_shared_before = snapshot_shared_indexes(&git_dir);
    let (code, _, stderr) = run_check(&temp, &script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    assert_eq!(snapshot_shared_indexes(&git_dir), committed_shared_before);

    // Linked worktree with split index enabled leaves both worktree and main
    // sharedindex.* files untouched.
    let wt_dir = temp.elsewhere("linked-split-wt");
    git(
        &temp,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-topic",
            wt_dir.to_str().unwrap(),
            "agent-main",
        ],
    );
    let wt_script = copy_script("check-doc-frontmatter.py", &wt_dir);
    assert!(
        git_in_with_env(&temp, &wt_dir, &["update-index", "--split-index"], &[])
            .status
            .success()
    );
    let wt_gitdir_raw = git_in_with_env(
        &temp,
        &wt_dir,
        &["rev-parse", "--path-format=absolute", "--git-dir"],
        &[],
    );
    assert!(wt_gitdir_raw.status.success());
    let wt_gitdir = PathBuf::from(String::from_utf8_lossy(&wt_gitdir_raw.stdout).trim());
    for entry in snapshot_shared_indexes(&wt_gitdir) {
        set_old_mtime(&wt_gitdir.join(&entry.rel));
    }
    for entry in snapshot_shared_indexes(&git_dir) {
        set_old_mtime(&git_dir.join(&entry.rel));
    }
    let wt_shared_before = snapshot_shared_indexes(&wt_gitdir);
    let main_shared_before = snapshot_shared_indexes(&git_dir);
    let main_objects_before = snapshot_tree_with_metadata(&root.join(".git/objects"));

    let wt_renamed = wt_dir.join("docs/renamed.md");
    fs::rename(wt_dir.join("docs/guide.md"), &wt_renamed).unwrap();
    fs::write(&wt_renamed, DOC_OLD.replace("Old body.", "New body.")).unwrap();
    fs::write(wt_dir.join("docs/fresh.md"), DOC_OTHER).unwrap();
    let (code, _, stderr) = run_check(&temp, &wt_script);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("docs/renamed.md: content edited, updated_date unchanged (STD-09 R29)"),
        "{stderr}"
    );
    assert_eq!(snapshot_shared_indexes(&wt_gitdir), wt_shared_before);
    assert_eq!(snapshot_shared_indexes(&git_dir), main_shared_before);
    assert_eq!(
        snapshot_tree_with_metadata(&root.join(".git/objects")),
        main_objects_before
    );
}
