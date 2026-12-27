//! `canon fetch` and `canon sync` through the built binary (design §15,
//! Sync and Check): a sync vendors byte copies read from git objects at one
//! commit, and a second run changes nothing; it removes what it owns and no
//! longer vendors and keeps anything else; it replaces the legacy block
//! markers and writes through a symlinked instruction file; it runs nothing
//! from the canon; the generated check.sh fails a changed, added or removed
//! file and a missing block, and runs the canon's checks only after that;
//! fetch fills the mirror a sync reads, and a sync reports the changelog,
//! scripts and deviations between pins; a refusal writes nothing.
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
    reason = "a test builds a canon and an adopter with files and git, and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{ChildGuard, CommandDeadline, Fixture, pause, tree};

/// The vendored directory's files a sync of STD-01 and STD-02 writes.
const VENDORED: [&str; 22] = [
    "README.md",
    "SHA256SUMS",
    "STD-01-todo-comments/CHANGELOG.md",
    "STD-01-todo-comments/STD-01.md",
    "STD-01-todo-comments/checks.md",
    "STD-01-todo-comments/checks/broken.sh",
    "STD-01-todo-comments/checks/ran.sh",
    "STD-01-todo-comments/checks/todo-item.sh",
    "STD-01-todo-comments/exemplars.md",
    "STD-01-todo-comments/rules.toml",
    "STD-01-todo-comments/why.md",
    "STD-02-copy/CHANGELOG.md",
    "STD-02-copy/STD-02.md",
    "STD-02-copy/checks.md",
    "STD-02-copy/checks/todo-item.sh",
    "STD-02-copy/exemplars.md",
    "STD-02-copy/rules.toml",
    "STD-02-copy/why.md",
    "canon.lock",
    "check.sh",
    "instructions/task-implement.md",
    "instructions/task-review.md",
];

/// Releases the discovery shim before waiting for its parent, even on unwind.
struct PausedFetch {
    child: ChildGuard,
    release: PathBuf,
}

impl PausedFetch {
    fn release(&self) -> std::io::Result<()> {
        std::fs::write(&self.release, "release\n")
    }

    fn wait_ready(&mut self, ready: &Path, timeout: std::time::Duration) -> Result<(), String> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if let Some(status) = self
                .child
                .child()
                .try_wait()
                .map_err(|error| error.to_string())?
            {
                return Err(format!("fetch exited before release: {status}"));
            }
            if ready.is_file() {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err("discovery readiness timed out".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

impl Drop for PausedFetch {
    fn drop(&mut self) {
        // A regular file never waits for a reader. Let fetch reap its own git
        // descendants after releasing the shim; ChildGuard kills and reaps it
        // if it does not finish within the deadline.
        let _ = self.release();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            match self.child.child().try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
    }
}

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A canon repository with one commit: the fixture's STD-01, given two
/// more check scripts (`ran.sh` leaves a mark, `broken.sh` cannot run when
/// a `broken` file is at the root), a copy of it as STD-02, and
/// `instructions/`. Returns the directory and the commit.
fn canon(fx: &Fixture) -> (PathBuf, String) {
    let dir = fx.canon("canon");
    let one = dir.join("standards/STD-01-todo-comments");
    std::fs::write(
        one.join("checks/ran.sh"),
        "#!/bin/sh\n: > ran-a-canon-script\nexit 0\n",
    )
    .unwrap();
    std::fs::write(
        one.join("checks/broken.sh"),
        "#!/bin/sh\n[ -f broken ] && exit 2\nexit 0\n",
    )
    .unwrap();
    let two = dir.join("standards/STD-02-copy");
    std::fs::create_dir_all(two.join("checks")).unwrap();
    for name in [
        "CHANGELOG.md",
        "checks.md",
        "exemplars.md",
        "rules.toml",
        "why.md",
    ] {
        std::fs::copy(one.join(name), two.join(name)).unwrap();
    }
    std::fs::copy(
        one.join("checks/todo-item.sh"),
        two.join("checks/todo-item.sh"),
    )
    .unwrap();
    let rules = std::fs::read_to_string(one.join("STD-01.md")).unwrap();
    std::fs::write(two.join("STD-02.md"), rules.replace("STD-01", "STD-02")).unwrap();
    std::fs::create_dir_all(dir.join("standards/instructions")).unwrap();
    for name in ["task-implement.md", "task-review.md"] {
        std::fs::write(dir.join("standards/instructions").join(name), name).unwrap();
    }
    fx.git(&dir, &["init", "-q"]);
    let commit = commit(fx, &dir, "canon v1");
    (dir, commit)
}

/// Commit everything in `dir` and return the commit.
fn commit(fx: &Fixture, dir: &Path, message: &str) -> String {
    fx.git(dir, &["add", "-A"]);
    fx.git(dir, &["commit", "-q", "-m", message]);
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    text(&out.stdout).trim().to_owned()
}

/// An adopter declaring `ids` from the canon at `url`, with an AGENTS.md.
fn adopter(fx: &Fixture, name: &str, url: &Path, ids: &[&str]) -> PathBuf {
    adopter_of(fx, name, &url.display().to_string(), ids)
}

/// `https://example.invalid/<name>`, which the operator's git
/// configuration in the fixture's home points at the local `canon`, so a
/// fetch clones it over a transport it allows.
fn served(fx: &Fixture, name: &str, canon: &Path) -> String {
    let url = format!("https://example.invalid/{name}");
    serve_as(fx, &url, canon);
    url
}

/// Points `url` at the local `canon` in the fixture's git configuration, so
/// git reads `url` from `canon` wherever it would reach `url` itself.
fn serve_as(fx: &Fixture, url: &str, canon: &Path) {
    let config = fx.home().join(".gitconfig");
    let mut text = std::fs::read_to_string(&config).unwrap_or_default();
    text.push_str(&format!(
        "[url \"{}\"]\n\tinsteadOf = {url}\n",
        canon.display()
    ));
    std::fs::write(&config, text).unwrap();
}

/// An adopter declaring `ids` from the canon at the URL `url`.
fn adopter_of(fx: &Fixture, name: &str, url: &str, ids: &[&str]) -> PathBuf {
    let dir = fx.elsewhere(name);
    std::fs::create_dir_all(&dir).unwrap();
    let list: Vec<String> = ids.iter().map(|id| format!("\"{id}\"")).collect();
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "[adopt]\ncanon = \"{url}\"\nstandards = [{}]\n",
            list.join(", ")
        ),
    )
    .unwrap();
    std::fs::write(dir.join("AGENTS.md"), "# Agents\n\nKeep this.\n").unwrap();
    dir
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output().unwrap()
}

/// `canon sync --canon <canon> --json` in `dir`, which must succeed.
fn sync(fx: &Fixture, dir: &Path, canon: &Path) -> serde_json::Value {
    let canon = canon.display().to_string();
    let out = run_in(fx, dir, &["sync", "--canon", &canon, "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// `sh <path>/check.sh` run in `dir`.
fn check(fx: &Fixture, dir: &Path) -> Output {
    fx.command("sh")
        .arg("docs/standards/check.sh")
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// Every file under `dir`, relative to it, with its bytes; a link that
/// leads to no file shows the path it holds.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap().display().to_string();
                let bytes = std::fs::read(&path).unwrap_or_else(|_| {
                    let held = std::fs::read_link(&path).unwrap();
                    held.display().to_string().into_bytes()
                });
                found.insert(rel, bytes);
            }
        }
    }
    found
}

#[test]
fn sync_writes_byte_copies_at_one_commit_and_a_second_run_changes_nothing() {
    let fx = Fixture::new();
    let (canon, commit) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-02", "STD-01"]);

    let first = sync(&fx, &dir, &canon);
    let vendored = files(&dir.join("docs/standards"));
    // An uncommitted edit in the canon's working tree is never vendored.
    std::fs::write(
        canon.join("standards/STD-01-todo-comments/why.md"),
        "dirty\n",
    )
    .unwrap();
    let second = sync(&fx, &dir, &canon);

    assert_eq!(
        vendored.keys().map(String::as_str).collect::<Vec<_>>(),
        VENDORED
    );
    for (rel, bytes) in &vendored {
        if let Some(standard) = rel.strip_prefix("STD-01-todo-comments/") {
            let at = format!("{commit}:standards/STD-01-todo-comments/{standard}");
            let out = fx
                .command("git")
                .arg("-C")
                .arg(&canon)
                .args(["show", &at])
                .output()
                .unwrap();
            assert_eq!(&out.stdout, bytes, "{rel} is not the commit's bytes");
        }
    }
    assert_eq!(files(&dir.join("docs/standards")), vendored);
    assert_eq!(second["written"], 0);
    let shown = serde_json::to_string_pretty(&first)
        .unwrap()
        .replace(&canon.display().to_string(), "<canon>")
        .replace(&commit, "<commit>");
    goldens().assert("output/sync.json", &format!("{shown}\n"));
    let lock = text(&vendored["canon.lock"]);
    assert!(lock.contains(&format!("commit = \"{commit}\"")), "{lock}");
    let check = check(&fx, &dir);
    assert_eq!(check.status.code(), Some(0), "{}", text(&check.stderr));
}

#[test]
fn sync_removes_what_it_owns_and_no_longer_vendors_and_keeps_anything_else() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01", "STD-02"]);
    sync(&fx, &dir, &canon);
    let base = dir.join("docs/standards");
    std::fs::write(base.join("STD-09-old.md"), "---\nversion: 3\n---\n").unwrap();
    std::fs::write(base.join("task-review.md"), "legacy\n").unwrap();
    std::fs::write(base.join("STD-01-todo-comments/stale.md"), "stale\n").unwrap();
    std::fs::write(base.join("notes.txt"), "mine\n").unwrap();
    let out = run_in(&fx, &dir, &["adopt", "--remove", "STD-02"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));

    let synced = sync(&fx, &dir, &canon);

    assert_eq!(
        synced["removed"],
        serde_json::json!([
            "docs/standards/STD-02-copy",
            "docs/standards/STD-01-todo-comments/stale.md",
            "docs/standards/STD-09-old.md",
            "docs/standards/task-review.md",
        ])
    );
    assert!(!base.join("STD-02-copy").exists());
    assert_eq!(
        std::fs::read_to_string(base.join("notes.txt")).unwrap(),
        "mine\n"
    );
    let check = check(&fx, &dir);
    assert_eq!(check.status.code(), Some(1));
    assert!(text(&check.stderr).contains("docs/standards/notes.txt is not listed"));
}

#[test]
fn sync_replaces_the_legacy_markers_through_a_symlinked_instruction_file() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    std::fs::remove_file(dir.join("AGENTS.md")).unwrap();
    std::fs::write(
        dir.join("CLAUDE.md"),
        "# Guide\n\n<!-- constellation-standards:begin -->\nold\n\
         <!-- constellation-standards:end -->\n\nAfter.\n",
    )
    .unwrap();
    std::os::unix::fs::symlink("CLAUDE.md", dir.join("AGENTS.md")).unwrap();

    let synced = sync(&fx, &dir, &canon);

    assert_eq!(synced["instruction_file"], "CLAUDE.md");
    assert!(dir.join("AGENTS.md").is_symlink());
    let guide = std::fs::read_to_string(dir.join("CLAUDE.md")).unwrap();
    assert!(
        guide.starts_with("# Guide\n\n<!-- canon:begin -->\n"),
        "{guide}"
    );
    assert!(guide.ends_with("<!-- canon:end -->\n\nAfter.\n"), "{guide}");
    assert!(!guide.contains("constellation-standards"), "{guide}");
    assert!(guide.contains("- `STD-01@1` — [docs/standards/STD-01-todo-comments/STD-01.md]"));
    let check = check(&fx, &dir);
    assert_eq!(check.status.code(), Some(0), "{}", text(&check.stderr));
}

#[test]
fn sync_runs_nothing_and_check_sh_runs_the_checks_only_when_intact() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    let mark = dir.join("ran-a-canon-script");

    sync(&fx, &dir, &canon);
    let ran_during_sync = mark.exists();
    let clean = check(&fx, &dir);
    let ran_during_check = mark.exists();
    std::fs::remove_file(&mark).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "// TODO fix\n").unwrap();
    let finding = check(&fx, &dir);
    std::fs::remove_file(dir.join("src/a.rs")).unwrap();
    std::fs::write(dir.join("broken"), "").unwrap();
    let broken = check(&fx, &dir);
    std::fs::remove_file(&mark).unwrap();
    let why = dir.join("docs/standards/STD-01-todo-comments/why.md");
    std::fs::write(&why, "edited\n").unwrap();
    let tampered = check(&fx, &dir);
    let ran_after_tamper = mark.exists();
    std::fs::remove_file(&why).unwrap();
    let removed = check(&fx, &dir);
    sync(&fx, &dir, &canon);
    std::fs::write(dir.join("AGENTS.md"), "# Agents\n").unwrap();
    let no_block = check(&fx, &dir);

    assert!(!ran_during_sync, "a sync ran a canon script");
    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean.stderr));
    assert!(ran_during_check);
    assert_eq!(finding.status.code(), Some(1));
    assert!(text(&finding.stdout).contains("STD-01 §R1 src/a.rs:1"));
    assert_eq!(broken.status.code(), Some(2));
    assert_eq!(tampered.status.code(), Some(1));
    assert!(
        !ran_after_tamper,
        "check.sh ran a script after an integrity failure"
    );
    assert_eq!(removed.status.code(), Some(1));
    assert_eq!(no_block.status.code(), Some(1));
    assert!(text(&no_block.stderr).contains("AGENTS.md has no managed block"));
}

#[test]
fn check_rejects_a_stale_block_until_sync_retries() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    let old_guide = std::fs::read(dir.join("AGENTS.md")).unwrap();
    let rules = canon.join("standards/STD-01-todo-comments/STD-01.md");
    let rule_text = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, rule_text.replace("version: 1", "version: 2")).unwrap();
    commit(&fx, &canon, "advance pin");
    sync(&fx, &dir, &canon);
    std::fs::write(dir.join("AGENTS.md"), old_guide).unwrap();
    std::fs::remove_file(dir.join("ran-a-canon-script")).ok();

    let interrupted = check(&fx, &dir);
    assert_eq!(
        interrupted.status.code(),
        Some(1),
        "{}",
        text(&interrupted.stderr)
    );
    assert!(!dir.join("ran-a-canon-script").exists());
    sync(&fx, &dir, &canon);
    let repaired = check(&fx, &dir);
    assert_eq!(
        repaired.status.code(),
        Some(0),
        "{}",
        text(&repaired.stderr)
    );
}

