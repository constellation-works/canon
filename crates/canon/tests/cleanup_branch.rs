//! Integration coverage for `scripts/cleanup-branches.sh` and its Makefile target.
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
    reason = "a test sets up fixture files and runs the script in a temp root"
)]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use support::CommandDeadline;
use support::script::{copy_script, repo_root};

struct RepoFixture {
    temp: cw_testkit::TempRoot,
    script: PathBuf,
    tmpdir: PathBuf,
    primary: PathBuf,
    wt_invoking: PathBuf,
    wt_agent: PathBuf,
    wt_dirty: PathBuf,
    wt_merged: PathBuf,
    wt_detached: PathBuf,
    dirty_base_rev: String,
}

fn git_in(temp: &cw_testkit::TempRoot, dir: &Path, args: &[&str]) -> Output {
    let output = temp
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
        .expect("run fixture git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn commit_file(temp: &cw_testkit::TempRoot, dir: &Path, name: &str, body: &str, message: &str) {
    fs::write(dir.join(name), body).unwrap();
    git_in(temp, dir, &["add", name]);
    git_in(temp, dir, &["commit", "-q", "-m", message]);
}

fn setup_repo_fixture() -> RepoFixture {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = copy_script("cleanup-branches.sh", root);
    let tmpdir = temp.elsewhere("tmp");
    fs::create_dir_all(&tmpdir).unwrap();
    let primary = temp.elsewhere("repo");
    fs::create_dir_all(&primary).unwrap();

    git_in(&temp, &primary, &["init", "-q", "-b", "main"]);
    commit_file(&temp, &primary, "README.md", "base\n", "initial");

    // Create agent-main ahead of main by one commit.
    git_in(&temp, &primary, &["checkout", "-q", "-b", "agent-main"]);
    commit_file(&temp, &primary, "agent.txt", "agent\n", "agent commit");
    git_in(&temp, &primary, &["checkout", "-q", "main"]);

    // Merged branch (at agent-main) and unmerged local branch (no worktree).
    git_in(&temp, &primary, &["branch", "merged-topic", "agent-main"]);
    git_in(
        &temp,
        &primary,
        &["branch", "orbit/branch-only", "agent-main"],
    );
    git_in(
        &temp,
        &primary,
        &["checkout", "-q", "-b", "unmerged-local", "agent-main"],
    );
    commit_file(&temp, &primary, "local.txt", "local\n", "unmerged local");
    git_in(&temp, &primary, &["checkout", "-q", "main"]);

    // Linked worktree from which we invoke the script (must be kept along with its branch).
    let wt_invoking = temp.elsewhere("wt-invoking");
    git_in(
        &temp,
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "invoking-branch",
            wt_invoking.to_str().unwrap(),
            "agent-main",
        ],
    );

    // Linked worktree on agent-main (must be kept).
    let wt_agent = temp.elsewhere("wt-agent");
    git_in(
        &temp,
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            wt_agent.to_str().unwrap(),
            "agent-main",
        ],
    );

    // Dirty unmerged Orbit worktree (must be marked DIRTY, UNMERGED, ORBIT and patch-backed-up).
    let wt_dirty = temp.elsewhere("wt-dirty");
    git_in(
        &temp,
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "orbit/task-1",
            wt_dirty.to_str().unwrap(),
            "agent-main",
        ],
    );
    commit_file(&temp, &wt_dirty, "tracked.txt", "v1\n", "orbit work");
    let dirty_base_rev = String::from_utf8(git_in(&temp, &wt_dirty, &["rev-parse", "HEAD"]).stdout)
        .unwrap()
        .trim()
        .to_string();
    fs::write(wt_dirty.join("tracked.txt"), "v2 uncommitted\n").unwrap();
    fs::write(wt_dirty.join("untracked.txt"), "brand new file\n").unwrap();

    // Clean merged worktree.
    let wt_merged = temp.elsewhere("wt-merged");
    git_in(
        &temp,
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            wt_merged.to_str().unwrap(),
            "merged-topic",
        ],
    );

    // Detached unmerged worktree.
    let wt_detached = temp.elsewhere("wt-detached");
    git_in(
        &temp,
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            wt_detached.to_str().unwrap(),
            "agent-main",
        ],
    );
    commit_file(&temp, &wt_detached, "detach.txt", "d\n", "detached commit");

    // Add tags matching protected branch names to verify %(refname:lstrip=2).
    git_in(&temp, &primary, &["tag", "main"]);
    git_in(&temp, &primary, &["tag", "agent-main"]);

    RepoFixture {
        temp,
        script,
        tmpdir,
        primary,
        wt_invoking,
        wt_agent,
        wt_dirty,
        wt_merged,
        wt_detached,
        dirty_base_rev,
    }
}

