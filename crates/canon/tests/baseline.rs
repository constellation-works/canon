//! `canon baseline` and `canon check --base` through the built binary
//! (docs/design/check-script/2_design.md §5, "The ratchet"). A plain
//! baseline lowers each entry to the findings the scripts print now and
//! removes one at zero, never adding or raising one; `--admit` records one
//! deviated rule's current counts. Both take the repository's lock and write
//! an audit line. `check --base <rev>` refuses an entry new or higher than at
//! `<rev>` unless the pin of its standard moved, and refuses a `<rev>` it
//! cannot read. Its JSON and text output are goldens.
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
    reason = "a test builds a canon and an adopter with git, runs the binary and takes the lock"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{CommandDeadline as _, Fixture, text, tree};

/// The canon's URL, which the fixture's git configuration serves.
const URL: &str = "https://example.invalid/canon";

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

/// The binary with `args` and `--json` in `dir`: its exit code, its payload
/// and the error object on stderr, when there is one.
fn json_in(fx: &Fixture, dir: &Path, args: &[&str]) -> (Option<i32>, Value, Value) {
    let out = run_in(fx, dir, &[args, &["--json"]].concat());
    let payload = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let error = text(&out.stderr)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    (out.status.code(), payload, error)
}

/// The fixture canon, committed and served at [`URL`].
fn canon(fx: &Fixture) -> PathBuf {
    let canon = fx.canon("canon");
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    fx.serve(URL, &canon);
    canon
}

/// An adopter of the canon's STD-01, synced, with a deviation on its R1
/// when `deviated`, `src/a.rs` holding two untracked TODOs and `src/b.rs`
/// one. STD-01 R1 is enforced by a script that prints one finding per
/// untracked TODO.
fn adopter(fx: &Fixture, canon: &Path, deviated: bool) -> PathBuf {
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let deviation = if deviated {
        "[[adopt.deviation]]\nrule = \"STD-01@1 §R1\"\ndecision = \"docs/decisions.md#todos\"\n"
    } else {
        ""
    };
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\ncanon = \"{URL}\"\nstandards = [\"STD-01\"]\n{deviation}"),
    )
    .unwrap();
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n// TODO two\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// TODO three\n").unwrap();
    let synced = run_in(fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    dir
}

/// The audit log's lines.
fn audit_lines(fx: &Fixture) -> Vec<Value> {
    std::fs::read_to_string(fx.root().join("audit.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The repository's `canon.baseline`, or `None` when there is none.
fn baseline_file(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("canon.baseline")).ok()
}

#[test]
fn baseline_lowers_removes_at_zero_never_adds_or_raises_and_is_audited() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = adopter(&fx, &canon, false);
    std::fs::write(
        dir.join("src/b.rs"),
        "// TODO three\n// TODO four\n// TODO five\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/c.rs"), "// TODO six\n").unwrap();
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t5\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\nSTD-01 §R1\t4\tsrc/gone.rs\n",
    )
    .unwrap();
    let before = audit_lines(&fx).len();

    let (code, written, error) = json_in(&fx, &dir, &["baseline"]);

    assert_eq!(code, Some(0), "{error}");
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n"),
        "a.rs lowered to 2, b.rs not raised to 3, gone.rs removed, c.rs not added"
    );
    assert_eq!(written["changed"], true);
    assert_eq!(written["admitted"], Value::Null);
    assert_eq!(
        written["removed"],
        json!([{"rule": "STD-01 §R1", "path": "src/gone.rs", "was": 4}])
    );
    let shown = serde_json::to_string_pretty(&written)
        .unwrap()
        .replace(&dir.display().to_string(), "<repo>");
    goldens().assert("output/baseline.json", &format!("{shown}\n"));
    let lines = audit_lines(&fx);
    assert_eq!(lines.len(), before + 2, "a start and an outcome line");
    assert_eq!(lines[before]["command"], "baseline", "{}", lines[before]);

    let again = run_in(&fx, &dir, &["baseline"]);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    goldens().assert("output/baseline.txt", &text(&again.stdout));
    assert!(
        text(&again.stderr).contains("canon.baseline is unchanged"),
        "{}",
        text(&again.stderr)
    );
}