#[test]
fn fetch_fills_the_mirror_and_sync_reports_what_changed_between_pins() {
    let fx = Fixture::new();
    let (canon, first) = canon(&fx);
    let url = served(&fx, "canon", &canon);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let declaration = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!(
            "{declaration}\n[[adopt.deviation]]\nrule = \"STD-01@1 §R1\"\n\
             decision = \"docs/design/x/4_decisions.md#todo\"\n"
        ),
    )
    .unwrap();

    let unfetched = run_in(&fx, &dir, &["sync", "--json"]);
    let fetched = run_in(&fx, &dir, &["fetch", "--json"]);
    let at_first = run_in(&fx, &dir, &["sync", "--json"]);
    let one = canon.join("standards/STD-01-todo-comments");
    let rules = std::fs::read_to_string(one.join("STD-01.md")).unwrap();
    std::fs::write(
        one.join("STD-01.md"),
        rules.replace("version: 1", "version: 2"),
    )
    .unwrap();
    std::fs::write(
        one.join("CHANGELOG.md"),
        "# Changelog: TODO comments\n\n- v2 (2026-03-01): R1 names the tracker.\n\
         - v1 (2026-02-15): initial, R1 and R2.\n",
    )
    .unwrap();
    let index = std::fs::read_to_string(one.join("rules.toml")).unwrap();
    std::fs::write(
        one.join("rules.toml"),
        index.replacen(
            "added = { version = 1, date = \"2026-02-15\" }\n",
            "added = { version = 1, date = \"2026-02-15\" }\n\
             changed = { version = 2, date = \"2026-03-01\" }\n",
            1,
        ),
    )
    .unwrap();
    std::fs::write(one.join("checks/ran.sh"), "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::remove_file(one.join("checks/broken.sh")).unwrap();
    std::fs::write(one.join("checks/new.py"), "print('new')\n").unwrap();
    let second = commit(&fx, &canon, "STD-01 v2");
    let stale = run_in(&fx, &dir, &["sync", "--json"]);
    let refetched = run_in(&fx, &dir, &["fetch", "--json"]);
    let updated = run_in(&fx, &dir, &["sync", "--json"]);
    let resynced = run_in(&fx, &dir, &["sync"]);
    let reverted = run_in(&fx, &dir, &["sync", "--to", &first]);
    let pinned = run_in(&fx, &dir, &["sync", "--to", &first, "--json"]);

    let error: serde_json::Value = serde_json::from_slice(&unfetched.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_fetched");
    assert_eq!(fetched.status.code(), Some(0), "{}", text(&fetched.stderr));
    let fetched: serde_json::Value = serde_json::from_slice(&fetched.stdout).unwrap();
    assert_eq!(
        (&fetched["cloned"], &fetched["commit"]),
        (&true.into(), &first.clone().into())
    );
    let at_first: serde_json::Value = serde_json::from_slice(&at_first.stdout).unwrap();
    assert_eq!(at_first["commit"], first);
    let stale: serde_json::Value = serde_json::from_slice(&stale.stdout).unwrap();
    assert_eq!(stale["commit"], first, "a sync never fetches");
    let refetched: serde_json::Value = serde_json::from_slice(&refetched.stdout).unwrap();
    assert_eq!(refetched["cloned"], false);
    assert_eq!(updated.status.code(), Some(0), "{}", text(&updated.stderr));
    let updated: serde_json::Value = serde_json::from_slice(&updated.stdout).unwrap();
    assert_eq!(updated["commit"], second);
    assert_eq!(updated["standards"][0]["from"], 1);
    assert_eq!(updated["standards"][0]["version"], 2);
    assert_eq!(updated["changelog"][0]["version"], 2);
    assert_eq!(
        updated["scripts"],
        serde_json::json!([
            {"path": "STD-01-todo-comments/checks/broken.sh", "change": "removed"},
            {"path": "STD-01-todo-comments/checks/new.py", "change": "added"},
            {"path": "STD-01-todo-comments/checks/ran.sh", "change": "changed"},
        ])
    );
    let resynced = text(&resynced.stderr);
    assert!(
        !resynced.contains("check script"),
        "a sync that changes no script says nothing about scripts: {resynced}"
    );
    let reverted: String = text(&reverted.stderr)
        .lines()
        .filter(|line| line.contains("check script"))
        .map(|line| format!("{line}\n"))
        .collect();
    goldens().assert("output/sync-scripts.txt", &reverted);
    assert!(
        at_first["scripts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|script| script["change"] == "added"),
        "a standard's first sync adds its scripts: {}",
        at_first["scripts"]
    );
    assert_eq!(updated["deviations"][0]["rule"], "STD-01@1 §R1");
    assert_eq!(updated["deviations"][0]["version"], 2);
    let pinned: serde_json::Value = serde_json::from_slice(&pinned.stdout).unwrap();
    assert_eq!(pinned["commit"], first);
}

#[test]
fn sync_refuses_retired_and_unknown_standards_without_writing() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let config = canon.join("canon.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        format!(
            "{text}\nretired = [{{ id = \"STD-07\", into = \"STD-09\" }}, {{ id = \"STD-08\" }}]\n"
        ),
    )
    .unwrap();
    commit(&fx, &canon, "retire standards");

    for (id, code, message) in [
        ("STD-07", "standard_retired", "STD-09"),
        ("STD-08", "standard_retired", "no successor"),
        ("STD-10", "standard_unknown", "STD-10"),
    ] {
        let dir = adopter(&fx, id, &canon, &["STD-01", id]);
        let before = tree(&dir);
        let (status, error) = sync_error(&fx, &dir, &canon);
        assert_eq!(status, Some(1), "{error}");
        assert_eq!(error["code"], code, "{error}");
        assert!(
            error["error"].as_str().unwrap().contains(message),
            "{error}"
        );
        assert_eq!(tree(&dir), before, "{id} refusal changed the adopter");
    }
}

#[test]
fn sync_refuses_writing_nothing() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let unknown = adopter(&fx, "unknown", &canon, &["STD-01", "STD-07"]);
    let malformed = adopter(&fx, "malformed", &canon, &["STD-01"]);
    std::fs::write(
        malformed.join("AGENTS.md"),
        "<!-- canon:end -->\n<!-- canon:begin -->\n",
    )
    .unwrap();
    let future = fx.elsewhere("future");
    std::fs::create_dir_all(&future).unwrap();
    std::fs::write(
        future.join("canon.toml"),
        "[canon]\nformat = 3\nname = \"x\"\n",
    )
    .unwrap();
    fx.git(&future, &["init", "-q"]);
    commit(&fx, &future, "format 3");
    let later = adopter(&fx, "later", &future, &["STD-01"]);
    let cases = [
        (&unknown, &canon, "standard_unknown"),
        (&malformed, &canon, "block_malformed"),
        (&later, &future, "format_unsupported"),
    ];

    for (dir, source, code) in cases {
        let before = files(dir);
        let source = source.display().to_string();
        let out = run_in(&fx, dir, &["sync", "--canon", &source, "--json"]);

        assert_eq!(out.status.code(), Some(1), "{code}: {}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code);
        assert_eq!(files(dir), before, "{code} wrote");
    }
}

#[test]
fn sync_invalid_source_hint_keeps_a_sync_remedy() {
    let fx = Fixture::new();
    let (source, _) = canon(&fx);
    std::fs::remove_file(source.join("canon.toml")).unwrap();
    commit(&fx, &source, "remove canon config");
    let dir = adopter(&fx, "repo", &source, &["STD-01"]);
    let source = source.display().to_string();

    let out = run_in(
        &fx,
        &dir,
        &["sync", "--canon", &source, "--to", "HEAD", "--json"],
    );

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_invalid");
    let hint = error["hint"]
        .as_str()
        .expect("canon_invalid carries a hint");
    assert!(hint.contains("--to"), "{hint}");
    assert!(hint.contains("canon lint"), "{hint}");
    assert!(!hint.contains("canon amend"), "{hint}");
}

#[test]
fn sync_repairs_a_file_that_became_a_directory_and_back() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    let instructions = canon.join("standards/instructions");
    sync(&fx, &dir, &canon);
    std::fs::remove_file(instructions.join("task-review.md")).unwrap();
    std::fs::create_dir_all(instructions.join("task-review.md")).unwrap();
    std::fs::write(instructions.join("task-review.md/part.md"), "part\n").unwrap();
    commit(&fx, &canon, "a file becomes a directory");
    let to_dir = sync(&fx, &dir, &canon);
    let after_dir = check(&fx, &dir);
    std::fs::remove_dir_all(instructions.join("task-review.md")).unwrap();
    std::fs::write(instructions.join("task-review.md"), "whole\n").unwrap();
    commit(&fx, &canon, "and back");
    let to_file = sync(&fx, &dir, &canon);
    let after_file = check(&fx, &dir);

    assert_eq!(
        to_dir["removed"],
        serde_json::json!(["docs/standards/instructions/task-review.md"])
    );
    assert_eq!(
        after_dir.status.code(),
        Some(0),
        "{}",
        text(&after_dir.stderr)
    );
    assert_eq!(
        to_file["removed"],
        serde_json::json!(["docs/standards/instructions/task-review.md"])
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("docs/standards/instructions/task-review.md")).unwrap(),
        "whole\n"
    );
    assert_eq!(
        after_file.status.code(),
        Some(0),
        "{}",
        text(&after_file.stderr)
    );
}

#[test]
fn sync_refuses_a_link_where_it_writes_before_writing_anything() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01", "STD-02"]);
    sync(&fx, &dir, &canon);
    let why = dir.join("docs/standards/STD-02-copy/why.md");
    std::fs::remove_file(&why).unwrap();
    std::os::unix::fs::symlink("../STD-01-todo-comments/why.md", &why).unwrap();
    let out = run_in(&fx, &dir, &["adopt", "--remove", "STD-01"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let before = files(&dir);

    let at = canon.display().to_string();
    let out = run_in(&fx, &dir, &["sync", "--canon", &at, "--json"]);

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "vendored_link");
    assert_eq!(files(&dir), before, "a refused sync wrote");
}

#[test]
fn sync_refuses_a_canon_file_name_with_a_control_character() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    std::fs::write(
        canon.join("standards/STD-01-todo-comments/two\nlines.md"),
        "x\n",
    )
    .unwrap();
    commit(&fx, &canon, "a name with a newline");
    let before = files(&dir);

    let at = canon.display().to_string();
    let out = run_in(&fx, &dir, &["sync", "--canon", &at, "--json"]);

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "path_outside_root");
    assert_eq!(files(&dir), before, "a refused sync wrote");
}

/// A commit is fixed, so nobody can take a retired key out of it: sync reads
/// it, names each key and vendors the rest. Format 2's `check.sh` lists its
/// scripts by path, so a script named with a leading dot stays allowed there.
#[test]
fn sync_reads_a_commit_with_retired_keys_and_a_format_two_dot_script() {
    let fx = Fixture::new();
    let canon = fx.elsewhere("canon-two");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &canon,
    );
    let config = std::fs::read_to_string(canon.join("canon.toml")).unwrap();
    std::fs::write(
        canon.join("canon.toml"),
        format!("{config}\n[canon.upkeep]\nevery = 10\n"),
    )
    .unwrap();
    let standard = canon.join("standards/STD-02-todo-comments");
    let rules = std::fs::read_to_string(standard.join("rules.toml")).unwrap();
    let edited = rules.replacen(
        "script = \"checks/todo-item.sh\"",
        "script = \"checks/.todo-item.sh\"\nkept = { date = \"2026-02-15\", reason = \"still argued\" }",
        1,
    );
    assert_ne!(edited, rules, "rules.toml lacks the portable rule");
    std::fs::write(standard.join("rules.toml"), edited).unwrap();
    std::fs::rename(
        standard.join("checks/todo-item.sh"),
        standard.join("checks/.todo-item.sh"),
    )
    .unwrap();
    std::fs::write(
        standard.join("checks/.todo-item.sh"),
        "#!/bin/sh\necho dot-script-ran\nexit 1\n",
    )
    .unwrap();
    fx.git(&canon, &["init", "-q"]);
    commit(&fx, &canon, "keys an older canon could hold");
    let dir = adopter(&fx, "repo", &canon, &["STD-02"]);

    let at = canon.display().to_string();
    let out = run_in(&fx, &dir, &["sync", "--canon", &at, "--json"]);

    let warned = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{warned}");
    assert!(
        warned.contains("[canon.upkeep] is no longer used"),
        "{warned}"
    );
    assert!(warned.contains("`kept` on R"), "{warned}");
    let checked = check(&fx, &dir);
    let said = format!("{}{}", text(&checked.stdout), text(&checked.stderr));
    // The script ran and failed; it names no finding, so the check cannot vouch.
    assert_eq!(checked.status.code(), Some(2), "{said}");
    assert!(said.contains("dot-script-ran"), "{said}");

    // The vendored index holds `kept` as the canon wrote it, and still reads.
    let resolved = run_in(&fx, &dir, &["resolve", "--paths", "src/lib.rs", "--json"]);
    assert_eq!(
        resolved.status.code(),
        Some(0),
        "{}",
        text(&resolved.stderr)
    );
    let resolved: serde_json::Value = serde_json::from_slice(&resolved.stdout).unwrap();
    assert_eq!(resolved["errors"], serde_json::json!([]), "{resolved}");
}

#[test]
fn sync_refuses_a_relocated_value_with_a_control_character_before_writing() {
    let fx = Fixture::new();
    let canon = fx.elsewhere("canon-two");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &canon,
    );
    let rules = canon.join("standards/STD-01-commit-messages/rules.toml");
    let source = std::fs::read_to_string(&rules).unwrap();
    let broken = source.replacen(
        "merged_into = \"R4\"",
        "merged_into = \"R4\"\nrelocated = \"runbook\\u001b.md\"",
        1,
    );
    assert_ne!(broken, source, "rules.toml lacks the retired rule");
    std::fs::write(&rules, broken).unwrap();
    fx.git(&canon, &["init", "-q"]);
    commit(&fx, &canon, "a relocated value with an escape");
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    let before = files(&dir);

    let at = canon.display().to_string();
    let out = run_in(&fx, &dir, &["sync", "--canon", &at, "--json"]);

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_invalid", "{error}");
    assert_eq!(files(&dir), before, "a refused sync wrote");
}