fn list_branches(temp: &cw_testkit::TempRoot, dir: &Path) -> Vec<String> {
    let out = git_in(
        temp,
        dir,
        &[
            "for-each-ref",
            "--format=%(refname:lstrip=2)",
            "refs/heads/",
        ],
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn list_worktree_paths(temp: &cw_testkit::TempRoot, dir: &Path) -> Vec<PathBuf> {
    let out = git_in(temp, dir, &["worktree", "list", "--porcelain"]);
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("worktree ").map(PathBuf::from))
        .collect()
}

fn run_cleanup(fixture: &RepoFixture, cwd: &Path, args: &[&str]) -> Output {
    fixture
        .temp
        .command(&fixture.script)
        .args(args)
        .current_dir(cwd)
        .env("TMPDIR", &fixture.tmpdir)
        .stdin(Stdio::null())
        .output_with_deadline()
        .unwrap()
}

#[test]
fn dry_run_reports_marks_and_changes_no_worktree_or_branch() {
    let fixture = setup_repo_fixture();
    let branches_before = list_branches(&fixture.temp, &fixture.primary);
    let worktrees_before = list_worktree_paths(&fixture.temp, &fixture.primary);

    let out = run_cleanup(&fixture, &fixture.wt_invoking, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let dirty_line = stdout
        .lines()
        .find(|line| line.contains("wt-dirty"))
        .unwrap_or_else(|| panic!("missing wt-dirty line in:\n{stdout}"));
    assert!(dirty_line.contains("orbit/task-1"), "{dirty_line}");
    assert!(dirty_line.contains("DIRTY"), "{dirty_line}");
    assert!(dirty_line.contains("UNMERGED"), "{dirty_line}");
    assert!(dirty_line.contains("ORBIT"), "{dirty_line}");

    let merged_line = stdout
        .lines()
        .find(|line| line.contains("wt-merged"))
        .unwrap_or_else(|| panic!("missing wt-merged line in:\n{stdout}"));
    assert!(merged_line.contains("merged-topic"), "{merged_line}");
    assert!(merged_line.contains("clean"), "{merged_line}");

    let detached_line = stdout
        .lines()
        .find(|line| line.contains("wt-detached"))
        .unwrap_or_else(|| panic!("missing wt-detached line in:\n{stdout}"));
    assert!(detached_line.contains("detached"), "{detached_line}");
    assert!(detached_line.contains("UNMERGED"), "{detached_line}");

    // Protected worktrees and branches must not appear in removal lines.
    assert!(!stdout.contains("wt-invoking"), "{stdout}");
    assert!(!stdout.contains("wt-agent"), "{stdout}");
    assert!(!stdout.contains("invoking-branch"), "{stdout}");
    assert!(
        !stdout
            .lines()
            .any(|line| line.trim_start().starts_with("main ")),
        "{stdout}"
    );
    assert!(
        !stdout
            .lines()
            .any(|line| line.trim_start().starts_with("agent-main ")),
        "{stdout}"
    );

    // Selected local branches must appear with expected marks.
    let unmerged_branch_line = stdout
        .lines()
        .find(|line| line.trim_start().starts_with("unmerged-local "))
        .unwrap_or_else(|| panic!("missing unmerged-local line in:\n{stdout}"));
    assert!(
        unmerged_branch_line.contains("UNMERGED"),
        "{unmerged_branch_line}"
    );
    let orbit_branch_line = stdout
        .lines()
        .find(|line| line.trim_start().starts_with("orbit/branch-only "))
        .unwrap_or_else(|| panic!("missing orbit/branch-only line in:\n{stdout}"));
    assert!(orbit_branch_line.contains("ORBIT"), "{orbit_branch_line}");

    // Nothing was mutated.
    assert_eq!(
        branches_before,
        list_branches(&fixture.temp, &fixture.primary)
    );
    assert_eq!(
        worktrees_before,
        list_worktree_paths(&fixture.temp, &fixture.primary)
    );
    assert_eq!(
        fs::read_to_string(fixture.wt_dirty.join("tracked.txt")).unwrap(),
        "v2 uncommitted\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.wt_dirty.join("untracked.txt")).unwrap(),
        "brand new file\n"
    );
    assert_eq!(fs::read_dir(&fixture.tmpdir).unwrap().count(), 0);
}

#[test]
fn confirm_saves_dirty_worktree_patches_and_removes_selected_items() {
    let fixture = setup_repo_fixture();

    let out = run_cleanup(&fixture, &fixture.wt_invoking, &["--confirm"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let patch_dir = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Dirty worktree patches saved in: "))
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("missing reported patch dir in:\n{stdout}"));
    assert!(
        patch_dir.starts_with(&fixture.tmpdir),
        "patch dir {patch_dir:?} outside tmpdir"
    );
    assert!(
        patch_dir.is_dir(),
        "reported patch dir was deleted: {patch_dir:?}"
    );

    let patch_path = stdout
        .lines()
        .find_map(|line| {
            line.strip_prefix("Saved dirty worktree patch: ")
                .and_then(|rest| rest.split(" (worktree:").next())
        })
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("missing saved patch path in:\n{stdout}"));
    assert!(
        patch_path.is_file(),
        "saved patch file missing: {patch_path:?}"
    );

    // Selected worktrees and branches are gone.
    assert!(!fixture.wt_dirty.exists());
    assert!(!fixture.wt_merged.exists());
    assert!(!fixture.wt_detached.exists());

    // Primary, invoking, agent-main worktrees and protected branches remain.
    assert!(fixture.primary.exists());
    assert!(fixture.wt_invoking.exists());
    assert!(fixture.wt_agent.exists());
    let branches_after = list_branches(&fixture.temp, &fixture.primary);
    assert_eq!(
        branches_after,
        vec![
            "agent-main".to_string(),
            "invoking-branch".to_string(),
            "main".to_string(),
        ]
    );

    // Verify the saved patch restores both tracked and untracked changes on top of the base commit.
    let verify_wt = fixture.temp.elsewhere("verify-patch");
    git_in(
        &fixture.temp,
        &fixture.primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            verify_wt.to_str().unwrap(),
            &fixture.dirty_base_rev,
        ],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", patch_path.to_str().unwrap()],
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("tracked.txt")).unwrap(),
        "v2 uncommitted\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("untracked.txt")).unwrap(),
        "brand new file\n"
    );
}

