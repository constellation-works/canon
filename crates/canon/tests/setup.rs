//! `canon setup` through the built binary: it installs the plugin's skill
//! file for file for each provider whose home exists, keeps a receipt, updates
//! only what it wrote, preserves an edit or a link, removes only what it
//! installed, leaves a provider whose own plugin holds canon, and refuses
//! when no provider can install. An update and the removal of a file that
//! no longer ships need a receipt from another version, so the core's
//! setup tests seed one.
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
    reason = "a test reads what the binary wrote and sets a directory's mode"
)]

mod support;

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use support::Fixture;

/// The plugin tree the binary embeds.
const PLUGIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugin");

/// Every file under `dir`, relative to it, with its bytes; empty when `dir`
/// is missing.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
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

/// A provider home under the fixture's home, created `0755`.
fn home(fx: &Fixture, name: &str) -> PathBuf {
    let dir = fx.home().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    set_mode(&fx.home(), 0o755);
    set_mode(&dir, 0o755);
    dir
}

#[cfg(unix)]
fn set_mode(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn set_mode(_dir: &Path, _mode: u32) {}

/// `canon setup <args> --json`, its exit code and its payload or error.
fn setup(fx: &Fixture, args: &[&str]) -> (Option<i32>, Value) {
    let mut all = vec!["setup"];
    all.extend_from_slice(args);
    all.push("--json");
    let out = fx.run(&all);
    let stream = if out.status.success() {
        &out.stdout
    } else {
        &out.stderr
    };
    let value = serde_json::from_slice(stream)
        .unwrap_or_else(|err| panic!("{err}: {}", support::text(stream)));
    (out.status.code(), value)
}

/// Each file's status for `provider` in a payload, by path.
fn statuses(payload: &Value, provider: &str) -> BTreeMap<String, String> {
    payload["providers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["provider"] == provider)
        .flat_map(|entry| entry["files"].as_array().unwrap().iter())
        .map(|file| {
            (
                file["path"].as_str().unwrap().to_owned(),
                file["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn it_installs_the_plugins_skill_file_for_file_for_each_provider_present() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    home(&fx, ".codex");
    let gemini = home(&fx, ".gemini");
    let (code, payload) = setup(&fx, &[]);
    assert_eq!(code, Some(0), "{payload}");
    let skill = files(&Path::new(PLUGIN).join("skills/canon"));
    assert_eq!(files(&claude.join("skills/canon")), skill);
    assert_eq!(files(&fx.home().join(".agents/skills/canon")), skill);
    let antigravity = gemini.join("config/plugins/canon");
    assert_eq!(files(&antigravity.join("skills/canon")), skill);
    for manifest in ["plugin.json", "mcp.json", "assets/logo.svg"] {
        assert_eq!(
            std::fs::read(antigravity.join(manifest)).unwrap(),
            std::fs::read(Path::new(PLUGIN).join(manifest)).unwrap()
        );
    }
    let next: Vec<&str> = payload["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step.as_str().unwrap())
        .collect();
    assert!(
        next.contains(&"claude mcp add --scope user canon -- canon mcp"),
        "{payload}"
    );
    assert!(
        next.contains(&"codex mcp add canon -- canon mcp"),
        "{payload}"
    );
    // It never edits another program's configuration.
    assert!(!fx.home().join(".claude.json").exists());
    assert!(!fx.home().join(".codex/config.toml").exists());
}

#[cfg(unix)]
#[test]
fn a_provider_failure_after_handling_files_is_named_in_table_output() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    home(&fx, ".codex");
    let claude_skill = claude.join("skills/canon");
    let claude_references = claude_skill.join("references");
    std::fs::create_dir_all(&claude_references).unwrap();
    set_mode(claude_skill.parent().unwrap(), 0o755);
    set_mode(&claude_references, 0o555);

    let out = fx.run(&[
        "setup",
        "--provider",
        "claude",
        "--provider",
        "codex",
        "--format",
        "table",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    assert!(claude_skill.join("evals/cases.md").is_file());
    assert!(
        fx.home()
            .join(".agents/skills/canon/evals/cases.md")
            .is_file()
    );

    let table = support::text(&out.stdout);
    let skipped_row = table
        .lines()
        .find(|line| line.contains("claude") && line.contains("skipped"));
    assert!(
        skipped_row.is_some_and(|line| line.contains("Permission denied")),
        "expected a skipped claude row with the write failure reason:\n{table}"
    );
    let handled_row = table
        .lines()
        .find(|line| line.contains("claude") && line.contains("evals/cases.md"));
    assert!(
        handled_row.is_some_and(|line| line.contains("created")),
        "expected the already handled claude file in the table:\n{table}"
    );
}

#[cfg(unix)]
#[test]
fn removal_orders_reports_after_failed_codex_recovery() {
    for format in ["json", "table"] {
        let fx = Fixture::new();
        home(&fx, ".claude");
        home(&fx, ".codex");
        assert_eq!(setup(&fx, &["--provider", "claude"]).0, Some(0));
        let locked = fx.home().join(".agents/skills/canon/references");
        std::fs::create_dir_all(&locked).unwrap();
        set_mode(&fx.home().join(".agents"), 0o755);
        set_mode(locked.parent().unwrap().parent().unwrap(), 0o755);
        set_mode(locked.parent().unwrap(), 0o755);
        set_mode(&locked, 0o555);
        let (code, error) = setup(&fx, &["--provider", "codex"]);
        assert_ne!(code, Some(0), "{error}");
        let out = fx.run(&["setup", "--remove", "--format", format]);
        assert!(out.status.success(), "{}", support::text(&out.stderr));
        let text = support::text(&out.stdout);
        if format == "json" {
            let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(payload["providers"][0]["provider"], "claude");
            assert_eq!(payload["providers"][0]["state"], "removed");
            assert_eq!(payload["providers"][1]["provider"], "codex");
            assert_eq!(payload["providers"][1]["state"], "skipped");
            assert!(
                payload["providers"][1]["reason"]
                    .as_str()
                    .unwrap()
                    .contains("Permission denied")
            );
        } else {
            let claude = text
                .lines()
                .position(|line| line.contains("claude") && line.contains("removed"))
                .unwrap();
            let codex = text
                .lines()
                .position(|line| {
                    line.contains("codex")
                        && line.contains("skipped")
                        && line.contains("Permission denied")
                })
                .unwrap();
            assert!(claude < codex, "{text}");
        }
        set_mode(&locked, 0o755);
    }
}

#[test]
fn a_rerun_keeps_what_ships_and_preserves_an_edit_and_remove_leaves_it() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    assert_eq!(setup(&fx, &[]).0, Some(0));
    let edited = claude.join("skills/canon/SKILL.md");
    std::fs::write(&edited, "my own skill\n").unwrap();
    let (code, again) = setup(&fx, &[]);
    assert_eq!(code, Some(0), "{again}");
    let status = statuses(&again, "claude");
    assert_eq!(status["skills/canon/SKILL.md"], "preserved");
    assert_eq!(status["skills/canon/references/amend.md"], "unchanged");
    let (code, removed) = setup(&fx, &["--remove"]);
    assert_eq!(code, Some(0), "{removed}");
    let status = statuses(&removed, "claude");
    assert_eq!(status["skills/canon/SKILL.md"], "preserved");
    assert_eq!(status["skills/canon/references/amend.md"], "removed");
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "my own skill\n");
    assert_eq!(
        files(&claude.join("skills/canon"))
            .into_keys()
            .collect::<Vec<_>>(),
        vec!["SKILL.md".to_owned()]
    );
    // The receipt still holds the preserved file, so a second removal
    // preserves it again and removes nothing else.
    let (_, twice) = setup(&fx, &["--remove"]);
    assert_eq!(statuses(&twice, "claude").len(), 1, "{twice}");
}

#[test]
fn a_file_setup_did_not_write_is_preserved() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    let theirs = claude.join("skills/canon/SKILL.md");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    set_mode(theirs.parent().unwrap().parent().unwrap(), 0o755);
    set_mode(theirs.parent().unwrap(), 0o755);
    std::fs::write(&theirs, "someone else's\n").unwrap();
    let (code, payload) = setup(&fx, &[]);
    assert_eq!(code, Some(0), "{payload}");
    assert_eq!(
        statuses(&payload, "claude")["skills/canon/SKILL.md"],
        "preserved"
    );
    let (code, removed) = setup(&fx, &["--remove"]);
    assert_eq!(code, Some(0), "{removed}");
    assert!(!statuses(&removed, "claude").contains_key("skills/canon/SKILL.md"));
    assert_eq!(
        std::fs::read_to_string(&theirs).unwrap(),
        "someone else's\n"
    );
}

#[test]
fn a_provider_whose_plugin_holds_canon_is_skipped() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    home(&fx, ".codex");
    std::fs::create_dir_all(claude.join("plugins")).unwrap();
    std::fs::write(
        claude.join("plugins/installed_plugins.json"),
        r#"{"plugins": {"canon@canon-local": []}}"#,
    )
    .unwrap();
    let (code, payload) = setup(&fx, &[]);
    assert_eq!(code, Some(0), "{payload}");
    let entry = payload["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["provider"] == "claude")
        .unwrap()
        .clone();
    assert_eq!(entry["state"], "skipped", "{payload}");
    assert!(!claude.join("skills/canon").exists());
    assert!(fx.home().join(".agents/skills/canon/SKILL.md").is_file());
}

#[test]
fn it_refuses_when_no_provider_can_install() {
    let fx = Fixture::new();
    let (code, error) = setup(&fx, &[]);
    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "no_provider");
    let hint = error["hint"].as_str().expect("no_provider carries a hint");
    for expected in [
        "~/.claude",
        "~/.codex",
        "~/.gemini",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
    ] {
        assert!(hint.contains(expected), "{expected} missing from {hint}");
    }
    let plain = fx.run(&["setup"]);
    assert_eq!(plain.status.code(), Some(1));
    assert!(
        support::text(&plain.stderr).contains(&format!("hint: {hint}")),
        "{}",
        support::text(&plain.stderr)
    );
    let (code, error) = setup(&fx, &["--provider", "codex"]);
    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "setup_conflict");
    assert!(!fx.home().join(".agents").exists());
}

#[cfg(unix)]
#[test]
fn setup_table_keeps_path_visible_on_an_80_column_terminal() {
    use support::CommandDeadline as _;
    let fx = Fixture::new();
    home(&fx, ".claude");
    let gemini = home(&fx, ".gemini");
    assert_eq!(setup(&fx, &[]).0, Some(0));
    // Edit a managed file so the rerun also renders a non-empty REASON column.
    let edited = gemini.join("config/plugins/canon/skills/canon/SKILL.md");
    std::fs::write(&edited, "custom skill\n").unwrap();

    let script = r#"
import fcntl, json, os, pty, select, struct, subprocess, sys, termios
bin_path, root = sys.argv[1], sys.argv[2]
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
err_r, err_w = os.pipe()
env = dict(os.environ, NO_COLOR="1")
proc = subprocess.Popen(
    [bin_path, "--root", root, "setup"],
    stdin=subprocess.DEVNULL,
    stdout=slave,
    stderr=err_w,
    env=env,
)
os.close(slave)
os.close(err_w)
out = bytearray()
err = bytearray()
open_fds = {master: out, err_r: err}
while open_fds:
    ready, _, _ = select.select(list(open_fds), [], [], 30)
    if not ready:
        proc.kill()
        raise SystemExit("timed out reading pty")
    for fd in ready:
        try:
            chunk = os.read(fd, 4096)
        except OSError:
            chunk = b""
        if not chunk:
            os.close(fd)
            del open_fds[fd]
        else:
            open_fds[fd].extend(chunk)
code = proc.wait(timeout=30)
print(json.dumps({
    "code": code,
    "stdout": out.decode("utf-8", errors="replace"),
    "stderr": err.decode("utf-8", errors="replace"),
}))
"#;
    let out = fx
        .command("python3")
        .args(["-I", "-c", script, support::BIN])
        .arg(fx.root())
        .output_with_deadline()
        .unwrap();
    assert!(out.status.success(), "{}", support::text(&out.stderr));
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["code"], 0, "{result}");
    let stdout = result["stdout"].as_str().unwrap();
    let stderr = result["stderr"].as_str().unwrap();
    assert!(
        !stderr.contains("left out to fit the terminal"),
        "expected PATH and REASON to stay visible:\n{stderr}\n{stdout}"
    );
    let header = stdout.lines().next().unwrap_or_default();
    assert!(header.contains("PATH"), "header missing PATH:\n{stdout}");
    assert!(
        header.contains("REASON"),
        "header missing REASON:\n{stdout}"
    );
    assert!(
        stdout.lines().any(|line| line.contains("config/plugins/")),
        "expected Antigravity path in table:\n{stdout}"
    );
    for line in stdout.lines() {
        let line = line.trim_end_matches('\r');
        assert!(
            line.chars().count() <= 80,
            "line exceeded 80 columns ({}): {line:?}",
            line.chars().count()
        );
    }
}

#[cfg(unix)]
#[test]
fn a_home_others_can_write_to_is_refused() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    set_mode(&claude, 0o777);
    let (code, error) = setup(&fx, &[]);
    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "setup_conflict");
    assert!(!claude.join("skills").exists());
}