#[test]
fn fetch_repeats_without_a_remote_default_and_reports_transport_failure() {
    let fx = Fixture::new();
    let upstream = fx.elsewhere("empty-upstream");
    std::fs::create_dir_all(&upstream).unwrap();
    fx.git(&upstream, &["init", "-q", "--bare"]);
    let url = served(&fx, "empty", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);

    for cloned in [true, false] {
        let out = run_in(&fx, &dir, &["fetch", "--json"]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(payload["cloned"], cloned);
        assert!(payload["commit"].is_null());
    }

    std::fs::rename(&upstream, fx.elsewhere("unreachable-upstream")).unwrap();
    let failed = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_ne!(failed.status.code(), Some(0));
    let error: serde_json::Value = serde_json::from_slice(&failed.stderr).unwrap();
    assert!(
        error
            .to_string()
            .contains("does not appear to be a git repository"),
        "{error}"
    );
}

#[test]
fn fetch_clears_a_stale_default_and_recovers_when_it_returns() {
    let fx = Fixture::new();
    let (upstream, commit) = canon(&fx);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let initial = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_eq!(initial.status.code(), Some(0), "{}", text(&initial.stderr));
    let original = fx
        .command("git")
        .arg("-C")
        .arg(&upstream)
        .args(["symbolic-ref", "HEAD"])
        .output()
        .unwrap();
    let branch = text(&original.stdout).trim().to_owned();
    fx.git(&upstream, &["symbolic-ref", "HEAD", "refs/heads/missing"]);

    let absent = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_eq!(absent.status.code(), Some(0), "{}", text(&absent.stderr));
    let payload: serde_json::Value = serde_json::from_slice(&absent.stdout).unwrap();
    assert!(payload["commit"].is_null());

    fx.git(&upstream, &["symbolic-ref", "HEAD", &branch]);
    let restored = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_eq!(
        restored.status.code(),
        Some(0),
        "{}",
        text(&restored.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&restored.stdout).unwrap();
    assert_eq!(payload["commit"], commit);
}

/// The commit `canon sync --to <name>` vendors in `dir`, or its refusal.
fn synced_to(fx: &Fixture, dir: &Path, name: &str) -> Result<String, String> {
    let out = run_in(fx, dir, &["sync", "--to", name, "--json"]);
    let (reply, field) = if out.status.success() {
        (&out.stdout, "commit")
    } else {
        (&out.stderr, "code")
    };
    let reply: serde_json::Value = serde_json::from_slice(reply).unwrap();
    let found = reply[field].as_str().unwrap().to_owned();
    if out.status.success() {
        Ok(found)
    } else {
        Err(found)
    }
}

#[test]
fn fetch_leaves_the_mirror_only_the_branches_and_tags_the_source_has() {
    let fx = Fixture::new();
    let (upstream, first) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "-B", "trunk"]);
    fx.git(&upstream, &["branch", "topic"]);
    for tag in ["moved", "deleted"] {
        fx.git(&upstream, &["tag", tag]);
    }
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let mirror = PathBuf::from(fetched(&fx, &dir)["mirror"].as_str().unwrap());
    // An update leaves what a clone does, so every name reads the same after
    // a second fetch that brings nothing.
    for _ in 0..2 {
        for name in ["trunk", "topic", "origin/topic", "moved", "deleted", "HEAD"] {
            assert_eq!(synced_to(&fx, &dir, name), Ok(first.clone()), "{name}");
        }
        assert_eq!(fetched(&fx, &dir)["cloned"], false);
    }
    // A mirror an earlier version updated still has the clone's branch.
    fx.git(&mirror, &["update-ref", "refs/heads/trunk", &first]);

    std::fs::write(upstream.join("NOTES.md"), "second\n").unwrap();
    let second = commit(&fx, &upstream, "second");
    fx.git(&upstream, &["tag", "-f", "moved"]);
    fx.git(&upstream, &["tag", "-d", "deleted"]);
    // The new branch needs the deleted one's name as a directory.
    fx.git(&upstream, &["branch", "-D", "topic"]);
    fx.git(&upstream, &["branch", "topic/next"]);
    fetched(&fx, &dir);

    for name in ["trunk", "topic/next", "origin/topic/next", "moved", "HEAD"] {
        assert_eq!(synced_to(&fx, &dir, name), Ok(second.clone()), "{name}");
    }
    assert_eq!(synced_to(&fx, &dir, "HEAD~1"), Ok(first));
    for name in ["deleted", "topic", "origin/topic"] {
        assert_eq!(
            synced_to(&fx, &dir, name),
            Err("rev_unknown".to_owned()),
            "{name}"
        );
    }

    // The branch the clone started on goes away at the source.
    fx.git(&upstream, &["checkout", "-q", "-b", "next"]);
    fx.git(&upstream, &["branch", "-D", "trunk"]);
    assert_eq!(fetched(&fx, &dir)["commit"], second);
    assert_eq!(synced_to(&fx, &dir, "trunk"), Err("rev_unknown".to_owned()));
}

#[test]
fn a_sync_given_mirrors_confirms_the_commit_there_and_asks_no_url() {
    let fx = Fixture::new();
    let (upstream, first) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "-B", "trunk"]);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let clone = fx.elsewhere("clone");
    fx.git(&upstream, &["clone", "-q", ".", clone.to_str().unwrap()]);
    let mirrors = fx.root().join("canons");
    let sync = |to: &str| {
        run_in(
            &fx,
            &dir,
            &[
                "sync",
                "--json",
                "--canon",
                clone.to_str().unwrap(),
                "--mirrors",
                mirrors.to_str().unwrap(),
                "--to",
                to,
            ],
        )
    };
    let refusal = |to: &str| {
        let out = sync(to);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        assert!(!dir.join("docs").exists(), "{to} was vendored");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert!(
            error["error"].as_str().unwrap().contains("canon fetch"),
            "{error}"
        );
        error["code"].as_str().unwrap().to_owned()
    };

    assert_eq!(refusal(&first), "canon_not_fetched");
    let mirror = PathBuf::from(fetched(&fx, &dir)["mirror"].as_str().unwrap());
    // From here on the source cannot be read.
    let away = fx.elsewhere("away");
    std::fs::rename(&upstream, &away).unwrap();

    // A commit only the clone has, whatever the clone's own refs claim.
    fx.git(&clone, &["config", "user.name", "test"]);
    fx.git(&clone, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(clone.join("NOTES.md"), "local\n").unwrap();
    let local = commit(&fx, &clone, "local");
    fx.git(&clone, &["update-ref", "refs/remotes/origin/trunk", &local]);
    fx.git(&clone, &["tag", "claimed", &local]);
    assert_eq!(refusal(&local), "canon_commit_not_fetched");

    // A mirror an older canon fetched does not say when.
    let stamp = mirror.join(".canon-fetched");
    let at = std::fs::read_to_string(&stamp).unwrap();
    for unstated in [None, Some("yesterday\n")] {
        std::fs::remove_file(&stamp).unwrap();
        if let Some(unstated) = unstated {
            std::fs::write(&stamp, unstated).unwrap();
        }
        assert_eq!(refusal(&first), "canon_not_fetched");
        std::fs::write(&stamp, &at).unwrap();
    }

    // A mirror cloned from another URL.
    let point = |at: &str| fx.git(&mirror, &["config", "remote.origin.url", at]);
    point("https://example.invalid/other");
    let out = sync(&first);
    assert_eq!(out.status.code(), Some(1));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "mirror_mismatch", "{error}");
    assert!(!dir.join("docs").exists());
    point(&url);

    // A sandboxed caller may only read the mirrors.
    let chmod = |mode: &str| {
        let changed = fx
            .command("chmod")
            .args(["-R", mode])
            .arg(&mirrors)
            .output_with_deadline()
            .unwrap();
        assert!(changed.status.success(), "{}", text(&changed.stderr));
    };
    chmod("a-w");
    let out = sync(&first);
    chmod("u+w");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let synced: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(synced["commit"], first);
    assert_eq!(synced["fetched"], at.trim_end());

    // Published, but not fetched yet; then on a tag alone, and withdrawn.
    std::fs::rename(&away, &upstream).unwrap();
    std::fs::remove_dir_all(dir.join("docs")).unwrap();
    std::fs::write(upstream.join("NOTES.md"), "second\n").unwrap();
    let second = commit(&fx, &upstream, "second");
    fx.git(&upstream, &["tag", "-a", "-m", "v2", "v2"]);
    fx.git(&upstream, &["reset", "-q", "--hard", &first]);
    fx.git(&clone, &["fetch", "-q", "--tags", "origin"]);
    assert_eq!(refusal(&second), "canon_commit_not_fetched");
    fetched(&fx, &dir);
    assert_eq!(sync(&second).status.code(), Some(0));
    std::fs::remove_dir_all(dir.join("docs")).unwrap();
    fx.git(&upstream, &["tag", "-d", "v2"]);
    fetched(&fx, &dir);
    assert_eq!(refusal(&second), "canon_commit_not_fetched");
}

#[test]
fn a_name_under_origin_is_always_the_sources_branch() {
    let fx = Fixture::new();
    let (upstream, first) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "-B", "trunk"]);
    fx.git(&upstream, &["branch", "origin/trunk"]);
    fx.git(&upstream, &["branch", "origin/HEAD"]);
    fx.git(&upstream, &["tag", "origin/trunk"]);
    fx.git(&upstream, &["update-ref", "refs/tags/HEAD", "HEAD"]);
    std::fs::write(upstream.join("NOTES.md"), "second\n").unwrap();
    let second = commit(&fx, &upstream, "second");
    assert_ne!(first, second);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);

    for _ in 0..2 {
        fetched(&fx, &dir);
        for name in ["origin/trunk", "origin/HEAD", "HEAD", "trunk"] {
            assert_eq!(synced_to(&fx, &dir, name), Ok(second.clone()), "{name}");
        }
    }
}

#[test]
fn mirror_at_alias_is_the_remote_default_and_at_names_keep_their_refs() {
    let fx = Fixture::new();
    let (upstream, first) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "-B", "trunk"]);
    std::fs::write(upstream.join("NOTES.md"), "second\n").unwrap();
    let second = commit(&fx, &upstream, "second");
    fx.git(&upstream, &["branch", "@topic", &first]);
    fx.git(&upstream, &["branch", "@@", &first]);
    fx.git(&upstream, &["tag", "@v1", &first]);
    fx.git(&upstream, &["tag", "HEAD+v1", &first]);
    fx.git(&upstream, &["branch", "HEADx", &first]);
    fx.git(&upstream, &["branch", "HEAD-x", &first]);
    // Punctuation Git allows after a leading `@` names a branch or tag too.
    for name in ["@+topic", "@#1", "@=x", "@,x", "@%x", "@!x"] {
        fx.git(&upstream, &["branch", name, &first]);
    }
    fx.git(&upstream, &["tag", "@+v1", &first]);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);

    // A first clone and an update that brings nothing leave the same mirror.
    for _ in 0..2 {
        fetched(&fx, &dir);
        for name in ["@", "@~0", "HEAD"] {
            assert_eq!(synced_to(&fx, &dir, name), Ok(second.clone()), "{name}");
        }
        for name in ["@~1", "HEAD~1", "@^", "HEAD^"] {
            assert_eq!(synced_to(&fx, &dir, name), Ok(first.clone()), "{name}");
        }
        assert_eq!(synced_to(&fx, &dir, "HEAD@{0}"), Ok(second.clone()));
        for name in ["HEADx", "HEAD-x", "HEAD+v1"] {
            assert_eq!(synced_to(&fx, &dir, name), Ok(first.clone()), "{name}");
        }
        for name in [
            "@topic", "@@", "@v1", "@+topic", "@#1", "@=x", "@,x", "@%x", "@!x", "@+v1",
        ] {
            assert_eq!(synced_to(&fx, &dir, name), Ok(first.clone()), "{name}");
        }
        let at = run_in(&fx, &dir, &["check", "--to", "@", "--json"]);
        let head = run_in(&fx, &dir, &["check", "--to", "HEAD", "--json"]);
        assert_eq!(at.status.code(), Some(0), "{}", text(&at.stderr));
        assert_eq!(head.status.code(), Some(0), "{}", text(&head.stderr));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&at.stdout).unwrap(),
            serde_json::from_slice::<serde_json::Value>(&head.stdout).unwrap()
        );
        let topic = run_in(&fx, &dir, &["check", "--to", "@topic", "--json"]);
        assert_eq!(topic.status.code(), Some(0), "{}", text(&topic.stderr));
        for name in ["@+topic", "@+v1"] {
            let named = run_in(&fx, &dir, &["check", "--to", name, "--json"]);
            assert_eq!(
                named.status.code(),
                Some(0),
                "{name}: {}",
                text(&named.stderr)
            );
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&named.stdout).unwrap(),
                serde_json::from_slice::<serde_json::Value>(&topic.stdout).unwrap(),
                "{name}"
            );
        }
        let head_tag = run_in(&fx, &dir, &["check", "--to", "HEAD+v1", "--json"]);
        assert_eq!(
            head_tag.status.code(),
            Some(0),
            "{}",
            text(&head_tag.stderr)
        );
        let head_tag: serde_json::Value = serde_json::from_slice(&head_tag.stdout).unwrap();
        assert_eq!(head_tag["canon"]["commit"], first);
    }

    // With a branch and tag of the same name, Git's tag-before-branch
    // resolution applies to this ref rather than treating `HEAD+v1` as an
    // alias expression.
    fx.git(&upstream, &["branch", "HEAD+v1", &second]);
    fetched(&fx, &dir);
    assert_eq!(synced_to(&fx, &dir, "HEAD+v1"), Ok(first.clone()));
    let head_tag = run_in(&fx, &dir, &["check", "--to", "HEAD+v1", "--json"]);
    assert_eq!(
        head_tag.status.code(),
        Some(0),
        "{}",
        text(&head_tag.stderr)
    );
    let head_tag: serde_json::Value = serde_json::from_slice(&head_tag.stdout).unwrap();
    assert_eq!(head_tag["canon"]["commit"], first);
    assert_eq!(
        synced_to(&fx, &dir, "refs/remotes/origin/HEAD+v1"),
        Ok(second)
    );
}