#[test]
fn rejects_unknown_flags_and_alternate_confirm_spellings() {
    let fixture = setup_repo_fixture();
    let branches_before = list_branches(&fixture.temp, &fixture.primary);
    let worktrees_before = list_worktree_paths(&fixture.temp, &fixture.primary);

    for bad_arg in ["--yes", "--force", "-y", "confirm"] {
        let out = run_cleanup(&fixture, &fixture.wt_invoking, &[bad_arg]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected usage error exit 2 for {bad_arg}, got {:?}, stderr: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(bad_arg), "{stderr}");
        assert!(stderr.contains("--confirm"), "{stderr}");
    }

    assert_eq!(
        branches_before,
        list_branches(&fixture.temp, &fixture.primary)
    );
    assert_eq!(
        worktrees_before,
        list_worktree_paths(&fixture.temp, &fixture.primary)
    );
}

#[test]
fn makefile_wires_cleanup_branches_safely() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    fs::copy(repo_root().join("Makefile"), root.join("Makefile")).unwrap();
    copy_script("cleanup-branches.sh", root);

    let makefile = fs::read_to_string(root.join("Makefile")).unwrap();
    let phony_line = makefile
        .lines()
        .find(|line| line.starts_with(".PHONY:"))
        .expect("Makefile has .PHONY");
    assert!(
        phony_line
            .split_whitespace()
            .any(|tok| tok == "cleanup-branches"),
        "cleanup-branches missing from .PHONY: {phony_line}"
    );

    let help_out = temp
        .command("make")
        .arg("help")
        .current_dir(root)
        .output_with_deadline()
        .unwrap();
    assert_eq!(help_out.status.code(), Some(0));
    let help_stdout = String::from_utf8_lossy(&help_out.stdout);
    let help_line = help_stdout
        .lines()
        .find(|line| line.contains("make cleanup-branches"))
        .unwrap_or_else(|| panic!("missing help line in:\n{help_stdout}"));
    assert!(help_line.ends_with("(DESTRUCTIVE)"), "{help_line}");
    assert!(help_line.contains("CONFIRM=1"), "{help_line}");
    assert!(
        help_line.to_lowercase().contains("orbit drain"),
        "{help_line}"
    );

    for non_confirm in [
        vec!["-n", "cleanup-branches"],
        vec!["-n", "cleanup-branches", "CONFIRM=0"],
        vec!["-n", "cleanup-branches", "CONFIRM=yes"],
    ] {
        let out = temp
            .command("make")
            .args(&non_confirm)
            .current_dir(root)
            .output_with_deadline()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        let recipe = String::from_utf8_lossy(&out.stdout);
        assert_eq!(recipe.trim(), "./scripts/cleanup-branches.sh");
    }

    let confirm_out = temp
        .command("make")
        .args(["-n", "cleanup-branches", "CONFIRM=1"])
        .current_dir(root)
        .output_with_deadline()
        .unwrap();
    assert_eq!(confirm_out.status.code(), Some(0));
    let confirm_recipe = String::from_utf8_lossy(&confirm_out.stdout);
    assert_eq!(
        confirm_recipe.trim(),
        "./scripts/cleanup-branches.sh --confirm"
    );
}