#[test]
fn setup_is_audited() {
    let fx = Fixture::new();
    home(&fx, ".claude");
    assert_eq!(setup(&fx, &[]).0, Some(0));
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["command"], "setup", "{line}");
}

#[cfg(unix)]
#[test]
fn a_symlinked_file_or_directory_is_preserved() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    let elsewhere = fx.home().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("mine.md"), "mine\n").unwrap();
    let skill = claude.join("skills/canon");
    std::fs::create_dir_all(&skill).unwrap();
    set_mode(skill.parent().unwrap(), 0o755);
    set_mode(&skill, 0o755);
    std::os::unix::fs::symlink(elsewhere.join("mine.md"), skill.join("SKILL.md")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, skill.join("references")).unwrap();
    let (code, payload) = setup(&fx, &[]);
    assert_eq!(code, Some(0), "{payload}");
    let status = statuses(&payload, "claude");
    assert_eq!(status["skills/canon/SKILL.md"], "preserved");
    assert_eq!(status["skills/canon/references/amend.md"], "preserved");
    assert_eq!(
        std::fs::read_to_string(elsewhere.join("mine.md")).unwrap(),
        "mine\n"
    );
    assert!(!elsewhere.join("amend.md").exists());
    let (code, removed) = setup(&fx, &["--remove"]);
    assert_eq!(code, Some(0), "{removed}");
    assert!(skill.join("SKILL.md").is_symlink());
    assert!(skill.join("references").is_symlink());
}