#[test]
fn baseline_removes_the_file_when_no_entry_is_left_and_writes_none_from_nothing() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = adopter(&fx, &canon, false);

    let (code, written, error) = json_in(&fx, &dir, &["baseline"]);
    assert_eq!(code, Some(0), "{error}");
    assert_eq!(written["changed"], false);
    assert_eq!(baseline_file(&dir), None, "no entry is added");

    std::fs::write(dir.join("src/a.rs"), "// done\n").unwrap();
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t2\tsrc/a.rs\n").unwrap();
    let (code, written, error) = json_in(&fx, &dir, &["baseline"]);
    assert_eq!(code, Some(0), "{error}");
    assert_eq!(written["entries"], json!([]));
    assert_eq!(written["changed"], true);
    assert_eq!(baseline_file(&dir), None, "the file is removed");

    std::fs::write(dir.join("canon.baseline"), "").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// done\n").unwrap();
    let (code, written, error) = json_in(&fx, &dir, &["baseline"]);
    assert_eq!(code, Some(0), "{error}");
    assert_eq!(written["entries"], json!([]));
    assert_eq!(written["removed"], json!([]));
    assert_eq!(written["changed"], true);
    assert_eq!(baseline_file(&dir), None, "an empty file is removed too");
}

/// [`adopter`] with a format 2 record and a declared profile, so a run walks
/// the repository for the profile in effect.
fn adopter_format_two(fx: &Fixture) -> PathBuf {
    let canon = fx.elsewhere("canon-two");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &canon,
    );
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v2"]);
    fx.serve(URL, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\nformat = 2\nprofile = []\ncanon = \"{URL}\"\nstandards = [\"STD-02\"]\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/a.py"), "# TODO one\n").unwrap();
    let synced = run_in(fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    dir
}

#[test]
#[cfg(target_os = "linux")]
fn baseline_walks_the_repository_unlocked_and_refuses_pins_changed_meanwhile() {
    let fx = Fixture::new();
    let dir = adopter_format_two(&fx);
    let probe = support::walk::WalkProbe::new(&fx, &dir);
    let recorded = "STD-02 §R1\t2\tsrc/a.py\n";
    std::fs::write(dir.join("canon.baseline"), recorded).unwrap();

    // The pins the walk was made for are gone when it ends, so nothing runs
    // and nothing is written.
    let lock = dir.join("docs/standards/canon.lock");
    let pinned = std::fs::read_to_string(&lock).unwrap();
    let next = fx.elsewhere("next.lock");
    let moved = pinned.replacen("version = 2", "version = 3", 1);
    assert_ne!(moved, pinned, "the lock names no version 2: {pinned}");
    std::fs::write(&next, moved).unwrap();
    let mut cmd = fx.cmd(&["baseline", "--json"]);
    let out = probe
        .attach_replacing(cmd.current_dir(&dir), &lock, &next)
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit");
    assert!(
        error["error"].as_str().unwrap().contains("vendored pins"),
        "refused before the scripts ran: {error}"
    );
    assert_eq!(baseline_file(&dir).as_deref(), Some(recorded));
    probe.assert_lock_was_free();

    std::fs::write(&lock, pinned).unwrap();
    let mut cmd = fx.cmd(&["baseline", "--json"]);
    let out = probe
        .attach(cmd.current_dir(&dir))
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-02 §R1\t1\tsrc/a.py\n")
    );
    probe.assert_lock_was_free();
}

/// Replace the vendored todo script with `body` and refresh its checksum
/// in `SHA256SUMS`, so the generated `check.sh` runs it.
fn replace_todo_script(fx: &Fixture, dir: &Path, body: &str) {
    let standards = dir.join("docs/standards");
    let relative = "STD-01-todo-comments/checks/todo-item.sh";
    std::fs::write(standards.join(relative), body).unwrap();
    let digest = ["sha256sum", "shasum"]
        .into_iter()
        .find_map(|program| {
            let mut command = fx.command(program);
            if program == "shasum" {
                command.arg("-a").arg("256");
            }
            let out = command
                .arg(relative)
                .current_dir(&standards)
                .output_with_deadline()
                .ok()?;
            out.status
                .success()
                .then(|| {
                    text(&out.stdout)
                        .split_whitespace()
                        .next()
                        .map(ToOwned::to_owned)
                })
                .flatten()
        })
        .expect("the host has sha256sum or shasum");
    let sums_path = standards.join("SHA256SUMS");
    let sums = std::fs::read_to_string(&sums_path).unwrap();
    let mut replaced = false;
    let updated: Vec<String> = sums
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            let _old = fields.next();
            let listed = fields.next().unwrap_or_default();
            if listed == relative {
                replaced = true;
                format!("{digest}  {listed}")
            } else {
                line.to_owned()
            }
        })
        .collect();
    assert!(replaced, "{relative} is listed in SHA256SUMS");
    std::fs::write(sums_path, format!("{}\n", updated.join("\n"))).unwrap();
}