#[test]
fn unreadable_worktree_is_marked_in_dry_run_and_kept_on_confirm() {
    let fixture = setup_repo_fixture();
    // Corrupt wt-dirty's .git pointer so status cannot be read.
    fs::write(fixture.wt_dirty.join(".git"), "gitdir: /nonexistent\n").unwrap();

    let dry_out = run_cleanup(&fixture, &fixture.wt_invoking, &[]);
    assert_eq!(dry_out.status.code(), Some(0));
    let dry_stdout = String::from_utf8_lossy(&dry_out.stdout);
    let dirty_line = dry_stdout
        .lines()
        .find(|line| line.contains("wt-dirty"))
        .unwrap_or_else(|| panic!("missing wt-dirty line in:\n{dry_stdout}"));
    assert!(dirty_line.contains("UNREADABLE"), "{dirty_line}");

    let confirm_out = run_cleanup(&fixture, &fixture.wt_invoking, &["--confirm"]);
    assert_eq!(confirm_out.status.code(), Some(1));
    let confirm_stderr = String::from_utf8_lossy(&confirm_out.stderr);
    assert!(confirm_stderr.contains("wt-dirty"), "{confirm_stderr}");
    // Unreadable worktree must NOT be deleted (STD-03 R29).
    assert!(fixture.wt_dirty.exists());
    // Other valid removable worktrees were still removed.
    assert!(!fixture.wt_merged.exists());
    assert!(!fixture.wt_detached.exists());
}

fn reported_patch_for(stdout: &str, prefix: &str, worktree_hint: &str) -> PathBuf {
    stdout
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix(prefix)?;
            let (path, meta) = rest.split_once(" (worktree:")?;
            meta.contains(worktree_hint).then(|| PathBuf::from(path))
        })
        .unwrap_or_else(|| panic!("missing `{prefix}` for {worktree_hint} in:\n{stdout}"))
}