#[test]
fn a_file_where_a_directory_belongs_is_preserved_and_named() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    let skill = claude.join("skills/canon");
    std::fs::create_dir_all(&skill).unwrap();
    set_mode(skill.parent().unwrap(), 0o755);
    set_mode(&skill, 0o755);
    std::fs::write(skill.join("references"), "mine\n").unwrap();
    let (code, payload) = setup(&fx, &[]);
    assert_eq!(code, Some(0), "{payload}");
    let status = statuses(&payload, "claude");
    assert_eq!(status["skills/canon/SKILL.md"], "created");
    assert_eq!(status["skills/canon/references/amend.md"], "preserved");
    let said = "skills/canon/references: not a directory";
    assert!(payload.to_string().contains(said), "{payload}");
    assert!(!payload.to_string().contains("not a regular file"));
    assert_eq!(
        std::fs::read_to_string(skill.join("references")).unwrap(),
        "mine\n"
    );
}

/// The shell leaves staged files under its own process id, then becomes
/// `canon`, which so runs as the process that seems to have left them.
#[cfg(unix)]
#[test]
fn staged_files_left_under_the_same_process_id_are_passed_over() {
    use support::CommandDeadline as _;

    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    let skill = claude.join("skills/canon");
    std::fs::create_dir_all(&skill).unwrap();
    set_mode(skill.parent().unwrap(), 0o755);
    set_mode(&skill, 0o755);
    let out = fx
        .command("sh")
        .args([
            "-c",
            "for n in 0 1 2 3 4 5; do echo left >\"$1/.canon-$$-$n.tmp\" || exit 9; done; \
             exec \"$2\" setup --json",
            "sh",
        ])
        .arg(&skill)
        .arg(support::BIN)
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    assert!(skill.join("SKILL.md").is_file());
    let left: Vec<_> = files(&skill)
        .into_iter()
        .filter(|(name, _)| name.starts_with(".canon-"))
        .collect();
    assert_eq!(left.len(), 6, "{left:?}");
    assert!(left.iter().all(|(_, bytes)| bytes == b"left\n"), "{left:?}");
}