/// Run the generated `docs/standards/check.sh` directly in `dir`, returning
/// its exit code, stdout, and stderr.
fn run_script(fx: &Fixture, dir: &Path) -> (Option<i32>, String, String) {
    let out = fx
        .command("sh")
        .current_dir(dir)
        .arg("docs/standards/check.sh")
        .output_with_deadline()
        .unwrap();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

/// Build a POSIX sh check script that emits a finding on stdout, `lines`
/// lines of 1024 `'1'` bytes + newline on stdout, and `lines` lines of
/// 1024 `'2'` bytes + newline on stderr, then exits 1.
fn split_stream_overflow_script(lines_per_stream: usize) -> String {
    format!(
        "#!/bin/sh\n\
         printf 'STD-01 §R1 src/a.rs:1: diagnostic\\n'\n\
         awk 'BEGIN {{ s = \"11111111\"; for (i = 0; i < 7; i++) s = s s; for (i = 0; i < {lines_per_stream}; i++) print s }}'\n\
         awk 'BEGIN {{ s = \"22222222\"; for (i = 0; i < 7; i++) s = s s; for (i = 0; i < {lines_per_stream}; i++) print s }}' >&2\n\
         exit 1\n"
    )
}

/// Only stdout findings count in `baseline`: the same finding on stdout,
/// on stderr with exit 0, and on both. A stderr-only finding neither
/// admits a new entry nor preserves an existing one, matching the
/// generated `check.sh`, which captures only a script's stdout.
#[test]
fn baseline_counts_only_stdout_findings() {
    let cases = [
        (
            "stdout",
            "#!/bin/sh\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n'\nexit 1\n",
            Some("STD-01 §R1\t1\tsrc/a.rs\n"),
        ),
        (
            "stderr",
            "#!/bin/sh\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n' >&2\nexit 0\n",
            None,
        ),
        (
            "both",
            "#!/bin/sh\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n'\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n' >&2\nexit 1\n",
            Some("STD-01 §R1\t1\tsrc/a.rs\n"),
        ),
    ];
    for (name, script, expected) in cases {
        let fx = Fixture::new();
        let canon = canon(&fx);
        let dir = adopter(&fx, &canon, true);
        replace_todo_script(&fx, &dir, script);

        // `--admit` writes an entry only for a stdout finding.
        let (code, written, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);
        assert_eq!(code, Some(0), "{name}: {error}");
        assert_eq!(
            baseline_file(&dir).as_deref(),
            expected,
            "{name}: {written}"
        );
        if expected.is_some() {
            assert_eq!(
                written["entries"],
                json!([{"rule": "STD-01 §R1", "path": "src/a.rs", "count": 1, "was": null}]),
                "{name}: {written}"
            );
        } else {
            assert_eq!(written["entries"], json!([]), "{name}: {written}");
        }
        // Verify generated check.sh agrees with the written or absent baseline.
        let (script_code, stdout, stderr) = run_script(&fx, &dir);
        assert_eq!(script_code, Some(0), "{name} after admit: {stdout}{stderr}");

        // A plain rewrite preserves an entry only for a stdout finding.
        std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t1\tsrc/a.rs\n").unwrap();
        let (code, _, error) = json_in(&fx, &dir, &["baseline"]);
        assert_eq!(code, Some(0), "{name}: {error}");
        assert_eq!(baseline_file(&dir).as_deref(), expected, "{name} preserved");
        let (script_code, stdout, stderr) = run_script(&fx, &dir);
        assert_eq!(
            script_code,
            Some(0),
            "{name} after rewrite: {stdout}{stderr}"
        );
    }
}

/// Combined stdout + stderr past 1 MiB (615035 + 615000 bytes) refuses
/// `baseline` and `baseline --admit` as `check_output_cut` without creating
/// or modifying `canon.baseline`; 500 lines per stream stays under budget.
#[test]
fn baseline_refuses_combined_stdout_and_stderr_past_one_mib() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = adopter(&fx, &canon, true);

    replace_todo_script(&fx, &dir, &split_stream_overflow_script(600));
    let (code, _, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);
    assert_eq!(code, Some(1), "absent baseline admit: {error}");
    assert_eq!(error["code"], "check_output_cut", "{error}");
    assert_eq!(baseline_file(&dir), None, "must not create baseline on cut");

    let existing = "STD-01 §R1\t5\tsrc/a.rs\n";
    std::fs::write(dir.join("canon.baseline"), existing).unwrap();
    for args in [
        &["baseline"][..],
        &["baseline", "--admit", "STD-01 §R1"][..],
    ] {
        let (code, _, error) = json_in(&fx, &dir, args);
        assert_eq!(code, Some(1), "{args:?}: {error}");
        assert_eq!(error["code"], "check_output_cut", "{args:?}: {error}");
        assert_eq!(
            baseline_file(&dir).as_deref(),
            Some(existing),
            "{args:?}: existing baseline must be preserved"
        );
    }

    // 500 lines per stream (512535 + 512500 = 1025035 <= 1048576) stays under budget.
    std::fs::remove_file(dir.join("canon.baseline")).unwrap();
    replace_todo_script(&fx, &dir, &split_stream_overflow_script(500));
    let (code, written, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);
    assert_eq!(code, Some(0), "under-budget admit: {error}");
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-01 §R1\t1\tsrc/a.rs\n"),
        "{written}"
    );
    let (script_code, stdout, stderr) = run_script(&fx, &dir);
    assert_eq!(
        script_code,
        Some(0),
        "under-budget check.sh: {stdout}{stderr}"
    );
}