fn head_rev(temp: &cw_testkit::TempRoot, dir: &Path) -> String {
    let out = git_in(temp, dir, &["rev-parse", "HEAD"]);
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn index_blob(temp: &cw_testkit::TempRoot, dir: &Path, path: &str) -> String {
    let spec = format!(":{path}");
    let out = git_in(temp, dir, &["show", &spec]);
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn confirm_preserves_staged_unstaged_and_untracked_changes_together() {
    let fixture = setup_repo_fixture();
    let wt = &fixture.wt_dirty;

    // Reset the default dirty setup on wt-dirty so we have a clean base with multiple files.
    git_in(&fixture.temp, wt, &["reset", "--hard", "-q", "HEAD"]);
    fs::remove_file(wt.join("untracked.txt")).unwrap();
    commit_file(
        &fixture.temp,
        wt,
        "staged_matching_head.txt",
        "head copy\n",
        "add staged_matching_head",
    );
    commit_file(
        &fixture.temp,
        wt,
        "staged_and_unstaged.txt",
        "base both\n",
        "add staged_and_unstaged",
    );
    commit_file(&fixture.temp, wt, "unstaged.txt", "u1\n", "add unstaged");
    let base_rev = head_rev(&fixture.temp, wt);

    // 1. Staged edit whose working-tree file is restored to match HEAD.
    fs::write(wt.join("staged_matching_head.txt"), "staged only text\n").unwrap();
    git_in(&fixture.temp, wt, &["add", "staged_matching_head.txt"]);
    fs::write(wt.join("staged_matching_head.txt"), "head copy\n").unwrap();

    // 2. Same file with distinct staged and unstaged edits.
    fs::write(wt.join("staged_and_unstaged.txt"), "staged both\n").unwrap();
    git_in(&fixture.temp, wt, &["add", "staged_and_unstaged.txt"]);
    fs::write(wt.join("staged_and_unstaged.txt"), "unstaged both\n").unwrap();

    // 3. Staged new file.
    fs::write(wt.join("staged_new.txt"), "brand new staged\n").unwrap();
    git_in(&fixture.temp, wt, &["add", "staged_new.txt"]);

    // 4. Unstaged-only edit and unrelated untracked file.
    fs::write(wt.join("unstaged.txt"), "u2\n").unwrap();
    fs::write(wt.join("untracked.txt"), "brand new file\n").unwrap();

    let out = run_cleanup(&fixture, &fixture.wt_invoking, &["--confirm"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!wt.exists());

    let stdout = String::from_utf8_lossy(&out.stdout);
    let staged_patch =
        reported_patch_for(&stdout, "Saved dirty worktree staged patch: ", "wt-dirty");
    let worktree_patch = reported_patch_for(&stdout, "Saved dirty worktree patch: ", "wt-dirty");
    assert!(staged_patch.is_file(), "{staged_patch:?}");
    assert!(worktree_patch.is_file(), "{worktree_patch:?}");

    let verify_wt = fixture.temp.elsewhere("verify-staged-and-worktree");
    git_in(
        &fixture.temp,
        &fixture.primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            verify_wt.to_str().unwrap(),
            &base_rev,
        ],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", "--index", staged_patch.to_str().unwrap()],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", worktree_patch.to_str().unwrap()],
    );

    assert_eq!(
        index_blob(&fixture.temp, &verify_wt, "staged_matching_head.txt"),
        "staged only text\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("staged_matching_head.txt")).unwrap(),
        "head copy\n"
    );

    assert_eq!(
        index_blob(&fixture.temp, &verify_wt, "staged_and_unstaged.txt"),
        "staged both\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("staged_and_unstaged.txt")).unwrap(),
        "unstaged both\n"
    );

    assert_eq!(
        index_blob(&fixture.temp, &verify_wt, "staged_new.txt"),
        "brand new staged\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("staged_new.txt")).unwrap(),
        "brand new staged\n"
    );

    assert_eq!(
        index_blob(&fixture.temp, &verify_wt, "unstaged.txt"),
        "u1\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("unstaged.txt")).unwrap(),
        "u2\n"
    );

    let tracked_untracked = git_in(&fixture.temp, &verify_wt, &["ls-files", "untracked.txt"]);
    assert!(
        tracked_untracked.stdout.is_empty(),
        "untracked.txt should not be staged"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("untracked.txt")).unwrap(),
        "brand new file\n"
    );
}