/// The JSON payload of a successful `canon fetch --json` in `dir`.
fn fetched(fx: &Fixture, dir: &Path) -> serde_json::Value {
    let out = run_in(fx, dir, &["fetch", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn fetch_keeps_a_detached_remote_head_at_one_branch_tip_across_fetches() {
    let fx = Fixture::new();
    let (upstream, commit) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "--detach"]);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);

    for cloned in [true, false, false] {
        let payload = fetched(&fx, &dir);
        assert_eq!(payload["cloned"], cloned);
        assert_eq!(payload["commit"], commit, "{payload}");
    }
    let out = run_in(&fx, &dir, &["sync", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let synced: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(synced["commit"], commit);
}

#[test]
fn fetch_keeps_default_when_detached_head_and_branch_advance_during_discovery() {
    let fx = Fixture::new();
    let (upstream, old) = canon(&fx);
    let branch = fx
        .command("git")
        .arg("-C")
        .arg(&upstream)
        .args(["symbolic-ref", "HEAD"])
        .output()
        .unwrap();
    let branch = text(&branch.stdout).trim().to_owned();
    fx.git(&upstream, &["checkout", "-q", "--detach"]);
    std::fs::write(upstream.join("note.txt"), "next\n").unwrap();
    let new = commit(&fx, &upstream, "next");
    fx.git(&upstream, &["reset", "--hard", "-q", &old]);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let initial = fetched(&fx, &dir);
    let mirror = PathBuf::from(initial["mirror"].as_str().unwrap());
    let script = fx.elsewhere("upload-pack");
    let counter = fx.elsewhere("upload-count");
    // The first transport is fetch, the second advertises discovery. Move
    // both refs after that advertisement and before the next transport.
    std::fs::write(&script, format!(
        "#!/bin/sh\ngit-upload-pack \"$@\" || exit $?\ncount=0\n[ ! -f {counter:?} ] || count=$(cat {counter:?})\ncount=$((count + 1))\nprintf '%s' \"$count\" > {counter:?}\nif [ \"$count\" = 2 ]; then\n git -C {upstream:?} update-ref HEAD {new}\n git -C {upstream:?} update-ref {branch} {new}\nfi\n",
        counter = counter.display().to_string(), upstream = upstream.display().to_string(),
    )).unwrap();
    chmod(&fx, "700", &script);
    fx.git(
        &mirror,
        &[
            "config",
            "remote.origin.uploadpack",
            script.to_str().unwrap(),
        ],
    );

    let payload = fetched(&fx, &dir);
    assert_eq!(payload["commit"], old, "{payload}");
    for reference in ["HEAD", branch.as_str()] {
        let tip = fx
            .command("git")
            .arg("-C")
            .arg(&upstream)
            .args(["rev-parse", reference])
            .output()
            .unwrap();
        assert_eq!(text(&tip.stdout).trim(), new);
    }
}

#[test]
fn fetch_reports_no_default_for_a_detached_remote_head_at_no_single_branch_tip() {
    let fx = Fixture::new();
    let (upstream, commit) = canon(&fx);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    assert_eq!(fetched(&fx, &dir)["commit"], commit);

    fx.git(&upstream, &["checkout", "-q", "--detach"]);
    fx.git(&upstream, &["branch", "-q", "twin"]);
    let ambiguous = fetched(&fx, &dir);
    assert!(ambiguous["commit"].is_null(), "{ambiguous}");

    fx.git(&upstream, &["branch", "-q", "-D", "twin"]);
    let single = fetched(&fx, &dir);
    assert_eq!(single["commit"], commit, "{single}");

    std::fs::write(upstream.join("note.txt"), "tip moved off every branch\n").unwrap();
    fx.git(&upstream, &["add", "-A"]);
    fx.git(&upstream, &["commit", "-q", "-m", "detached only"]);
    let off = fetched(&fx, &dir);
    assert!(off["commit"].is_null(), "{off}");
}

#[test]
fn fetch_applies_the_ambiguous_detached_head_policy_on_the_first_clone_too() {
    let fx = Fixture::new();
    let (upstream, commit) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "--detach"]);
    fx.git(&upstream, &["branch", "-q", "twin"]);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);

    for cloned in [true, false, false] {
        let payload = fetched(&fx, &dir);
        assert_eq!(payload["cloned"], cloned);
        assert!(payload["commit"].is_null(), "{payload}");
    }

    fx.git(&upstream, &["branch", "-q", "-D", "twin"]);
    let single = fetched(&fx, &dir);
    assert_eq!(single["commit"], commit, "{single}");
}

#[test]
fn paused_fetch_guard_handles_exit_timeout_and_unwind() {
    let fx = Fixture::new();
    let ready = fx.elsewhere("guard-ready");
    let release = fx.elsewhere("guard-release");
    let mut exited = PausedFetch {
        child: ChildGuard::new(fx.command("sh").args(["-c", "exit 7"]).spawn().unwrap()),
        release: release.clone(),
    };
    let started = std::time::Instant::now();
    assert!(
        exited
            .wait_ready(&ready, std::time::Duration::from_secs(5))
            .unwrap_err()
            .contains("exited")
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    drop(exited);
    // Releasing after the reader has exited must also be nonblocking.
    assert!(release.is_file());
    std::fs::remove_file(&release).unwrap();

    let script = format!(
        "while [ ! -f {release:?} ]; do sleep 0.01; done",
        release = release.display().to_string()
    );
    let child = fx.command("sh").args(["-c", &script]).spawn().unwrap();
    let pid = child.id();
    let mut missing = PausedFetch {
        child: ChildGuard::new(child),
        release: release.clone(),
    };
    assert!(
        missing
            .wait_ready(&ready, std::time::Duration::from_millis(100))
            .unwrap_err()
            .contains("timed out")
    );
    drop(missing);
    assert!(
        !fx.command("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .unwrap()
            .success()
    );
    std::fs::remove_file(&release).unwrap();

    let script = format!(
        ": > {ready:?}; {script}",
        ready = ready.display().to_string()
    );
    let child = fx.command("sh").args(["-c", &script]).spawn().unwrap();
    let pid = child.id();
    let result = std::panic::catch_unwind(|| {
        let mut paused = PausedFetch {
            child: ChildGuard::new(child),
            release: release.clone(),
        };
        paused
            .wait_ready(&ready, std::time::Duration::from_secs(5))
            .unwrap();
        panic!("injected harness failure");
    });
    assert!(result.is_err());
    assert!(release.is_file());
    assert!(
        !fx.command("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn sync_cannot_read_a_first_clone_during_default_discovery() {
    for (fail, unwind) in [(true, false), (false, false), (true, true)] {
        let fx = Fixture::new();
        let (upstream, _) = canon(&fx);
        fx.git(&upstream, &["checkout", "-q", "--detach"]);
        fx.git(&upstream, &["branch", "-q", "twin"]);
        let url = served(&fx, "canon", &upstream);
        let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
        let script = fx.elsewhere("upload-pack");
        let entered = fx.elsewhere("entered");
        let release = fx.elsewhere("release");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho $$ > {staged:?} && mv {staged:?} {entered:?} || exit 1\ni=0\nwhile [ ! -f {release:?} ]; do\n [ -d {folder:?} ] || exit 1\n [ \"$i\" -lt 2000 ] || exit 1\n i=$((i + 1))\n sleep 0.01\ndone\n{}\n",
                if fail {
                    "echo injected >&2; exit 1"
                } else {
                    "exec git-upload-pack \"$@\""
                },
                entered = entered.display().to_string(),
                staged = entered.with_extension("tmp").display().to_string(),
                release = release.display().to_string(),
                folder = release.parent().unwrap().display().to_string(),
            ),
        )
        .unwrap();
        chmod(&fx, "700", &script);
        let config = fx.home().join(".gitconfig");
        let mut gitconfig = std::fs::read_to_string(&config).unwrap();
        gitconfig.push_str(&format!(
            "[remote \"origin\"]\n\tuploadpack = {}\n",
            script.display()
        ));
        std::fs::write(&config, gitconfig).unwrap();
        let mut fetch = PausedFetch {
            child: ChildGuard::new(
                fx.cmd(&["fetch", "--json"])
                    .current_dir(&dir)
                    .spawn()
                    .unwrap(),
            ),
            release,
        };
        fetch
            .wait_ready(&entered, std::time::Duration::from_secs(20))
            .unwrap();
        if unwind {
            let fetch_pid = fetch.child.child().id();
            let shim_pid = std::fs::read_to_string(&entered).unwrap();
            let result = std::panic::catch_unwind(|| {
                let _fetch = fetch;
                panic!("injected failure after discovery readiness");
            });
            assert!(result.is_err());
            for pid in [fetch_pid.to_string(), shim_pid.trim().to_owned()] {
                assert!(
                    !fx.command("kill")
                        .args(["-0", &pid])
                        .output()
                        .unwrap()
                        .status
                        .success(),
                    "process {pid} survived unwind"
                );
            }
            continue;
        }
        let during = run_in(&fx, &dir, &["sync", "--json"]);
        let vendored = dir.join("docs/standards/canon.lock").exists();
        fetch.release().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let status = loop {
            if let Some(status) = fetch.child.child().try_wait().unwrap() {
                break status;
            }
            assert!(std::time::Instant::now() < deadline, "fetch did not finish");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(during.status.code(), Some(1), "{}", text(&during.stdout));
        let error: serde_json::Value = serde_json::from_slice(&during.stderr).unwrap();
        assert_eq!(error["code"], "canon_not_fetched", "{error}");
        assert!(!vendored, "sync vendored the provisional default");
        assert_eq!(status.success(), !fail);
        let after = run_in(&fx, &dir, &["sync", "--json"]);
        assert_eq!(after.status.code(), Some(1), "{}", text(&after.stdout));
    }
}

/// Build a process-local syscall probe: unlike the core's thread-local unit
/// probes, this also exercises the shipped binary and the real worktree code.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn matrix_probe(fx: &Fixture) -> PathBuf {
    let source = fx.elsewhere("matrix-probe.c");
    let library = fx.elsewhere("matrix-probe.so");
    std::fs::write(
        &source,
        r#"
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#ifdef __APPLE__
#define INTERPOSE(replacement, original) \
    __attribute__((used)) static struct { const void *replacement; const void *original; } \
    interpose_##original __attribute__((section("__DATA,__interpose"))) = { \
        (const void *)&replacement, (const void *)&original };
#define rename probe_rename
#define unlink probe_unlink
#define unlinkat probe_unlinkat
#define fsync probe_fsync
/* Under __interpose, dlsym(RTLD_NEXT, ...) hands back the interposed function
 * itself, so a replacement that looked its original up that way would call
 * itself until the stack overflowed. dyld does not interpose calls made from
 * the interposing image, so take the real functions' addresses directly. */
static void *original(const char *name);
#define LOOKUP(name) original(#name)
#else
#define LOOKUP(name) dlsym(RTLD_NEXT, #name)
#endif

static int marker_unlinked;
static int mode(const char *name) {
    const char *value = getenv("MATRIX_STEP");
    return value && !strcmp(value, name);
}
static int staging(const char *path) { return strstr(path, ".clone") != NULL; }
int rename(const char *from, const char *to) {
    static int (*real_rename)(const char *, const char *);
    if (!real_rename) real_rename = LOOKUP(rename);
    if ((mode("publish") && staging(from) && !staging(to)) ||
        (mode("withdraw-rename") && !staging(from) && staging(to))) {
        errno = EIO; return -1;
    }
    int result = real_rename(from, to);
    if (!result && mode("peer") && !staging(from) && staging(to)) {
        const char *ready = getenv("MATRIX_READY"), *release = getenv("MATRIX_RELEASE");
        int fd = open(ready, O_WRONLY | O_CREAT | O_EXCL, 0600);
        if (fd >= 0) close(fd);
        for (int i = 0; i < 2000 && access(release, F_OK); i++) usleep(10000);
    }
    return result;
}
int unlink(const char *path) {
    static int (*real_unlink)(const char *);
    if (!real_unlink) real_unlink = LOOKUP(unlink);
    int result = real_unlink(path);
    if (!result && mode("marker") && strstr(path, ".canon-unsettled")) marker_unlinked = 1;
    return result;
}
int fsync(int fd) {
    static int (*real_fsync)(int);
    if (!real_fsync) real_fsync = LOOKUP(fsync);
    if (marker_unlinked) { marker_unlinked = 0; errno = EIO; return -1; }
    return real_fsync(fd);
}
int unlinkat(int fd, const char *path, int flags) {
    static int (*real_unlinkat)(int, const char *, int);
    if (!real_unlinkat) real_unlinkat = LOOKUP(unlinkat);
    if (mode("withdraw-remove")) {
        char link[64], parent[4096];
        ssize_t len;
#ifdef __APPLE__
        (void)link;
        len = fcntl(fd, F_GETPATH, parent) == 0 ? (ssize_t)strlen(parent) : -1;
#else
        snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
        len = readlink(link, parent, sizeof parent - 1);
#endif
        if (len >= 0) { parent[len] = 0; if (staging(parent)) { errno = EIO; return -1; } }
    }
    return real_unlinkat(fd, path, flags);
}
#ifdef __APPLE__
#undef rename
#undef unlink
#undef unlinkat
#undef fsync
static void *original(const char *name) {
    if (!strcmp(name, "rename")) return (void *)&rename;
    if (!strcmp(name, "unlink")) return (void *)&unlink;
    if (!strcmp(name, "unlinkat")) return (void *)&unlinkat;
    if (!strcmp(name, "fsync")) return (void *)&fsync;
    abort();
}
/* Rust's sync_all flushes with fcntl(F_FULLFSYNC) on macOS, not fsync, so the
 * marker step fails that flush too. */
#include <stdarg.h>
int probe_fcntl(int fd, int cmd, ...) {
    va_list args;
    va_start(args, cmd);
    void *arg = va_arg(args, void *);
    va_end(args);
    if (cmd == F_FULLFSYNC && marker_unlinked) { marker_unlinked = 0; errno = EIO; return -1; }
    return fcntl(fd, cmd, arg);
}
INTERPOSE(probe_fcntl, fcntl)
INTERPOSE(probe_rename, rename)
INTERPOSE(probe_unlink, unlink)
INTERPOSE(probe_unlinkat, unlinkat)
INTERPOSE(probe_fsync, fsync)
#endif
"#,
    )
    .unwrap();
    let mut cc = fx.command("cc");
    if cfg!(target_os = "macos") {
        cc.arg("-dynamiclib");
    } else {
        cc.args(["-shared", "-fPIC"]);
    }
    cc.arg("-o").arg(&library).arg(&source);
    if cfg!(target_os = "linux") {
        cc.arg("-ldl");
    }
    let built = cc.output().unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));
    library
}