#[test]
fn admit_records_one_deviated_rules_current_counts() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = adopter(&fx, &canon, true);
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t1\tsrc/a.rs\n").unwrap();
    let before = audit_lines(&fx).len();

    let (code, written, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);

    assert_eq!(code, Some(0), "{error}");
    assert_eq!(written["admitted"], "STD-01 §R1");
    assert_eq!(
        written["entries"],
        json!([
            {"rule": "STD-01 §R1", "path": "src/a.rs", "count": 2, "was": 1},
            {"rule": "STD-01 §R1", "path": "src/b.rs", "count": 1, "was": null}
        ])
    );
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n")
    );
    assert_eq!(audit_lines(&fx).len(), before + 2);
    let checked = run_in(&fx, &dir, &["check"]);
    assert_eq!(checked.status.code(), Some(0), "{}", text(&checked.stderr));
}

#[test]
#[cfg(target_os = "linux")]
fn admit_refuses_unrepresentable_paths_without_mutating_the_baseline() {
    let fx = Fixture::new();
    let canon = fx.canon("canon");
    std::fs::write(
        canon.join("standards/STD-01-todo-comments/checks/todo-item.sh"),
        "#!/bin/sh\nprintf 'STD-01 §R1 src/a.rs: one\\nSTD-01 §R1 src/a.rs: two\\nSTD-01 §R1 src/b.rs: three\\n'\ncat finding.txt\nexit 1\n",
    ).unwrap();
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    fx.serve(URL, &canon);
    let dir = adopter(&fx, &canon, true);
    let original = "STD-01 §R1\t1\tsrc/a.rs\n";
    for path in ["src/a\tb.rs", "src/a\rb.rs", ""] {
        for existing in [false, true] {
            let baseline = dir.join("canon.baseline");
            if existing {
                std::fs::write(&baseline, original).unwrap();
            } else if baseline.exists() {
                std::fs::remove_file(&baseline).unwrap();
            }
            std::fs::write(
                dir.join("finding.txt"),
                format!("STD-01 §R1 {path}: message\n"),
            )
            .unwrap();
            let before = audit_lines(&fx).len();
            let (code, _, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);
            assert_eq!(code, Some(1), "path {path:?}: {error}");
            assert_eq!(error["code"], "baseline_path_unrepresentable");
            assert_eq!(baseline_file(&dir).as_deref(), existing.then_some(original));
            let audit = audit_lines(&fx);
            assert_eq!(audit.len(), before + 2);
            assert_eq!(audit.last().unwrap()["status"], "failure");
            std::fs::write(dir.join("finding.txt"), "").unwrap();
            let (code, written, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);
            assert_eq!(code, Some(0), "{error}");
            assert_eq!(written["entries"][0]["count"], 2);
            assert_eq!(written["entries"][1]["count"], 1);
            assert_eq!(
                baseline_file(&dir).as_deref(),
                Some("STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n")
            );
            let (code, _, error) = json_in(&fx, &dir, &["baseline"]);
            assert_eq!(code, Some(0), "subsequent read: {error}");
        }
    }
}

/// The SHA-256 of `relative`, which is inside `dir`, from `sha256sum` or `shasum`.
fn file_sha256(fx: &Fixture, dir: &Path, relative: &str) -> String {
    ["sha256sum", "shasum"]
        .into_iter()
        .find_map(|program| {
            let mut command = fx.command(program);
            if program == "shasum" {
                command.arg("-a").arg("256");
            }
            let out = command
                .arg(relative)
                .current_dir(dir)
                .output_with_deadline()
                .ok()?;
            out.status.success().then(|| {
                text(&out.stdout)
                    .split_whitespace()
                    .next()
                    .map(ToOwned::to_owned)
            })?
        })
        .expect("the host has sha256sum or shasum")
}