#[test]
fn confirm_preserves_staged_only_worktree_in_index() {
    let fixture = setup_repo_fixture();
    let wt = &fixture.wt_dirty;

    git_in(&fixture.temp, wt, &["reset", "--hard", "-q", "HEAD"]);
    fs::remove_file(wt.join("untracked.txt")).unwrap();
    let base_rev = head_rev(&fixture.temp, wt);

    fs::write(wt.join("tracked.txt"), "only staged\n").unwrap();
    git_in(&fixture.temp, wt, &["add", "tracked.txt"]);

    let out = run_cleanup(&fixture, &fixture.wt_invoking, &["--confirm"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!wt.exists());

    let stdout = String::from_utf8_lossy(&out.stdout);
    let patch_dir = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Dirty worktree patches saved in: "))
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("missing reported patch dir in:\n{stdout}"));
    let staged_patch =
        reported_patch_for(&stdout, "Saved dirty worktree staged patch: ", "wt-dirty");
    assert!(staged_patch.is_file(), "{staged_patch:?}");
    let entries: Vec<_> = fs::read_dir(&patch_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries, vec![staged_patch.clone()]);

    let verify_wt = fixture.temp.elsewhere("verify-staged-only");
    git_in(
        &fixture.temp,
        &fixture.primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            verify_wt.to_str().unwrap(),
            &base_rev,
        ],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", "--index", staged_patch.to_str().unwrap()],
    );
    assert_eq!(
        index_blob(&fixture.temp, &verify_wt, "tracked.txt"),
        "only staged\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("tracked.txt")).unwrap(),
        "only staged\n"
    );
}