/// A first fetch exposes only a settled mirror to the following sync.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn first_fetch_failure_matrix() {
    for step in [
        "success",
        "clone",
        "discovery",
        "publish",
        "marker",
        "withdraw-rename",
        "withdraw-remove",
        "peer",
    ] {
        let fx = Fixture::new();
        let (upstream, commit) = canon(&fx);
        let url = served(&fx, "matrix", &upstream);
        let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
        let script = fx.elsewhere("matrix-upload-pack");
        std::fs::write(
            &script,
            if matches!(
                step,
                "discovery" | "withdraw-rename" | "withdraw-remove" | "peer"
            ) {
                "#!/bin/sh\necho injected-discovery >&2\nexit 1\n"
            } else {
                "#!/bin/sh\nexec git-upload-pack \"$@\"\n"
            },
        )
        .unwrap();
        chmod(&fx, "700", &script);
        let config = fx.home().join(".gitconfig");
        let mut gitconfig = std::fs::read_to_string(&config).unwrap();
        gitconfig.push_str(&format!(
            "[remote \"origin\"]\n\tuploadpack = {}\n",
            script.display()
        ));
        std::fs::write(&config, gitconfig).unwrap();

        if step == "clone" {
            std::fs::rename(&upstream, upstream.with_extension("hidden")).unwrap();
        }
        let probe = matrix_probe(&fx);
        let mut command = fx.cmd(&["fetch", "--json"]);
        command
            .current_dir(&dir)
            .env(
                if cfg!(target_os = "macos") {
                    "DYLD_INSERT_LIBRARIES"
                } else {
                    "LD_PRELOAD"
                },
                &probe,
            )
            .env("MATRIX_STEP", step)
            .env("MATRIX_READY", fx.elsewhere("ready"))
            .env("MATRIX_RELEASE", fx.elsewhere("release"));
        let fetched = if step == "peer" {
            use std::process::Stdio;
            let mut paused = PausedFetch {
                child: ChildGuard::new(
                    command
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped())
                        .spawn()
                        .unwrap(),
                ),
                release: fx.elsewhere("release"),
            };
            paused
                .wait_ready(&fx.elsewhere("ready"), std::time::Duration::from_secs(20))
                .unwrap();
            // The first attempt has withdrawn its clone; a separate successful
            // fetch owns the public path before the first resumes cleanup.
            std::fs::write(&script, "#!/bin/sh\nexec git-upload-pack \"$@\"\n").unwrap();
            let peer = run_in(&fx, &dir, &["fetch", "--json"]);
            assert_eq!(peer.status.code(), Some(0), "{}", text(&peer.stderr));
            paused.release().unwrap();
            // Drain while the guard remains responsible for the child.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while paused.child.child().try_wait().unwrap().is_none() {
                assert!(std::time::Instant::now() < deadline, "withdrawal timed out");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            use std::io::Read as _;
            let child = paused.child.child();
            let status = child.wait().unwrap();
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            child
                .stdout
                .take()
                .unwrap()
                .read_to_end(&mut stdout)
                .unwrap();
            child
                .stderr
                .take()
                .unwrap()
                .read_to_end(&mut stderr)
                .unwrap();
            Output {
                status,
                stdout,
                stderr,
            }
        } else {
            command.output().unwrap()
        };
        if step == "clone" {
            std::fs::rename(upstream.with_extension("hidden"), &upstream).unwrap();
        }
        let synced = run_in(&fx, &dir, &["sync", "--json"]);
        if step != "success" && step != "peer" {
            assert_eq!(
                fetched.status.code(),
                Some(1),
                "{step}: {}",
                text(&fetched.stderr)
            );
            let error = text(&fetched.stderr);
            match step {
                "clone" => assert!(error.contains("git_failed"), "{error}"),
                "discovery" | "withdraw-rename" | "withdraw-remove" => {
                    assert!(error.contains("injected-discovery"), "{error}");
                }
                "publish" | "marker" => assert!(error.contains("Input/output error"), "{error}"),
                _ => unreachable!("unexpected failure row {step}"),
            }
            assert_eq!(synced.status.code(), Some(1), "{}", text(&synced.stderr));
            let sync_error: serde_json::Value = serde_json::from_slice(&synced.stderr).unwrap();
            assert_eq!(sync_error["code"], "canon_not_fetched", "{sync_error}");
            assert!(!dir.join("docs/standards/canon.lock").exists());
            let canons = fx.root().join("canons");
            let paths: Vec<_> = std::fs::read_dir(&canons)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            if step == "withdraw-rename" {
                assert_eq!(paths.len(), 1, "{error}");
                assert!(paths[0].join(".canon-unsettled").exists(), "{error}");
                assert!(
                    error.contains("final mirror key remains occupied"),
                    "{error}"
                );
                assert!(error.contains("unsettled marker is present"), "{error}");
                assert!(error.contains(&paths[0].display().to_string()), "{error}");
            } else if step == "withdraw-remove" {
                assert_eq!(paths.len(), 1, "{error}");
                assert!(
                    paths[0]
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .ends_with(".clone")
                );
                assert!(paths[0].join(".canon-unsettled").exists());
                assert!(
                    error.contains("private staging directory remains"),
                    "{error}"
                );
                assert!(error.contains("unsettled marker is present"), "{error}");
                assert!(error.contains(&paths[0].display().to_string()), "{error}");
                assert!(
                    error.contains("retry the fetch without removing it"),
                    "{error}"
                );
            } else {
                assert!(paths.is_empty(), "{step}: {paths:?}: {error}");
            }
            if step != "withdraw-rename" {
                std::fs::write(&script, "#!/bin/sh\nexec git-upload-pack \"$@\"\n").unwrap();
                let retry = run_in(&fx, &dir, &["fetch", "--json"]);
                assert_eq!(
                    retry.status.code(),
                    Some(0),
                    "{step}: {}",
                    text(&retry.stderr)
                );
                assert_eq!(
                    run_in(&fx, &dir, &["sync", "--json"]).status.code(),
                    Some(0)
                );
            } else {
                let retry = run_in(&fx, &dir, &["fetch", "--json"]);
                assert_eq!(retry.status.code(), Some(1), "{}", text(&retry.stderr));
                assert!(paths[0].join(".canon-unsettled").is_file());
            }
        } else {
            let canons = fx.root().join("canons");
            let paths: Vec<_> = std::fs::read_dir(canons)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            assert_eq!(paths.len(), 1, "{step}: {paths:?}");
            let mirror = &paths[0];
            if step == "peer" {
                assert_eq!(fetched.status.code(), Some(1), "{}", text(&fetched.stderr));
                let error = text(&fetched.stderr);
                assert!(
                    error.contains("final mirror key remains occupied"),
                    "{error}"
                );
                assert!(error.contains("unsettled marker is absent"), "{error}");
                assert!(error.contains(&mirror.display().to_string()), "{error}");
            } else {
                assert_eq!(fetched.status.code(), Some(0), "{}", text(&fetched.stderr));
            }
            assert!(mirror.join(".git").exists());
            assert!(!mirror.join(".canon-unsettled").exists());
            assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
            let payload: serde_json::Value = serde_json::from_slice(&synced.stdout).unwrap();
            assert_eq!(payload["commit"], commit);
            assert!(dir.join("docs/standards/canon.lock").exists());
        }
    }
}

#[test]
fn a_first_fetch_failing_in_default_discovery_exposes_no_mirror_to_sync() {
    let fx = Fixture::new();
    let (upstream, commit) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "--detach"]);
    fx.git(&upstream, &["branch", "-q", "twin"]);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    // Git's clone ignores the configured `uploadpack`, while the `ls-remote` of
    // default discovery uses it: that one fails while `fail` exists.
    let script = fx.elsewhere("upload-pack");
    let fail = fx.elsewhere("upload-fail");
    std::fs::write(&fail, "").unwrap();
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nif [ -f {fail:?} ]; then\n echo injected >&2\n exit 1\nfi\nexec git-upload-pack \"$@\"\n",
            fail = fail.display().to_string(),
        ),
    )
    .unwrap();
    chmod(&fx, "700", &script);
    let config = fx.home().join(".gitconfig");
    let mut gitconfig = std::fs::read_to_string(&config).unwrap();
    gitconfig.push_str(&format!(
        "[remote \"origin\"]\n\tuploadpack = {}\n",
        script.display()
    ));
    std::fs::write(&config, gitconfig).unwrap();

    let failed = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed.stderr));
    let error: serde_json::Value = serde_json::from_slice(&failed.stderr).unwrap();
    assert_eq!(error["code"], "git_failed", "{error}");
    assert!(error.to_string().contains("injected"), "{error}");

    let refused = run_in(&fx, &dir, &["sync", "--json"]);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stderr));
    let error: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_fetched", "{error}");
    assert!(!dir.join("canon.lock").exists(), "a sync vendored");

    std::fs::remove_file(&fail).unwrap();
    for cloned in [true, false] {
        let payload = fetched(&fx, &dir);
        assert_eq!(payload["cloned"], cloned);
        assert!(payload["commit"].is_null(), "{payload}");
    }
    fx.git(&upstream, &["branch", "-q", "-D", "twin"]);
    assert_eq!(fetched(&fx, &dir)["commit"], commit);
}

/// `path` through its nearest existing ancestor's physical path: git
/// matches an `includeIf "gitdir:"` against the resolved Git directory, and
/// a temp root on macOS sits under the `/var` link to `/private/var`.
fn physical(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut rest = Vec::new();
    while !existing.exists() {
        rest.push(existing.file_name().unwrap());
        existing = existing.parent().unwrap();
    }
    let mut resolved = std::fs::canonicalize(existing).unwrap();
    resolved.extend(rest.into_iter().rev());
    resolved
}

#[test]
fn a_first_fetch_honors_a_config_include_scoped_to_its_mirror_in_discovery() {
    let fx = Fixture::new();
    let (upstream, commit) = canon(&fx);
    fx.git(&upstream, &["checkout", "-q", "--detach"]);
    fx.git(&upstream, &["branch", "-q", "twin"]);
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let canons = fx.root().join("canons");
    // An upload-pack that fails while `fail` exists, reached only through an
    // include that applies to the published mirror's Git directory.
    let script = fx.elsewhere("upload-pack");
    let fail = fx.elsewhere("upload-fail");
    std::fs::write(&fail, "").unwrap();
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nif [ -f {fail:?} ]; then\n echo injected >&2\n exit 1\nfi\nexec git-upload-pack \"$@\"\n",
            fail = fail.display().to_string(),
        ),
    )
    .unwrap();
    chmod(&fx, "700", &script);
    let included = fx.elsewhere("mirror.gitconfig");
    std::fs::write(
        &included,
        format!("[remote \"origin\"]\n\tuploadpack = {}\n", script.display()),
    )
    .unwrap();
    let config = fx.home().join(".gitconfig");
    let mut gitconfig = std::fs::read_to_string(&config).unwrap();
    gitconfig.push_str(&format!(
        "[includeIf \"gitdir:{}/example.invalid-*/\"]\n\tpath = {}\n",
        physical(&canons).display(),
        included.display()
    ));
    std::fs::write(&config, gitconfig).unwrap();

    let failed = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed.stderr));
    let error: serde_json::Value = serde_json::from_slice(&failed.stderr).unwrap();
    assert_eq!(error["code"], "git_failed", "{error}");
    assert!(error.to_string().contains("injected"), "{error}");
    assert!(entries(&canons).is_empty(), "{:?}", entries(&canons));
    let refused = run_in(&fx, &dir, &["sync", "--json"]);
    let error: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_fetched", "{error}");

    std::fs::remove_file(&fail).unwrap();
    let payload = fetched(&fx, &dir);
    assert_eq!(payload["cloned"], true);
    assert!(payload["commit"].is_null(), "{payload}");
    assert_eq!(entries(&canons).len(), 1, "{:?}", entries(&canons));
    fx.git(&upstream, &["branch", "-q", "-D", "twin"]);
    assert_eq!(fetched(&fx, &dir)["commit"], commit);
}

/// The names in `dir`, sorted, hidden ones included.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_first_fetch_of_a_key_at_the_component_limit_clones_and_publishes_it() {
    let fx = Fixture::new();
    let (upstream, commit) = canon(&fx);
    // `example.invalid-`, the name, `-` and 8 hex digits: a 255-byte key, the
    // longest one name a filesystem component may hold.
    let name = "a".repeat(230);
    let url = served(&fx, &name, &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let canons = fx.root().join("canons");
    // Default discovery fails while `fail` exists, as in the test above.
    let script = fx.elsewhere("upload-pack");
    let fail = fx.elsewhere("upload-fail");
    std::fs::write(&fail, "").unwrap();
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nif [ -f {fail:?} ]; then\n echo injected >&2\n exit 1\nfi\nexec git-upload-pack \"$@\"\n",
            fail = fail.display().to_string(),
        ),
    )
    .unwrap();
    chmod(&fx, "700", &script);
    let config = fx.home().join(".gitconfig");
    let mut gitconfig = std::fs::read_to_string(&config).unwrap();
    gitconfig.push_str(&format!(
        "[remote \"origin\"]\n\tuploadpack = {}\n",
        script.display()
    ));
    std::fs::write(&config, gitconfig).unwrap();

    // A failed first fetch publishes no mirror and leaves no staging directory.
    let failed = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed.stderr));
    let error: serde_json::Value = serde_json::from_slice(&failed.stderr).unwrap();
    assert_eq!(error["code"], "git_failed", "{error}");
    assert!(error.to_string().contains("injected"), "{error}");
    assert!(entries(&canons).is_empty(), "{:?}", entries(&canons));
    let refused = run_in(&fx, &dir, &["sync", "--json"]);
    let error: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "canon_not_fetched", "{error}");

    std::fs::remove_file(&fail).unwrap();
    let payload = fetched(&fx, &dir);
    assert_eq!(payload["cloned"], true);
    assert_eq!(payload["commit"], commit);
    let mirror = PathBuf::from(payload["mirror"].as_str().unwrap());
    let key = mirror.file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(key.len(), 255, "{key}");
    assert!(
        key.starts_with(&format!("example.invalid-{name}-")),
        "{key}"
    );
    assert_eq!(entries(&canons), vec![key], "a staging directory was left");
    let synced = run_in(&fx, &dir, &["sync", "--json"]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    let synced: serde_json::Value = serde_json::from_slice(&synced.stdout).unwrap();
    assert_eq!(synced["commit"], commit);
}