/// Replace the `SHA256SUMS` digest of `relative` with the file's current one.
fn replace_listed_digest(fx: &Fixture, standards: &Path, relative: &str) {
    let digest = file_sha256(fx, standards, relative);
    let sums_path = standards.join("SHA256SUMS");
    let sums = std::fs::read_to_string(&sums_path).unwrap();
    let mut replaced = false;
    let updated: Vec<String> = sums
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            let _old = fields.next();
            let listed = fields.next().unwrap_or_default();
            if listed == relative {
                replaced = true;
                format!("{digest}  {listed}")
            } else {
                line.to_owned()
            }
        })
        .collect();
    assert!(replaced, "{relative} is listed in SHA256SUMS");
    std::fs::write(sums_path, format!("{}\n", updated.join("\n"))).unwrap();
}

/// Record `[renumbering].until` on the vendored format 2 lock and refresh
/// the digests `check.sh` verifies, so a later admit still runs the scripts.
fn set_reissued_until(fx: &Fixture, dir: &Path, until: &str) {
    let standards = dir.join("docs/standards");
    let lock_path = standards.join("canon.lock");
    let old_digest = file_sha256(fx, &standards, "canon.lock");
    let mut lock = std::fs::read_to_string(&lock_path).unwrap();
    assert!(
        !lock.contains("[renumbering]"),
        "the synced lock already renumbers: {lock}"
    );
    let section = format!(
        "\n[renumbering]\ndate = \"2027-01-14\"\nmap = {{ \"STD-09\" = \"STD-02\" }}\n\
         until = {{ {until} }}\n"
    );
    if let Some(at) = lock.find("\n[[standard]]") {
        lock.insert_str(at, &section);
    } else {
        lock.push_str(&section);
    }
    std::fs::write(&lock_path, lock).unwrap();
    let check_path = standards.join("check.sh");
    let check = std::fs::read_to_string(&check_path).unwrap();
    assert!(
        check.contains(&old_digest),
        "check.sh does not pin the lock digest {old_digest}"
    );
    let new_digest = file_sha256(fx, &standards, "canon.lock");
    std::fs::write(check_path, check.replace(&old_digest, &new_digest)).unwrap();
    replace_listed_digest(fx, &standards, "canon.lock");
    replace_listed_digest(fx, &standards, "check.sh");
}

/// Point the format 2 adopter's one deviation at `rule`.
fn deviate_on(dir: &Path, rule: &str) {
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "[adopt]\nformat = 2\nprofile = []\ncanon = \"{URL}\"\nstandards = [\"STD-02\"]\n\n\
             [[adopt.deviation]]\nrule = \"{rule}\"\ndecision = \"docs/decisions.md\"\n"
        ),
    )
    .unwrap();
}