#[test]
fn unmerged_worktree_cannot_be_saved_and_is_kept_on_confirm() {
    let fixture = setup_repo_fixture();
    let wt = &fixture.wt_dirty;

    git_in(&fixture.temp, wt, &["reset", "--hard", "-q", "HEAD"]);
    fs::remove_file(wt.join("untracked.txt")).unwrap();

    // Create a diverging branch from agent-main and merge it to leave UU conflict markers.
    git_in(
        &fixture.temp,
        &fixture.primary,
        &["branch", "conflict-side", "refs/heads/agent-main"],
    );
    let wt_side = fixture.temp.elsewhere("wt-conflict-side");
    git_in(
        &fixture.temp,
        &fixture.primary,
        &[
            "worktree",
            "add",
            "-q",
            wt_side.to_str().unwrap(),
            "conflict-side",
        ],
    );
    commit_file(
        &fixture.temp,
        &wt_side,
        "tracked.txt",
        "side\n",
        "side work",
    );

    let merge_out = fixture
        .temp
        .command("git")
        .arg("-C")
        .arg(wt)
        .args(["merge", "--no-commit", "conflict-side"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output_with_deadline()
        .unwrap();
    assert!(!merge_out.status.success(), "expected merge conflict");

    let out = run_cleanup(&fixture, &fixture.wt_invoking, &["--confirm"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("wt-dirty"), "{stderr}");
    assert!(wt.exists(), "unmerged worktree must be retained");
    assert!(!fixture.wt_merged.exists());
    assert!(!fixture.wt_detached.exists());
}

#[test]
fn saved_patches_stay_applicable_under_color_and_textconv_config() {
    let fixture = setup_repo_fixture();
    let wt = &fixture.wt_dirty;

    git_in(&fixture.temp, wt, &["reset", "--hard", "-q", "HEAD"]);
    fs::remove_file(wt.join("untracked.txt")).unwrap();
    commit_file(
        &fixture.temp,
        wt,
        ".gitattributes",
        "tracked.txt diff=rot\n",
        "add attributes",
    );
    let base_rev = head_rev(&fixture.temp, wt);

    fs::write(wt.join("tracked.txt"), "staged text\n").unwrap();
    git_in(&fixture.temp, wt, &["add", "tracked.txt"]);
    fs::write(wt.join("tracked.txt"), "worktree text\n").unwrap();

    // The user's own config must not leak color codes or textconv output into
    // the saved patches; both would make `git apply` reject them.
    let out = fixture
        .temp
        .command(&fixture.script)
        .arg("--confirm")
        .current_dir(&fixture.wt_invoking)
        .env("TMPDIR", &fixture.tmpdir)
        .env("GIT_CONFIG_COUNT", "3")
        .env("GIT_CONFIG_KEY_0", "color.ui")
        .env("GIT_CONFIG_VALUE_0", "always")
        .env("GIT_CONFIG_KEY_1", "color.diff")
        .env("GIT_CONFIG_VALUE_1", "always")
        .env("GIT_CONFIG_KEY_2", "diff.rot.textconv")
        .env("GIT_CONFIG_VALUE_2", "rev")
        .stdin(Stdio::null())
        .output_with_deadline()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!wt.exists());

    let stdout = String::from_utf8_lossy(&out.stdout);
    let staged_patch =
        reported_patch_for(&stdout, "Saved dirty worktree staged patch: ", "wt-dirty");
    let worktree_patch = reported_patch_for(&stdout, "Saved dirty worktree patch: ", "wt-dirty");

    let verify_wt = fixture.temp.elsewhere("verify-color-textconv");
    git_in(
        &fixture.temp,
        &fixture.primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            verify_wt.to_str().unwrap(),
            &base_rev,
        ],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", "--index", staged_patch.to_str().unwrap()],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", worktree_patch.to_str().unwrap()],
    );

    assert_eq!(
        index_blob(&fixture.temp, &verify_wt, "tracked.txt"),
        "staged text\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("tracked.txt")).unwrap(),
        "worktree text\n"
    );
}

#[test]
fn untracked_only_worktree_is_dirty_and_recoverable_when_untracked_status_is_hidden() {
    let fixture = setup_repo_fixture();
    let wt = &fixture.wt_dirty;

    // A user config that hides untracked files from `git status`. The worktree
    // then holds only the nonignored untracked file that setup wrote.
    git_in(
        &fixture.temp,
        &fixture.primary,
        &["config", "status.showUntrackedFiles", "no"],
    );
    git_in(&fixture.temp, wt, &["reset", "--hard", "-q", "HEAD"]);
    assert!(
        git_in(&fixture.temp, wt, &["status", "--porcelain"])
            .stdout
            .is_empty(),
        "status must look clean for this regression to mean anything"
    );
    assert!(wt.join("untracked.txt").is_file());

    let dry_out = run_cleanup(&fixture, &fixture.wt_invoking, &[]);
    assert_eq!(dry_out.status.code(), Some(0));
    let dry_stdout = String::from_utf8_lossy(&dry_out.stdout);
    let dirty_line = dry_stdout
        .lines()
        .find(|line| line.contains("wt-dirty"))
        .unwrap_or_else(|| panic!("missing wt-dirty line in:\n{dry_stdout}"));
    assert!(dirty_line.contains("DIRTY"), "{dirty_line}");

    let out = run_cleanup(&fixture, &fixture.wt_invoking, &["--confirm"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!wt.exists());

    let stdout = String::from_utf8_lossy(&out.stdout);
    let patch_path = reported_patch_for(&stdout, "Saved dirty worktree patch: ", "wt-dirty");
    assert!(patch_path.is_file(), "{patch_path:?}");

    let verify_wt = fixture.temp.elsewhere("verify-untracked-only");
    git_in(
        &fixture.temp,
        &fixture.primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            verify_wt.to_str().unwrap(),
            &fixture.dirty_base_rev,
        ],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", patch_path.to_str().unwrap()],
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("untracked.txt")).unwrap(),
        "brand new file\n"
    );
}