#[test]
fn credentials_never_reach_git_or_reports() {
    let fx = Fixture::new();
    let (source, _) = canon(&fx);
    let local = source.to_str().unwrap();
    let url = served(&fx, "safe", &source);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let log = fx.elsewhere("argv");
    let bin = fx.elsewhere("recorder/git");
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap();
    support::write_executable(
        &bin,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> {log:?}\ncase \"$*\" in *canary*) exit 1;; esac\nPATH={inherited:?} exec git \"$@\"\n"
        ),
    );
    let mut path = bin.parent().unwrap().as_os_str().to_owned();
    path.push(":");
    path.push(inherited);
    let run = |args: &[&str]| {
        let out = fx
            .cmd(args)
            .current_dir(&dir)
            .env("PATH", &path)
            .output_with_deadline()
            .unwrap();
        assert!(
            !std::fs::read_to_string(&log)
                .unwrap_or_default()
                .contains("canary"),
            "Git argv"
        );
        assert!(!text(&out.stdout).contains("canary"));
        assert!(!text(&out.stderr).contains("canary"));
        out
    };
    let declaration = dir.join("canon.toml");
    let safe = std::fs::read_to_string(&declaration).unwrap();
    let unsafe_urls = [
        "https://canary:pass@example.invalid/repo",
        "https://canary@example.invalid/repo",
        "https://user:p%40canary@example.invalid/repo",
        "https://user%3Acanary%40example.invalid/repo",
        "ssh://git:canary@[::1]/repo",
        "ssh://git%3acanary@host/repo",
        "git:canary@host:repo",
        "git%40canary@host:repo",
        "git@canary%40host:repo",
        "git:canary%40[::1]:repo",
        "[canary%40::1]:repo",
        "[user:canary%40host:22/x]:y",
        "[user:canary]:pw%40host:repo",
        "[user]:canary%40host:repo",
    ];
    let refuse = || {
        for unsafe_url in unsafe_urls {
            std::fs::write(&declaration, safe.replace(&url, unsafe_url)).unwrap();
            for args in [
                &["fetch", "--json"][..],
                &["sync", "--json"],
                &["sync", "--canon", local, "--json"],
            ] {
                let out = run(args);
                assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
                let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
                assert_eq!(error["code"], "canon_url_invalid");
            }
        }
    };
    refuse();
    assert!(!fx.root().join("canons").exists());
    std::fs::write(&declaration, &safe).unwrap();
    let first = run(&["fetch", "--json"]);
    let payload: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    let mirror = PathBuf::from(payload["mirror"].as_str().unwrap());
    assert!(run(&["fetch"]).status.success());
    assert!(run(&["sync"]).status.success());
    assert!(run(&["sync", "--canon", local]).status.success());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains(&url) && calls.contains("clone") && calls.contains("ls-remote"));
    refuse();
    let explicit = run(&["check", "--canon", local, "--json"]);
    assert!(text(&explicit.stderr).contains("canon_url_invalid"));
    let offline = run(&["check", "--json"]);
    assert!(offline.status.success(), "{offline:?}");
    assert!(text(&offline.stderr).contains("canon_url_invalid"));
    let config = std::fs::read_to_string(mirror.join(".git/config")).unwrap();
    assert!(config.contains(&url) && !config.contains("canary"));
    std::fs::write(&declaration, &safe).unwrap();
    let config_path = mirror.join(".git/config");
    std::fs::write(config_path, config.replace(&url, unsafe_urls[0])).unwrap();
    for command in ["fetch", "sync"] {
        let mismatch = run(&[command, "--json"]);
        assert_eq!(mismatch.status.code(), Some(1));
        assert!(text(&mismatch.stderr).contains("mirror_mismatch"));
    }
    let check = run(&["check", "--json"]);
    assert!(check.status.success() && text(&check.stderr).contains("mirror_mismatch"));
    assert!(
        !std::fs::read_to_string(fx.root().join("audit.jsonl"))
            .unwrap()
            .contains("canary")
    );
}

#[test]
fn fetch_uses_only_https_ssh_and_git_and_refuses_a_mirror_of_another_url() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let local = adopter(&fx, "local", &canon, &["STD-01"]);
    let helper = adopter_of(&fx, "helper", "fd::17", &["STD-01"]);
    let file = adopter_of(
        &fx,
        "file",
        &format!("file://{}", canon.display()),
        &["STD-01"],
    );
    let url = served(&fx, "canon", &canon);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let fetched = run_in(&fx, &dir, &["fetch", "--json"]);
    assert_eq!(fetched.status.code(), Some(0), "{}", text(&fetched.stderr));
    let fetched: serde_json::Value = serde_json::from_slice(&fetched.stdout).unwrap();
    let mirror = PathBuf::from(fetched["mirror"].as_str().unwrap());
    fx.git(
        &mirror,
        &[
            "config",
            "remote.origin.url",
            "https://user:canary@example.invalid/other",
        ],
    );

    // Even a matching final entry must not conceal the first fetch URL.
    fx.git(&mirror, &["config", "--add", "remote.origin.url", &url]);
    let refetch = run_in(&fx, &dir, &["fetch", "--json"]);
    let resync = run_in(&fx, &dir, &["sync", "--json"]);

    for unsupported in [&local, &helper, &file] {
        let out = run_in(&fx, unsupported, &["fetch", "--json"]);
        assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "canon_url_unsupported");
    }
    assert!(!fx.root().join("canons").join("fd").exists());
    for out in [refetch, resync] {
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "mirror_mismatch");
        assert!(!text(&out.stderr).contains("canary"));
    }
}

#[test]
fn an_ipv6_literal_canon_url_that_git_reads_fetches_and_syncs_and_a_helper_is_still_refused() {
    let fx = Fixture::new();
    let (canon, first) = canon(&fx);
    // Git reads a bracketed IPv6 literal in the `ssh://` form and in the scp
    // form; each `insteadOf` makes the URL a local clone, so no network is reached.
    let ssh = "ssh://git@[::1]/canon.git";
    let scp = "git@[::1]:canon.git";
    for (name, url) in [
        ("ssh", ssh),
        ("scp", scp),
        ("scp-path-escape", "git@host:repo%40name.git"),
        ("scp-loginless-path-escape", "host:repo%40name.git"),
        ("scp-ipv6-path-escape", "[2001:db8::1]:repo%40notes:old.git"),
        ("native", "git://host/canon"),
    ] {
        serve_as(&fx, url, &canon);
        let dir = adopter_of(&fx, name, url, &["STD-01"]);
        let fetched = run_in(&fx, &dir, &["fetch", "--json"]);
        assert_eq!(fetched.status.code(), Some(0), "{}", text(&fetched.stderr));
        let synced = run_in(&fx, &dir, &["sync", "--json"]);
        assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
        let synced: serde_json::Value = serde_json::from_slice(&synced.stdout).unwrap();
        assert_eq!(synced["commit"], first.as_str(), "{synced}");
        let explicit = run_in(
            &fx,
            &dir,
            &["sync", "--canon", canon.to_str().unwrap(), "--json"],
        );
        assert_eq!(
            explicit.status.code(),
            Some(0),
            "{}",
            text(&explicit.stderr)
        );
        // A second sync runs with the lock the first one wrote.
        let pinned = run_in(&fx, &dir, &["sync", "--json"]);
        assert_eq!(pinned.status.code(), Some(0), "{}", text(&pinned.stderr));
    }

    let helper = adopter_of(&fx, "helper", "ext::sh -c true", &["STD-01"]);
    let fetched = run_in(&fx, &helper, &["fetch", "--json"]);
    let synced = run_in(&fx, &helper, &["sync", "--json"]);
    for out in [fetched, synced] {
        assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "canon_url_unsupported", "{error}");
    }
}

/// `chmod <mode> <path>`, which must succeed.
fn chmod(fx: &Fixture, mode: &str, path: &Path) {
    let out = fx.command("chmod").arg(mode).arg(path).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// Whether `path` is executable, as `test -x` says.
fn executable(fx: &Fixture, path: &Path) -> bool {
    fx.command("test")
        .arg("-x")
        .arg(path)
        .status()
        .unwrap()
        .success()
}

#[test]
fn sync_replaces_an_empty_directory_or_a_stray_file_where_a_vendored_path_goes() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    let one = canon.join("standards/STD-01-todo-comments");
    let vendored = dir.join("docs/standards");
    std::fs::create_dir_all(one.join("examples")).unwrap();
    std::fs::write(one.join("examples/a.md"), "a\n").unwrap();
    commit(&fx, &canon, "examples");
    sync(&fx, &dir, &canon);
    std::fs::remove_dir_all(one.join("examples")).unwrap();
    commit(&fx, &canon, "no examples");
    sync(&fx, &dir, &canon);
    let pruned = !vendored.join("STD-01-todo-comments/examples").exists();
    // An empty directory an older sync left, holding only .DS_Store.
    std::fs::create_dir_all(vendored.join("STD-01-todo-comments/examples")).unwrap();
    std::fs::write(vendored.join("STD-01-todo-comments/examples/.DS_Store"), "").unwrap();
    std::fs::write(one.join("examples"), "now a file\n").unwrap();
    commit(&fx, &canon, "examples is a file");
    let to_file = sync(&fx, &dir, &canon);
    std::fs::remove_dir_all(vendored.join("instructions")).unwrap();
    std::fs::write(vendored.join("instructions"), "stray\n").unwrap();
    let over_stray = sync(&fx, &dir, &canon);
    let checked = check(&fx, &dir);

    assert!(pruned, "sync left the emptied examples/ behind");
    assert_eq!(
        to_file["removed"],
        serde_json::json!(["docs/standards/STD-01-todo-comments/examples"])
    );
    assert_eq!(
        std::fs::read_to_string(vendored.join("STD-01-todo-comments/examples")).unwrap(),
        "now a file\n"
    );
    assert_eq!(
        over_stray["removed"],
        serde_json::json!(["docs/standards/instructions"])
    );
    assert!(vendored.join("instructions/task-review.md").is_file());
    assert_eq!(checked.status.code(), Some(0), "{}", text(&checked.stderr));
}

#[test]
fn check_sh_ignores_ds_store_and_sync_applies_a_mode_only_change() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    let vendored = dir.join("docs/standards");
    std::fs::write(vendored.join(".DS_Store"), "finder\n").unwrap();
    std::fs::write(vendored.join("STD-01-todo-comments/.DS_Store"), "finder\n").unwrap();
    let with_ds_store = check(&fx, &dir);
    let why = "standards/STD-01-todo-comments/why.md";
    fx.command("chmod")
        .arg("+x")
        .arg(canon.join(why))
        .status()
        .unwrap();
    commit(&fx, &canon, "why.md is executable");
    sync(&fx, &dir, &canon);
    let fresh = adopter(&fx, "fresh", &canon, &["STD-01"]);
    sync(&fx, &fresh, &canon);
    let vendored_why = "docs/standards/STD-01-todo-comments/why.md";

    assert_eq!(
        with_ds_store.status.code(),
        Some(0),
        "{}",
        text(&with_ds_store.stderr)
    );
    assert!(executable(&fx, &fresh.join(vendored_why)));
    assert!(
        executable(&fx, &dir.join(vendored_why)),
        "an incremental sync kept the old mode"
    );
}

#[test]
fn check_sh_fails_closed_when_the_file_inventory_cannot_run() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    let mark = dir.join("ran-a-canon-script");
    let hidden = dir.join("docs/standards/hidden");

    let clean = check(&fx, &dir);
    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean.stderr));
    assert!(mark.exists(), "a clean check runs the portable checks");
    std::fs::remove_file(&mark).unwrap();

    // Hide an unlisted file where the inventory cannot list it: `find`
    // fails, so the scan cannot establish the full inventory.
    std::fs::create_dir_all(&hidden).unwrap();
    std::fs::write(hidden.join("extra.txt"), "unlisted\n").unwrap();
    chmod(&fx, "000", &hidden);

    let failed = check(&fx, &dir);
    let failed_stderr = text(&failed.stderr);
    chmod(&fx, "755", &hidden);

    assert_eq!(failed.status.code(), Some(2), "{failed_stderr}");
    assert!(
        failed_stderr.contains("file inventory failed"),
        "{failed_stderr}"
    );
    assert!(
        !mark.exists(),
        "check.sh ran a portable check without a full inventory"
    );

    // The same extra file with a readable inventory keeps its documented
    // result: unexpected files fail the check without running anything.
    let unlisted = check(&fx, &dir);
    let unlisted_stderr = text(&unlisted.stderr);

    assert_eq!(unlisted.status.code(), Some(1), "{unlisted_stderr}");
    assert!(
        unlisted_stderr.contains("is not listed in SHA256SUMS"),
        "{unlisted_stderr}"
    );
    assert!(
        !mark.exists(),
        "check.sh ran a portable check after an integrity failure"
    );
    std::fs::remove_dir_all(&hidden).unwrap();
    let restored = check(&fx, &dir);

    assert_eq!(
        restored.status.code(),
        Some(0),
        "{}",
        text(&restored.stderr)
    );
    assert!(
        mark.exists(),
        "a restored check runs the portable checks again"
    );
}

#[test]
fn check_sh_scan_leaves_no_file_of_its_own_in_a_writable_tmpdir_inside_the_vendored_tree() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    let vendored = dir.join("docs/standards");
    let mark = dir.join("ran-a-canon-script");
    let scan_in = |tmpdir: &Path| {
        fx.command("sh")
            .arg("docs/standards/check.sh")
            .env("TMPDIR", tmpdir)
            .current_dir(&dir)
            .output()
            .unwrap()
    };

    // The scan must not list a scratch file of its own as tampering.
    let inside = scan_in(&vendored);
    let inside_stderr = text(&inside.stderr);
    let scratch: Vec<String> = files(&vendored)
        .into_keys()
        .filter(|name| name.contains("canon-check"))
        .collect();

    assert_eq!(inside.status.code(), Some(0), "{inside_stderr}");
    assert!(mark.exists(), "a clean check runs the portable checks");
    assert!(scratch.is_empty(), "the scan left {scratch:?} behind");
    std::fs::remove_file(&mark).unwrap();

    // A genuine unlisted file, even one named like a scratch file, still fails.
    std::fs::write(vendored.join("canon-check.abc123"), "extra\n").unwrap();
    let extra = scan_in(&vendored);
    let extra_stderr = text(&extra.stderr);

    assert_eq!(extra.status.code(), Some(1), "{extra_stderr}");
    assert!(
        extra_stderr.contains("canon-check.abc123 is not listed in SHA256SUMS"),
        "{extra_stderr}"
    );
    assert!(
        !mark.exists(),
        "check.sh ran a portable check after an integrity failure"
    );
}