#[test]
fn admit_refuses_a_retired_holders_deviation_and_accepts_the_live_rules() {
    let fx = Fixture::new();
    let dir = adopter_format_two(&fx);
    set_reissued_until(&fx, &dir, "\"STD-02\" = 4");
    for rule in ["STD-02@4 §R1", "STD-02@2 §R1"] {
        deviate_on(&dir, rule);
        let baseline = dir.join("canon.baseline");
        if baseline.exists() {
            std::fs::remove_file(&baseline).unwrap();
        }
        let (code, _, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-02 §R1"]);
        assert_eq!(code, Some(1), "{rule}: {error}");
        assert_eq!(error["code"], "deviation_missing", "{rule}: {error}");
        assert_eq!(baseline_file(&dir), None, "{rule} wrote a baseline");
    }
    deviate_on(&dir, "STD-02@5 §R1");
    let (code, written, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-02 §R1"]);
    assert_eq!(code, Some(0), "v > until: {error}");
    assert_eq!(written["admitted"], "STD-02 §R1");
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-02 §R1\t1\tsrc/a.py\n")
    );

    // An unversioned deviation covers the live rule in the matcher, and the
    // declaration still refuses it: a deviation must name a version.
    deviate_on(&dir, "STD-02 §R1");
    std::fs::remove_file(dir.join("canon.baseline")).unwrap();
    let (code, _, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-02 §R1"]);
    assert_eq!(code, Some(1), "unversioned: {error}");
    assert_eq!(error["code"], "deviation_invalid", "{error}");
    assert_eq!(baseline_file(&dir), None);

    // A second canon in the same fixture reuses `elsewhere("canon-two")`, which
    // is already committed, so this case gets its own fixture.
    let other_fx = Fixture::new();
    let other = adopter_format_two(&other_fx);
    set_reissued_until(&other_fx, &other, "\"STD-08\" = 4");
    deviate_on(&other, "STD-02@1 §R1");
    let (code, written, error) = json_in(&other_fx, &other, &["baseline", "--admit", "STD-02 §R1"]);
    assert_eq!(code, Some(0), "non-reissued: {error}");
    assert_eq!(written["admitted"], "STD-02 §R1");
    assert_eq!(
        baseline_file(&other).as_deref(),
        Some("STD-02 §R1\t1\tsrc/a.py\n")
    );
}

#[test]
fn an_oversized_lock_records_no_reissued_until_in_baseline() {
    let fx = Fixture::new();
    let dir = adopter_format_two(&fx);
    // Start with a valid format 2 lock containing `[renumbering].until`, padded
    // past the 4 MiB read cap with TOML comments, and refresh the digests so
    // `check.sh` runs cleanly.
    set_reissued_until(&fx, &dir, "\"STD-02\" = 4");
    let standards = dir.join("docs/standards");
    let lock_path = standards.join("canon.lock");
    let old_digest = file_sha256(&fx, &standards, "canon.lock");
    let mut lock = std::fs::read_to_string(&lock_path).unwrap();
    let padding_line = format!("# {}\n", "p".repeat(126));
    while lock.len() <= 4 * 1024 * 1024 {
        lock.push_str(&padding_line);
    }
    std::fs::write(&lock_path, lock).unwrap();
    let new_digest = file_sha256(&fx, &standards, "canon.lock");
    let check_path = standards.join("check.sh");
    let check = std::fs::read_to_string(&check_path).unwrap();
    assert!(check.contains(&old_digest), "check.sh pins the lock digest");
    std::fs::write(check_path, check.replace(&old_digest, &new_digest)).unwrap();
    replace_listed_digest(&fx, &standards, "canon.lock");
    replace_listed_digest(&fx, &standards, "check.sh");

    // Plain `baseline` skips `reissued_until`, runs `check.sh`, and lowers the baseline.
    std::fs::write(dir.join("canon.baseline"), "STD-02 §R1\t3\tsrc/a.py\n").unwrap();
    let (code, written, error) = json_in(&fx, &dir, &["baseline"]);
    assert_eq!(code, Some(0), "plain baseline: {error}");
    assert_eq!(written["changed"], true);
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-02 §R1\t1\tsrc/a.py\n")
    );

    // `--admit` with a deviation at or below `until` still admits the live rule
    // because an oversized lock records no `until`.
    deviate_on(&dir, "STD-02@4 §R1");
    std::fs::remove_file(dir.join("canon.baseline")).unwrap();
    let (code, written, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-02 §R1"]);
    assert_eq!(code, Some(0), "admit with oversized lock: {error}");
    assert_eq!(written["admitted"], "STD-02 §R1");
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-02 §R1\t1\tsrc/a.py\n")
    );

    // `--admit` without any deviation still refuses as `deviation_missing`, not `file_too_large`.
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\nformat = 2\nprofile = []\ncanon = \"{URL}\"\nstandards = [\"STD-02\"]\n"),
    )
    .unwrap();
    std::fs::remove_file(dir.join("canon.baseline")).unwrap();
    let (code, _, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-02 §R1"]);
    assert_eq!(code, Some(1), "undeviated admit: {error}");
    assert_eq!(error["code"], "deviation_missing", "{error}");
    assert_eq!(baseline_file(&dir), None);

    // With an unpatched oversized lock, plain `baseline` delegates to `check.sh`
    // and reports lock integrity (`check_failed`), never `file_too_large`.
    std::fs::write(&lock_path, vec![b'x'; 4 * 1024 * 1024 + 1]).unwrap();
    let existing = "STD-02 §R1\t3\tsrc/a.py\n";
    std::fs::write(dir.join("canon.baseline"), existing).unwrap();
    let (code, _, error) = json_in(&fx, &dir, &["baseline"]);
    assert_eq!(code, Some(1), "unpatched lock plain baseline: {error}");
    assert_eq!(error["code"], "check_failed", "{error}");
    assert_eq!(baseline_file(&dir).as_deref(), Some(existing));
}