/// Runs `--confirm` with `tmpdir` as TMPDIR and checks that the reported backup
/// survives the removal of every selected worktree and still applies.
fn assert_backup_survives_tmpdir(fixture: &RepoFixture, tmpdir: &Path, label: &str) {
    let out = fixture
        .temp
        .command(&fixture.script)
        .arg("--confirm")
        .current_dir(&fixture.wt_invoking)
        .env("TMPDIR", tmpdir)
        .stdin(Stdio::null())
        .output_with_deadline()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{label}: {stderr}");
    assert!(!fixture.wt_dirty.exists(), "{label}: dirty worktree kept");
    assert!(!fixture.wt_merged.exists(), "{label}: merged worktree kept");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let patch_dir = stdout
        .lines()
        .find_map(|line| line.strip_prefix("Dirty worktree patches saved in: "))
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{label}: missing reported patch dir in:\n{stdout}"));
    assert!(
        patch_dir.is_dir(),
        "{label}: backup dir gone: {patch_dir:?}"
    );
    let patch_path = reported_patch_for(&stdout, "Saved dirty worktree patch: ", "wt-dirty");
    assert!(patch_path.is_file(), "{label}: patch gone: {patch_path:?}");
    let leftovers: Vec<_> = fs::read_dir(&patch_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().starts_with('.'))
        .collect();
    assert!(leftovers.is_empty(), "{label}: scratch left: {leftovers:?}");

    let verify_wt = fixture.temp.elsewhere("verify-surviving-backup");
    git_in(
        &fixture.temp,
        &fixture.primary,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            verify_wt.to_str().unwrap(),
            &fixture.dirty_base_rev,
        ],
    );
    git_in(
        &fixture.temp,
        &verify_wt,
        &["apply", patch_path.to_str().unwrap()],
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("tracked.txt")).unwrap(),
        "v2 uncommitted\n"
    );
    assert_eq!(
        fs::read_to_string(verify_wt.join("untracked.txt")).unwrap(),
        "brand new file\n"
    );
}

#[test]
fn backup_moves_out_of_a_selected_worktree_that_holds_tmpdir() {
    let fixture = setup_repo_fixture();
    // TMPDIR sits inside the dirty worktree, hidden from its Git status.
    let inside = fixture.wt_dirty.join("scratch-tmp");
    fs::create_dir_all(&inside).unwrap();
    let git_dir = String::from_utf8(
        git_in(
            &fixture.temp,
            &fixture.wt_dirty,
            &["rev-parse", "--git-path", "info/exclude"],
        )
        .stdout,
    )
    .unwrap();
    let exclude = fixture.wt_dirty.join(git_dir.trim());
    fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    fs::write(&exclude, "scratch-tmp/\n").unwrap();
    assert_backup_survives_tmpdir(&fixture, &inside, "direct");
}

#[cfg(unix)]
#[test]
fn backup_moves_out_of_a_selected_worktree_reached_through_a_symlink() {
    let fixture = setup_repo_fixture();
    let inside = fixture.wt_merged.join("scratch-tmp");
    fs::create_dir_all(&inside).unwrap();
    let link = fixture.temp.elsewhere("tmp-link");
    std::os::unix::fs::symlink(&inside, &link).unwrap();
    // The clean worktree holds the link target; the dirty one is backed up.
    let git_dir = String::from_utf8(
        git_in(
            &fixture.temp,
            &fixture.wt_merged,
            &["rev-parse", "--git-path", "info/exclude"],
        )
        .stdout,
    )
    .unwrap();
    let exclude = fixture.wt_merged.join(git_dir.trim());
    fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    fs::write(&exclude, "scratch-tmp/\n").unwrap();
    assert_backup_survives_tmpdir(&fixture, &link, "symlink");
}