#[test]
fn remove_leaves_a_file_setup_did_not_install() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    assert_eq!(setup(&fx, &[]).0, Some(0));
    let theirs = claude.join("skills/canon/notes.md");
    std::fs::write(&theirs, "my notes\n").unwrap();
    let (code, removed) = setup(&fx, &["--remove"]);
    assert_eq!(code, Some(0), "{removed}");
    assert!(!statuses(&removed, "claude").contains_key("skills/canon/notes.md"));
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "my notes\n");
    assert!(!claude.join("skills/canon/SKILL.md").exists());
}

#[cfg(unix)]
#[test]
fn directories_setup_creates_stay_closed_under_a_group_writable_umask() {
    use std::os::unix::fs::PermissionsExt as _;
    use support::CommandDeadline as _;
    let fx = Fixture::new();
    home(&fx, ".claude");
    home(&fx, ".codex");
    home(&fx, ".gemini");
    let under_umask = |args: &[&str]| {
        let mut cmd = fx.command("/bin/sh");
        cmd.args(["-c", "umask 002; exec \"$0\" \"$@\"", support::BIN, "setup"])
            .args(args)
            .arg("--json");
        cmd.output_with_deadline().unwrap()
    };
    let out = under_umask(&[]);
    assert!(out.status.success(), "{}", support::text(&out.stderr));
    for dir in [
        ".claude/skills",
        ".agents",
        ".agents/skills",
        ".gemini/config",
        ".gemini/config/plugins",
    ] {
        let mode = std::fs::metadata(fx.home().join(dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o022, 0, "{dir}: {mode:o}");
    }
    // A rerun and a removal still reach every provider.
    let again = under_umask(&[]);
    assert!(again.status.success(), "{}", support::text(&again.stderr));
    let removed = under_umask(&["--remove"]);
    assert!(
        removed.status.success(),
        "{}",
        support::text(&removed.stderr)
    );
    let payload: Value = serde_json::from_slice(&removed.stdout).unwrap();
    let states: Vec<&str> = payload["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, vec!["removed"; 3], "{payload}");
    assert!(!fx.home().join(".agents/skills/canon").exists());
}

#[test]
fn held_setup_lock_refuses_install_and_remove_without_changing_files() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    assert_eq!(setup(&fx, &[]).0, Some(0));
    std::fs::remove_file(claude.join("skills/canon/SKILL.md")).unwrap();
    let before = files(&claude);
    let lock = std::fs::File::open(fx.root().join("setup.lock")).unwrap();
    lock.try_lock().unwrap();
    for args in [&[][..], &["--remove"][..]] {
        let (code, error) = setup(&fx, args);
        assert_ne!(code, Some(0));
        assert_eq!(error["code"], "concurrent_edit");
        assert_eq!(files(&claude), before);
    }
    // Unrelated store work proceeds while setup.lock is held.
    let filed = fx.ok(&[
        "gap",
        "--canon",
        "house",
        "--rule",
        "STD-02@1 §R1",
        "--text",
        "setup lock does not block store writes",
        "--json",
    ]);
    let item: Value = serde_json::from_slice(&filed.stdout).unwrap();
    let listed = fx.ok(&["inbox", "list", "--canon", "house", "--json"]);
    let list: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["items"][0]["id"], item["id"], "{list}");
    drop(lock);
    assert_eq!(setup(&fx, &[]).0, Some(0));
    assert!(claude.join("skills/canon/SKILL.md").is_file());
    assert_eq!(setup(&fx, &["--remove"]).0, Some(0));
    assert!(files(&claude).is_empty());
}