#[test]
fn admit_refuses_a_rule_with_no_deviation_or_not_a_rule_and_writes_nothing() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = adopter(&fx, &canon, false);
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t1\tsrc/a.rs\n").unwrap();
    let before = tree(&dir);

    let (no_deviation, _, refused) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);
    let (not_a_rule, _, invalid) = json_in(&fx, &dir, &["baseline", "--admit", "R1"]);

    assert_eq!(no_deviation, Some(1), "{refused}");
    assert_eq!(refused["code"], "deviation_missing");
    assert_eq!(not_a_rule, Some(2), "{invalid}");
    assert_eq!(invalid["code"], "rule_invalid");
    assert_eq!(tree(&dir), before, "a refused baseline wrote");
    let lines = audit_lines(&fx);
    let last = lines.last().unwrap();
    assert_eq!(last["command"], "baseline", "{last}");
}

#[test]
fn baseline_takes_the_repositorys_lock_to_write() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = adopter(&fx, &canon, false);
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t5\tsrc/a.rs\n").unwrap();

    let held = std::fs::File::open(&dir).unwrap();
    held.lock_shared().unwrap();
    let (code, _, error) = json_in(&fx, &dir, &["baseline"]);
    held.unlock().unwrap();

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "concurrent_edit");
    assert_eq!(
        baseline_file(&dir).as_deref(),
        Some("STD-01 §R1\t5\tsrc/a.rs\n"),
        "nothing was written while another held the lock"
    );
}

/// [`adopter`] with a deviation and a baseline matching its findings, all
/// committed: the base the working tree is compared with.
fn committed(fx: &Fixture, canon: &Path) -> PathBuf {
    let dir = adopter(fx, canon, true);
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    fx.git(&dir, &["init", "-q", "-b", "main"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "adopt"]);
    dir
}

#[test]
fn check_base_refuses_an_entry_new_or_raised_while_the_pin_is_unchanged() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = committed(&fx, &canon);
    std::fs::write(
        dir.join("src/a.rs"),
        "// TODO one\n// TODO two\n// TODO 3\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/c.rs"), "// TODO four\n").unwrap();
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t3\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\nSTD-01 §R1\t1\tsrc/c.rs\n",
    )
    .unwrap();

    let (plain, _, plain_error) = json_in(&fx, &dir, &["check"]);
    let (code, payload, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);

    assert_eq!(
        plain,
        Some(0),
        "check.sh alone passes a raised entry: {plain_error}"
    );
    assert_eq!(code, Some(1), "{error}");
    assert_eq!(payload, Value::Null, "refused before the script runs");
    assert_eq!(error["code"], "baseline_raised");
    let message = error.to_string();
    assert!(
        message.contains("STD-01 §R1 src/a.rs 3 (was 2)"),
        "{message}"
    );
    assert!(message.contains("STD-01 §R1 src/c.rs 1 (new)"), "{message}");
}

#[test]
fn check_base_refuses_a_raise_across_the_u64_boundary_while_the_pin_is_unchanged() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = committed(&fx, &canon);
    let commit_baseline = |text: &str, message: &str| {
        std::fs::write(dir.join("canon.baseline"), text).unwrap();
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", message]);
    };
    commit_baseline(
        "STD-01 §R1\t18446744073709551615\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
        "max base",
    );
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t18446744073709551616\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    let (code, payload, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);
    assert_eq!(code, Some(1), "{error}");
    assert_eq!(payload, Value::Null, "refused before the script runs");
    assert_eq!(error["code"], "baseline_raised");
    assert!(
        error
            .to_string()
            .contains("18446744073709551616 (was 18446744073709551615)"),
        "{error}"
    );

    commit_baseline(
        "STD-01 §R1\t18446744073709551616\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
        "past max base",
    );
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t18446744073709551617\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    let (code, payload, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);
    assert_eq!(code, Some(1), "{error}");
    assert_eq!(payload, Value::Null, "refused before the script runs");
    assert_eq!(error["code"], "baseline_raised");
    assert!(
        error
            .to_string()
            .contains("18446744073709551617 (was 18446744073709551616)"),
        "{error}"
    );

    // Equal and lowered counts across the boundary pass.
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t18446744073709551616\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    let (code, _, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);
    assert_eq!(code, Some(0), "equal past max: {error}");
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t18446744073709551615\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    let (code, _, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);
    assert_eq!(code, Some(0), "lowered to max: {error}");
}