#[test]
fn sync_review_output_shows_each_note_joined_to_one_version() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    let dir_json = adopter(&fx, "repo-json", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    sync(&fx, &dir_json, &canon);
    let one = canon.join("standards/STD-01-todo-comments");
    let rules = std::fs::read_to_string(one.join("STD-01.md")).unwrap();
    std::fs::write(
        one.join("STD-01.md"),
        rules.replace("version: 1", "version: 2"),
    )
    .unwrap();
    std::fs::write(
        one.join("CHANGELOG.md"),
        "- v2 (2026-03-01): R1 names the tracker.\n  - R1 also names the tool.\n  - R2 gains an example.\n- v1 (2026-02-15): initial, R1 and R2.\n",
    )
    .unwrap();
    commit(&fx, &canon, "STD-01 v2 with three notes");
    let canon_arg = canon.display().to_string();

    let out = run_in(&fx, &dir, &["sync", "--canon", &canon_arg]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let review = text(&out.stderr);
    for note in [
        "R1 names the tracker",
        "R1 also names the tool",
        "R2 gains an example",
    ] {
        assert!(review.contains(note), "{note} missing from {review}");
    }

    let synced = sync(&fx, &dir_json, &canon);
    let entry = &synced["changelog"][0];
    assert_eq!(entry["version"], 2);
    let entry_text = entry["text"].as_str().unwrap();
    for note in [
        "R1 names the tracker",
        "R1 also names the tool",
        "R2 gains an example",
    ] {
        assert!(
            entry_text.contains(note),
            "{note} missing from {entry_text}"
        );
    }
}

#[test]
fn sync_refuses_an_instruction_file_overlapping_vendored_output_before_writing_anything() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let at = canon.display().to_string();

    // Direct overlap: the declaration names a vendored file as the
    // instruction file.
    let direct = fx.elsewhere("direct");
    std::fs::create_dir_all(&direct).unwrap();
    std::fs::write(
        direct.join("canon.toml"),
        format!(
            "[adopt]\ncanon = {:?}\nstandards = [\"STD-01\"]\npath = \"docs/standards\"\n\
             instruction_file = \"docs/standards/README.md\"\n",
            at,
        ),
    )
    .unwrap();
    std::fs::write(direct.join("AGENTS.md"), "# Agents\n\nKeep this.\n").unwrap();
    let before = files(&direct);
    let out = run_in(&fx, &direct, &["sync", "--canon", &at, "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "config_invalid");
    assert!(
        text(&out.stderr).contains("overlaps vendored"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(files(&direct), before, "a refused sync wrote");

    // Symlink-resolved overlap: the instruction file is a link to a
    // vendored file.
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    std::fs::remove_file(dir.join("AGENTS.md")).unwrap();
    std::os::unix::fs::symlink("docs/standards/README.md", dir.join("AGENTS.md")).unwrap();
    let before = files(&dir);
    let out = run_in(&fx, &dir, &["sync", "--canon", &at, "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "config_invalid");
    assert!(
        text(&out.stderr).contains("overlaps vendored"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(files(&dir), before, "a refused sync wrote");
}

#[test]
fn busy_sync_reports_holder_and_retry_hint() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "busy", &canon, &["STD-01"]);
    let before = files(&dir);
    let held = std::fs::File::open(&dir).unwrap();
    held.try_lock().unwrap();
    let at = canon.display().to_string();
    let out = run_in(&fx, &dir, &["sync", "--canon", &at, "--json"]);
    let stderr = text(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit");
    assert!(
        stderr.contains("another operation holds this repository's worktree lock"),
        "{stderr}"
    );
    assert!(
        stderr.contains("wait for any other operation to finish"),
        "{stderr}"
    );
    assert!(
        stderr.contains("review any intervening changes"),
        "{stderr}"
    );
    #[cfg(target_os = "linux")]
    support::assert_lock_holder(&stderr, &dir, std::process::id());
    assert_eq!(files(&dir), before);
    held.unlock().unwrap();
}

/// Start `canon sync --canon <canon> --to <rev> --json` in `dir` with a
/// `git` that pauses on its first call, and return once it is paused: the
/// sync has read the declaration and stamped what it writes, and reads the
/// canon next, without the worktree lock.
fn paused_sync(
    fx: &Fixture,
    dir: &Path,
    canon: &Path,
    rev: &str,
    ready: &Path,
    release: &Path,
) -> ChildGuard {
    use std::process::Stdio;

    let path = pause::pausing_git(fx, ready, release);
    let at = canon.display().to_string();
    let mut child = ChildGuard::new(
        fx.cmd(&["sync", "--canon", &at, "--to", rev, "--json"])
            .current_dir(dir)
            .env("PATH", path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    pause::within_wait(&mut child, ready).unwrap();
    child
}

/// Commit STD-01 at version 2 in `canon`, returning the commit.
fn bump(fx: &Fixture, canon: &Path) -> String {
    let rules = canon.join("standards/STD-01-todo-comments/STD-01.md");
    let original = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, original.replace("version: 1", "version: 2")).unwrap();
    commit(fx, canon, "version 2")
}

/// Two syncs of one adopter cannot interleave their writes: a sync paused in
/// its canon reads, which hold no lock, sees another sync write the copy
/// meanwhile and refuses under the lock, writing nothing over it.
#[test]
fn a_sync_whose_adopter_another_sync_wrote_meanwhile_writes_nothing() {
    let fx = Fixture::new();
    let (canon, first) = canon(&fx);
    let second = bump(&fx, &canon);
    let dir = adopter(&fx, "interleave", &canon, &["STD-01"]);
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = pause::Release::new(&release);
    let child = paused_sync(&fx, &dir, &canon, &second, &ready, &release);
    let (code, done) = sync_to(&fx, &dir, &canon, &first);
    let after = files(&dir);
    release_guard.signal();
    let out = child.finish();

    assert_eq!(code, Some(0), "{done}");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit", "{error}");
    assert!(
        error["error"]
            .as_str()
            .unwrap_or_default()
            .contains("changed since it was read; nothing was written"),
        "{error}"
    );
    assert_eq!(files(&dir), after, "the refused sync wrote");
    let lock = std::fs::read_to_string(dir.join("docs/standards/canon.lock")).unwrap();
    assert!(lock.contains(&first), "{lock}");
}

/// An instruction file absent when the sync stamped it, which becomes a link
/// that cannot be followed (here, one pointing outside the root) while the
/// sync is unlocked, is a concurrent edit: the sync refuses under the lock
/// before it removes or writes anything under `[adopt] path`.
#[test]
fn a_sync_whose_absent_instruction_file_became_an_unfollowable_link_writes_nothing() {
    use std::process::Stdio;

    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "unfollowable", &canon, &["STD-01"]);
    std::fs::remove_file(dir.join("AGENTS.md")).unwrap();
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = pause::Release::new(&release);
    // The sync follows the instruction file before `ls-remote` (its last git
    // call before the lock) and stamps it again under the lock.
    let path = pause::pausing_git_on(&fx, "ls-remote", &ready, &release);
    let at = canon.display().to_string();
    let mut child = ChildGuard::new(
        fx.cmd(&["sync", "--canon", &at, "--json"])
            .current_dir(&dir)
            .env("PATH", path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    pause::within_wait(&mut child, &ready).unwrap();
    let outside = fx.elsewhere("outside.md");
    std::fs::write(&outside, "# Outside\n").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("AGENTS.md")).unwrap();
    let before = files(&dir);
    release_guard.signal();
    let out = child.finish();

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit", "{error}");
    assert!(
        error["error"]
            .as_str()
            .unwrap_or_default()
            .contains("changed since it was read; nothing was written"),
        "{error}"
    );
    assert_eq!(files(&dir), before, "the refused sync wrote");
}

/// A dangling instruction file link: `AGENTS.md` points at `target`, absent
/// when the sync stamps it. `unfollowable` makes the target, or a component
/// above it, a link that cannot be followed while the sync is unlocked; the
/// sync refuses under the lock before it removes or writes anything.
fn a_sync_whose_dangling_link_target_became_unfollowable_writes_nothing(
    name: &str,
    target: &str,
    unfollowable: &str,
) {
    use std::process::Stdio;

    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, name, &canon, &["STD-01"]);
    std::fs::remove_file(dir.join("AGENTS.md")).unwrap();
    std::os::unix::fs::symlink(target, dir.join("AGENTS.md")).unwrap();
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = pause::Release::new(&release);
    // The sync follows the instruction file before `ls-remote` (its last git
    // call before the lock) and stamps it again under the lock.
    let path = pause::pausing_git_on(&fx, "ls-remote", &ready, &release);
    let at = canon.display().to_string();
    let mut child = ChildGuard::new(
        fx.cmd(&["sync", "--canon", &at, "--json"])
            .current_dir(&dir)
            .env("PATH", path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    pause::within_wait(&mut child, &ready).unwrap();
    let outside = fx.elsewhere("outside.md");
    std::fs::write(&outside, "# Outside\n").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join(unfollowable)).unwrap();
    let before = files(&dir);
    release_guard.signal();
    let out = child.finish();

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit", "{error}");
    assert!(
        error["error"]
            .as_str()
            .unwrap_or_default()
            .contains("changed since it was read; nothing was written"),
        "{error}"
    );
    assert_eq!(files(&dir), before, "the refused sync wrote");
}

#[test]
fn a_sync_whose_dangling_link_target_became_an_unfollowable_link_writes_nothing() {
    a_sync_whose_dangling_link_target_became_unfollowable_writes_nothing(
        "dangling",
        "CLAUDE.md",
        "CLAUDE.md",
    );
}

#[test]
fn a_sync_whose_dangling_link_target_lost_its_directory_to_a_link_writes_nothing() {
    a_sync_whose_dangling_link_target_became_unfollowable_writes_nothing(
        "dangling-directory",
        "sub/CLAUDE.md",
        "sub",
    );
}

/// A sync reading the canon holds no lock (STD-03 R1), so a check runs
/// meanwhile; with nothing written in between, the sync then writes.
#[test]
fn a_check_runs_while_a_sync_reads_the_canon() {
    let fx = Fixture::new();
    let (canon, first) = canon(&fx);
    let dir = adopter(&fx, "reading", &canon, &["STD-01"]);
    let (code, done) = sync_to(&fx, &dir, &canon, &first);
    assert_eq!(code, Some(0), "{done}");
    let second = bump(&fx, &canon);
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = pause::Release::new(&release);
    let child = paused_sync(&fx, &dir, &canon, &second, &ready, &release);
    let checked = run_in(&fx, &dir, &["check", "--json"]);
    release_guard.signal();
    let out = child.finish();

    assert_eq!(checked.status.code(), Some(0), "{}", text(&checked.stderr));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let synced: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(synced["commit"], second, "{synced}");
}

/// `canon sync --json` in `dir` against `canon`, its exit code and its error line.
fn sync_error(fx: &Fixture, dir: &Path, canon: &Path) -> (Option<i32>, serde_json::Value) {
    let canon = canon.display().to_string();
    let out = run_in(fx, dir, &["sync", "--canon", &canon, "--json"]);
    let error = serde_json::from_slice(&out.stderr).unwrap_or_default();
    (out.status.code(), error)
}

/// The message of an error line, which must name the format found and the
/// format this tool reads.
fn names_formats(error: &serde_json::Value, found: u32) {
    let message = error["error"].as_str().unwrap_or_default();
    assert!(
        message.contains(&format!("format {found} is not supported"))
            && message.contains("reads formats 1 and 2"),
        "{error}"
    );
}

#[test]
fn sync_refuses_an_adopter_file_of_a_later_format_and_writes_nothing() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    let later = config.replacen("[adopt]\n", "[adopt]\nformat = 3\nsurprise = true\n", 1);
    let combined = format!(
        "[canon]\nformat = 1\nname = \"x\"\n\n{}",
        config.replacen("[adopt]\n", "[adopt]\nformat = 3\n", 1)
    );

    for (text, found) in [(&later, 3), (&combined, 3)] {
        std::fs::write(dir.join("canon.toml"), text).unwrap();
        let before = tree(&dir);
        let (code, error) = sync_error(&fx, &dir, &canon);

        assert_eq!(code, Some(1), "{error}");
        assert_eq!(error["code"], "format_unsupported", "{error}");
        names_formats(&error, found);
        assert_eq!(tree(&dir), before, "the refusal wrote");
    }
    for (text, code) in [
        (config.replacen("[adopt]\n", "[adopt]\nformat = 1\n", 1), 0),
        (config, 0),
    ] {
        std::fs::write(dir.join("canon.toml"), text).unwrap();

        assert_eq!(sync_error(&fx, &dir, &canon).0, Some(code));
    }
}

#[test]
fn sync_refuses_a_lock_of_a_later_format_and_a_missing_lock_still_syncs() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    let lock = dir.join("docs/standards/canon.lock");
    let written = std::fs::read_to_string(&lock).unwrap();
    std::fs::write(&lock, written.replacen("format = 1", "format = 3", 1)).unwrap();
    let before = tree(&dir);

    let (code, error) = sync_error(&fx, &dir, &canon);

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "format_unsupported", "{error}");
    let message = error["error"].as_str().unwrap();
    assert!(message.contains("canon.lock"), "{message}");
    names_formats(&error, 3);
    assert_eq!(tree(&dir), before, "the refusal wrote");

    std::fs::remove_file(&lock).unwrap();
    let (code, error) = sync_error(&fx, &dir, &canon);

    assert_eq!(code, Some(0), "a missing lock still syncs: {error}");
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), written);
}

/// Each ref in the repository `dir`, with its commit, one per line.
fn refs(fx: &Fixture, dir: &Path) -> String {
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(["for-each-ref", "--format=%(objectname) %(refname)"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
}

/// Whether the repository `dir` holds the object `id`.
fn has_object(fx: &Fixture, dir: &Path, id: &str) -> bool {
    fx.command("git")
        .arg("-C")
        .arg(dir)
        .args(["cat-file", "-e", &format!("{id}^{{commit}}")])
        .output()
        .unwrap()
        .status
        .success()
}

/// `canon sync --canon <scratch> --to <rev> --json` in `dir`: the exit code
/// and the parsed stdout or stderr.
fn sync_to(
    fx: &Fixture,
    dir: &Path,
    scratch: &Path,
    rev: &str,
) -> (Option<i32>, serde_json::Value) {
    let scratch = scratch.display().to_string();
    let out = run_in(
        fx,
        dir,
        &["sync", "--canon", &scratch, "--to", rev, "--json"],
    );
    let shown = if out.status.success() {
        &out.stdout
    } else {
        &out.stderr
    };
    (
        out.status.code(),
        serde_json::from_slice(shown).unwrap_or_default(),
    )
}

#[test]
fn sync_pins_only_a_commit_its_declared_source_has() {
    let fx = Fixture::new();
    let (canon, first) = canon(&fx);
    // The declared source is a local bare repository; the sync reads a
    // scratch clone of it, as a sandboxed run that cannot push would.
    let upstream = fx.elsewhere("upstream.git");
    fx.git(
        fx.base(),
        &[
            "clone",
            "-q",
            "--bare",
            &canon.display().to_string(),
            &upstream.display().to_string(),
        ],
    );
    let scratch = fx.elsewhere("scratch");
    fx.git(
        fx.base(),
        &[
            "clone",
            "-q",
            &upstream.display().to_string(),
            &scratch.display().to_string(),
        ],
    );
    // The canon moves on upstream after the scratch clone was made, so the
    // branch tip the source advertises is not in the clone.
    let why = canon.join("standards/STD-02-copy/why.md");
    std::fs::write(&why, "# Why\n\nLater.\n").unwrap();
    let later = commit(&fx, &canon, "later upstream");
    fx.git(
        &canon,
        &[
            "push",
            "-q",
            &upstream.display().to_string(),
            "HEAD:refs/heads/main",
            "HEAD:refs/heads/master",
        ],
    );
    // A fix committed in the scratch clone and never pushed.
    std::fs::write(
        scratch.join("standards/STD-02-copy/why.md"),
        "# Why\n\nLocal fix.\n",
    )
    .unwrap();
    let local = commit(&fx, &scratch, "local fix");
    let dir = adopter(&fx, "repo", &upstream, &["STD-01", "STD-02"]);
    let scratch_refs = refs(&fx, &scratch);
    assert!(
        !has_object(&fx, &scratch, &later),
        "the clone starts without the source's tip"
    );

    let (reachable, synced) = sync_to(&fx, &dir, &scratch, &first);
    let pinned = files(&dir.join("docs/standards"));
    let guide = std::fs::read(dir.join("AGENTS.md")).unwrap();
    let (unpublished, refusal) = sync_to(&fx, &dir, &scratch, &local);
    let after_refusal = files(&dir.join("docs/standards"));
    let unread = fx.elsewhere("repo-unread");
    copy_dir_all(&dir, &unread);
    let missing = fx.elsewhere("no-such-canon.git");
    std::fs::write(
        unread.join("canon.toml"),
        format!(
            "[adopt]\ncanon = \"{}\"\nstandards = [\"STD-01\", \"STD-02\"]\n",
            missing.display()
        ),
    )
    .unwrap();
    let before_unread = files(&unread);
    let (unreadable, unreadable_error) = sync_to(&fx, &unread, &scratch, &first);

    assert_eq!(reachable, Some(0), "{synced}");
    assert_eq!(synced["commit"], first.as_str(), "{synced}");
    assert_ne!(first, later);
    assert_eq!(unpublished, Some(1), "{refusal}");
    assert_eq!(refusal["code"], "canon_commit_unpublished", "{refusal}");
    let message = refusal["error"].as_str().unwrap_or_default();
    assert!(message.contains(&local), "names the commit: {message}");
    assert!(
        message.contains("land the change in the canon, then run canon sync again"),
        "{message}"
    );
    assert_eq!(after_refusal, pinned, "the refused sync wrote");
    assert_eq!(std::fs::read(dir.join("AGENTS.md")).unwrap(), guide);
    assert!(
        text(&pinned["canon.lock"]).contains(&format!("commit = \"{first}\"")),
        "the lock still pins the published commit"
    );
    assert_ne!(unreadable, Some(0), "{unreadable_error}");
    assert_eq!(
        unreadable_error["code"], "canon_source_unreadable",
        "{unreadable_error}"
    );
    assert_eq!(
        files(&unread),
        before_unread,
        "the unreadable refusal wrote"
    );
    // The source is read without changing the clone's refs, but the check
    // fetched the advertised tip's objects into it: a refusal leaves the
    // adopter untouched, not the source clone's object store.
    assert_eq!(refs(&fx, &scratch), scratch_refs);
    assert!(
        has_object(&fx, &scratch, &later),
        "the provenance check fetched the missing tip into the clone"
    );
    assert!(
        message.contains("nothing was written to this repository"),
        "{message}"
    );
}

#[test]
fn a_shallow_clone_that_cannot_show_the_pin_on_its_source_never_calls_it_unpublished() {
    let fx = Fixture::new();
    let (canon, first) = canon(&fx);
    let upstream = fx.elsewhere("upstream.git");
    let upstream_arg = upstream.display().to_string();
    fx.git(
        fx.base(),
        &[
            "clone",
            "-q",
            "--bare",
            &canon.display().to_string(),
            &upstream_arg,
        ],
    );
    let why = canon.join("standards/STD-02-copy/why.md");
    std::fs::write(&why, "# Why\n\nLater.\n").unwrap();
    let later = commit(&fx, &canon, "later upstream");
    // The source's branches end at the later commit, and `old` keeps the
    // first one advertised until both clones below are made.
    fx.git(
        &canon,
        &[
            "push",
            "-q",
            &upstream_arg,
            "HEAD:refs/heads/main",
            "HEAD:refs/heads/master",
            &format!("{first}:refs/heads/old"),
        ],
    );
    // A depth-one clone of every branch holds both commits, each cut off
    // from its history; a full clone holds the whole history.
    let shallow = fx.elsewhere("shallow");
    fx.git(
        fx.base(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            "--no-single-branch",
            &format!("file://{upstream_arg}"),
            &shallow.display().to_string(),
        ],
    );
    let full = fx.elsewhere("full");
    fx.git(
        fx.base(),
        &["clone", "-q", &upstream_arg, &full.display().to_string()],
    );
    // Now the source advertises only the later tip.
    fx.git(&upstream, &["update-ref", "-d", "refs/heads/old"]);
    let held = fx
        .command("git")
        .arg("-C")
        .arg(&shallow)
        .args(["cat-file", "-t", &first])
        .output()
        .unwrap();
    let dir = adopter(&fx, "repo", &upstream, &["STD-01", "STD-02"]);
    let before = files(&dir);

    let (cut_off, refusal) = sync_to(&fx, &dir, &shallow, &first);
    let after_refusal = files(&dir);
    let (whole, synced) = sync_to(&fx, &dir, &full, &first);
    let (tip, at_tip) = sync_to(&fx, &dir, &shallow, &later);

    assert_eq!(
        text(&held.stdout).trim(),
        "commit",
        "the clone holds the pin"
    );
    assert_ne!(cut_off, Some(0), "{refusal}");
    assert_eq!(refusal["code"], "shallow_clone", "{refusal}");
    let message = refusal["error"].as_str().unwrap_or_default();
    assert!(message.contains(&first), "names the commit: {message}");
    assert!(
        message.contains("the canon clone is shallow"),
        "without --mirrors the refusal names the canon clone: {message}"
    );
    assert!(!message.contains("is not on"), "{message}");
    assert_eq!(after_refusal, before, "the undecided sync wrote");
    assert_eq!(whole, Some(0), "{synced}");
    assert_eq!(synced["commit"], first.as_str(), "{synced}");
    // A tip the source advertises is proven on it, shallow or not.
    assert_eq!(tip, Some(0), "{at_tip}");
    assert_eq!(at_tip["commit"], later.as_str(), "{at_tip}");
}

#[test]
fn a_shallow_mirror_that_cannot_show_the_pin_is_named_as_the_mirror() {
    let fx = Fixture::new();
    let (upstream, first) = canon(&fx);
    // The source moves on, so the default branch's tip is a commit the
    // depth-one mirror holds while `first` is cut off from its history.
    std::fs::write(upstream.join("NOTES.md"), "second\n").unwrap();
    let later = commit(&fx, &upstream, "later");
    // The --canon clone is complete, so only the mirror is shallow.
    let full = fx.elsewhere("full");
    fx.git(
        fx.base(),
        &[
            "clone",
            "-q",
            &upstream.display().to_string(),
            &full.display().to_string(),
        ],
    );
    let url = served(&fx, "canon", &upstream);
    let dir = adopter_of(&fx, "repo", &url, &["STD-01"]);
    let mirror = PathBuf::from(fetched(&fx, &dir)["mirror"].as_str().unwrap());
    let stamp = std::fs::read_to_string(mirror.join(".canon-fetched")).unwrap();
    // A mirror `canon fetch` made is whole; this one is a depth-one clone of
    // the source, declared at the same URL, with the stamp a fetch wrote.
    std::fs::remove_dir_all(&mirror).unwrap();
    fx.git(
        fx.base(),
        &[
            "clone",
            "-q",
            "--no-checkout",
            "--depth",
            "1",
            &format!("file://{}", upstream.display()),
            &mirror.display().to_string(),
        ],
    );
    fx.git(&mirror, &["config", "remote.origin.url", &url]);
    std::fs::write(mirror.join(".canon-fetched"), &stamp).unwrap();
    let mirrors = fx.root().join("canons");
    let sync = |to: &str| {
        run_in(
            &fx,
            &dir,
            &[
                "sync",
                "--json",
                "--canon",
                &full.display().to_string(),
                "--mirrors",
                &mirrors.display().to_string(),
                "--to",
                to,
            ],
        )
    };

    let out = sync(&first);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let refusal: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(refusal["code"], "shallow_clone", "{refusal}");
    let message = refusal["error"].as_str().unwrap_or_default();
    assert!(
        message.contains(&mirror.display().to_string()),
        "names the mirror that is shallow: {message}"
    );
    assert!(
        !message.contains("the canon clone is shallow"),
        "the --canon clone is complete and is not the shallow one: {message}"
    );
    // A fetch clones whole, so a shallow source is the likely cause, and
    // fetching from it again would change nothing.
    assert!(message.contains("source is itself shallow"), "{message}");
    assert!(message.contains("canon fetch"), "{message}");
    assert!(!dir.join("docs").exists(), "a refusal wrote the adopter");

    // The mirror still proves a tip it holds.
    let out = sync(&later);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let synced: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(synced["commit"], later.as_str(), "{synced}");

    // The remedy the refusal names: remove that mirror and fetch it again,
    // which clones the source whole, so the older commit is proven too.
    std::fs::remove_dir_all(&mirror).unwrap();
    fetched(&fx, &dir);
    let out = sync(&first);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let whole: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(whole["commit"], first.as_str(), "{whole}");
}

/// Copy the directory tree `from` to `to`.
fn copy_dir_all(from: &Path, to: &Path) {
    for (rel, bytes) in files(from) {
        let path = to.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

#[test]
fn check_sh_and_canon_check_bind_the_lock_offline_without_git() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, "repo", &canon, &["STD-01"]);
    sync(&fx, &dir, &canon);
    // A `git` that records any call, first on the PATH.
    let bin = fx.elsewhere("bin/git");
    let called = fx.elsewhere("git-called");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\n: > {:?}\nexit 1\n",
            called.display().to_string()
        ),
    )
    .unwrap();
    chmod(&fx, "755", &bin);
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap_or_default();
    let mut path = bin.parent().unwrap().as_os_str().to_owned();
    path.push(":");
    path.push(inherited);
    let offline = |cmd: &mut std::process::Command| {
        cmd.env("PATH", &path)
            .env("http_proxy", "http://127.0.0.1:9")
            .env("https_proxy", "http://127.0.0.1:9")
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    let script = || offline(fx.command("sh").arg("docs/standards/check.sh"));
    let tool = || offline(&mut fx.cmd(&["check"]));
    let lock = dir.join("docs/standards/canon.lock");
    let sums = dir.join("docs/standards/SHA256SUMS");
    let written = std::fs::read_to_string(&lock).unwrap();
    let listed = std::fs::read_to_string(&sums).unwrap();

    let intact = script();
    let intact_tool = tool();
    // A lock pinning another commit, with SHA256SUMS edited to match, as a
    // sync from a local clone, or a hand edit, would leave it.
    let other = written.replacen("commit = \"", "commit = \"0", 1);
    std::fs::write(&lock, &other).unwrap();
    let old_sum = listed
        .lines()
        .find(|line| line.ends_with(" canon.lock"))
        .unwrap()
        .to_owned();
    let new_sum = format!("{}  canon.lock", sha256(&fx, &lock));
    std::fs::write(&sums, listed.replace(&old_sum, &new_sum)).unwrap();
    let rebound = script();
    let rebound_tool = tool();
    std::fs::write(&lock, &written).unwrap();
    std::fs::write(&sums, &listed).unwrap();
    let restored = script();

    assert_eq!(intact.status.code(), Some(0), "{}", text(&intact.stderr));
    assert_eq!(
        intact_tool.status.code(),
        Some(0),
        "{}",
        text(&intact_tool.stderr)
    );
    assert_eq!(rebound.status.code(), Some(1), "{}", text(&rebound.stderr));
    assert!(
        text(&rebound.stderr).contains(
            "docs/standards/canon.lock differs from the lock this check.sh was generated for"
        ),
        "{}",
        text(&rebound.stderr)
    );
    assert_eq!(
        rebound_tool.status.code(),
        Some(1),
        "{}",
        text(&rebound_tool.stderr)
    );
    assert_eq!(
        restored.status.code(),
        Some(0),
        "{}",
        text(&restored.stderr)
    );
    assert!(!called.exists(), "check.sh or canon check ran git");
}

/// The SHA-256 of `path`, as the host's tool prints it.
fn sha256(fx: &Fixture, path: &Path) -> String {
    let out = fx
        .command("sh")
        .arg("-c")
        .arg(concat!(
            "if command -v sha256sum >/dev/null 2>&1; ",
            "then sha256sum \"$1\"; else shasum -a 256 \"$1\"; fi"
        ))
        .arg("sh")
        .arg(path)
        .output()
        .unwrap();
    text(&out.stdout).split(' ').next().unwrap().to_owned()
}