#[cfg(unix)]
#[test]
fn a_recorded_file_replaced_by_a_symlink_is_preserved_and_other_files_are_removed() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    assert_eq!(setup(&fx, &["--provider", "claude"]).0, Some(0));
    let elsewhere = fx.home().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let target = elsewhere.join("mine.md");
    std::fs::write(&target, "mine\n").unwrap();
    let skill_md = claude.join("skills/canon/SKILL.md");
    std::fs::remove_file(&skill_md).unwrap();
    std::os::unix::fs::symlink(&target, &skill_md).unwrap();

    let (code, removed) = setup(&fx, &["--provider", "claude", "--remove"]);
    assert_eq!(code, Some(0), "{removed}");
    let status = statuses(&removed, "claude");
    assert_eq!(status["skills/canon/SKILL.md"], "preserved");
    assert_eq!(status["skills/canon/references/amend.md"], "removed");
    assert_eq!(status["skills/canon/evals/cases.md"], "removed");
    assert!(skill_md.is_symlink());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "mine\n");
    assert!(!claude.join("skills/canon/references").exists());
    assert!(!claude.join("skills/canon/evals").exists());

    let (again_code, twice) = setup(&fx, &["--provider", "claude", "--remove"]);
    assert_eq!(again_code, Some(0), "{twice}");
    let again_status = statuses(&twice, "claude");
    assert_eq!(again_status.len(), 1, "{twice}");
    assert_eq!(again_status["skills/canon/SKILL.md"], "preserved");
}