#[test]
fn check_base_passes_a_lowered_baseline_and_says_what_it_compared() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = committed(&fx, &canon);
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n").unwrap();
    let (lowered, _, error) = json_in(&fx, &dir, &["baseline"]);
    assert_eq!(lowered, Some(0), "{error}");

    let (code, payload, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);
    let (plain, unbased, _) = json_in(&fx, &dir, &["check"]);

    assert_eq!(code, Some(0), "{error}");
    assert_eq!(payload["base"]["rev"], "HEAD");
    assert_eq!(payload["base"]["commit"].as_str().unwrap().len(), 40);
    assert_eq!(payload["base"]["admitted"], json!([]));
    assert_eq!(plain, Some(0));
    assert_eq!(unbased["base"], Value::Null);
}

#[test]
fn check_base_admits_an_entry_raised_by_a_sync_that_moved_its_pin() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = committed(&fx, &canon);
    let script = canon.join("standards/STD-01-todo-comments/checks/todo-item.sh");
    let source = std::fs::read_to_string(&script).unwrap();
    std::fs::write(
        &script,
        source.replace("grep -rn 'TODO' src", "grep -rn 'TODO\\|FIXME' src"),
    )
    .unwrap();
    fx.git(&canon, &["commit", "-q", "-am", "stricter script"]);
    let synced = run_in(&fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n// TODO two\n// FIXME\n").unwrap();
    let (admitted, _, error) = json_in(&fx, &dir, &["baseline", "--admit", "STD-01 §R1"]);
    assert_eq!(admitted, Some(0), "{error}");

    let (code, payload, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);

    assert_eq!(code, Some(0), "{error}");
    assert_eq!(
        payload["base"]["admitted"],
        json!([{"rule": "STD-01 §R1", "path": "src/a.rs", "count": 3, "was": 2}])
    );
}

#[test]
fn check_base_refuses_a_rev_it_cannot_read() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = committed(&fx, &canon);

    let (unknown, payload, error) = json_in(&fx, &dir, &["check", "--base", "no-such-branch"]);

    assert_eq!(unknown, Some(1), "{error}");
    assert_eq!(payload, Value::Null);
    assert_eq!(error["code"], "rev_unknown");
}

#[test]
fn check_base_refuses_a_base_lock_it_cannot_parse() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = committed(&fx, &canon);
    std::fs::write(
        dir.join("docs/standards/canon.lock"),
        "this is not a lock\n",
    )
    .unwrap();
    fx.git(&dir, &["commit", "-q", "-am", "break the lock"]);

    let (code, payload, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(payload, Value::Null, "refused before the script runs");
    assert_eq!(error["code"], "base_unreadable");
    assert!(error.to_string().contains("canon.lock"), "{error}");
}

#[test]
fn check_base_refuses_where_there_is_no_repository() {
    let fx = Fixture::new();
    let canon = canon(&fx);
    let dir = adopter(&fx, &canon, false);

    let (code, payload, error) = json_in(&fx, &dir, &["check", "--base", "HEAD"]);

    assert_ne!(code, Some(0), "{error}");
    assert_eq!(payload, Value::Null);
    assert!(error["code"].is_string(), "{error}");
}

#[test]
fn baseline_refuses_non_regular_inputs_without_visiting_descendants() {
    use std::os::unix::fs::PermissionsExt as _;

    for file in ["canon.toml", "canon.baseline"] {
        let fx = Fixture::new();
        let source = canon(&fx);
        let dir = adopter(&fx, &source, false);
        let path = dir.join(file);
        if path.exists() {
            std::fs::remove_file(&path).unwrap();
        }
        let closed = path.join("closed");
        std::fs::create_dir_all(&closed).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
        let (code, payload, error) = json_in(&fx, &dir, &["baseline"]);
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(code, Some(1), "{file}: {error}");
        assert_eq!(payload, Value::Null);
        assert_eq!(error["code"], "path_not_regular", "{error}");
        assert!(error.to_string().contains(file), "{error}");
        assert!(!error.to_string().contains("closed"), "{error}");
    }
}

#[test]
fn baseline_refuses_a_stray_name_that_is_not_plain_as_check_reports_it() {
    let fx = Fixture::new();
    let source = canon(&fx);
    let dir = adopter(&fx, &source, false);
    for name in ["back\\slash.md", "tab\tname.md"] {
        let stray = dir.join("docs/standards").join(name);
        std::fs::write(&stray, "stray\n").unwrap();
        let (code, payload, error) = json_in(&fx, &dir, &["baseline"]);
        std::fs::remove_file(&stray).unwrap();
        assert_eq!(code, Some(1), "{name:?}: {error}");
        assert_eq!(payload, Value::Null);
        assert_eq!(error["code"], "check_failed", "{name:?}: {error}");
        let message = error["error"].as_str().unwrap();
        assert!(message.contains("is not listed in SHA256SUMS"), "{message}");
    }
}