#[cfg(unix)]
#[test]
fn a_recorded_subtree_replaced_by_a_symlink_is_preserved_and_unrelated_files_are_removed() {
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    assert_eq!(setup(&fx, &["--provider", "claude"]).0, Some(0));
    let elsewhere = fx.home().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let target_file = elsewhere.join("amend.md");
    std::fs::write(&target_file, "elsewhere amend\n").unwrap();
    let references = claude.join("skills/canon/references");
    std::fs::remove_dir_all(&references).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &references).unwrap();

    let (code, removed) = setup(&fx, &["--provider", "claude", "--remove"]);
    assert_eq!(code, Some(0), "{removed}");
    let status = statuses(&removed, "claude");
    assert_eq!(status["skills/canon/references/amend.md"], "preserved");
    assert_eq!(status["skills/canon/SKILL.md"], "removed");
    assert_eq!(status["skills/canon/evals/cases.md"], "removed");
    assert!(references.is_symlink());
    assert_eq!(
        std::fs::read_to_string(&target_file).unwrap(),
        "elsewhere amend\n"
    );
    assert!(!claude.join("skills/canon/SKILL.md").exists());
    assert!(!claude.join("skills/canon/evals").exists());

    let (again_code, twice) = setup(&fx, &["--provider", "claude", "--remove"]);
    assert_eq!(again_code, Some(0), "{twice}");
    assert_eq!(
        statuses(&twice, "claude")["skills/canon/references/amend.md"],
        "preserved"
    );
}

#[test]
fn remove_prunes_empty_subdirectories_when_owned_files_are_already_absent() {
    for with_unowned_inside in [false, true] {
        let fx = Fixture::new();
        let claude = home(&fx, ".claude");
        assert_eq!(setup(&fx, &["--provider", "claude"]).0, Some(0));
        let outside = claude.join("skills/outside.md");
        std::fs::write(&outside, "outside\n").unwrap();
        let skill_dir = claude.join("skills/canon");
        let inside = skill_dir.join("notes.md");
        if with_unowned_inside {
            std::fs::write(&inside, "mine\n").unwrap();
        }
        for path in files(&skill_dir).keys() {
            if path != "notes.md" {
                std::fs::remove_file(skill_dir.join(path)).unwrap();
            }
        }
        assert!(skill_dir.join("references").is_dir());

        let (code, removed) = setup(&fx, &["--provider", "claude", "--remove"]);
        assert_eq!(code, Some(0), "{removed}");
        assert_eq!(
            statuses(&removed, "claude")["skills/canon/SKILL.md"],
            "absent"
        );
        assert!(!skill_dir.join("references").exists());
        assert!(!skill_dir.join("evals").exists());
        if with_unowned_inside {
            assert!(skill_dir.is_dir());
            assert_eq!(std::fs::read_to_string(&inside).unwrap(), "mine\n");
        } else {
            assert!(!skill_dir.exists());
        }
        assert!(claude.join("skills").is_dir());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "outside\n");
    }
}

#[cfg(unix)]
#[test]
fn historical_claude_removal_refuses_writable_skills_dir() {
    use support::CommandDeadline as _;
    let fx = Fixture::new();
    let claude = home(&fx, ".claude");
    let active = home(&fx, "active-claude");
    assert_eq!(setup(&fx, &["--provider", "claude"]).0, Some(0));
    set_mode(&claude.join("skills"), 0o777);
    let out = fx
        .cmd(&["setup", "--remove", "--json"])
        .env("CLAUDE_CONFIG_DIR", &active)
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", support::text(&out.stdout));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "setup_conflict");
    assert!(claude.join("skills/canon/SKILL.md").is_file());
    set_mode(&claude.join("skills"), 0o755);
    assert_eq!(setup(&fx, &["--remove"]).0, Some(0));
    assert!(!claude.join("skills/canon").exists());
}

/// A link above the guarded directories is followed only when the superuser
/// owns it (the fixture itself sits under macOS's `/var`); one the user owns
/// could be repointed, so setup refuses it and writes nothing.
#[cfg(unix)]
#[test]
fn a_link_the_user_owns_above_the_config_dir_is_refused() {
    use support::CommandDeadline as _;
    let fx = Fixture::new();
    let real = home(&fx, "real");
    let claude = real.join("claude");
    std::fs::create_dir_all(&claude).unwrap();
    set_mode(&claude, 0o755);
    let link = fx.home().join("linked");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let out = fx
        .cmd(&["setup", "--provider", "claude", "--json"])
        .env("CLAUDE_CONFIG_DIR", link.join("claude"))
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", support::text(&out.stdout));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "setup_conflict", "{error}");
    assert!(!claude.join("skills").exists());
}
