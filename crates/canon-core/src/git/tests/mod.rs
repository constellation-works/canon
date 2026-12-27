//! Unit tests for the `git` module, one file per source file (STD-02 R19).

mod mirror;

use cw_testkit::TempRoot;

use crate::git::Repository;

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// Runs `git` in `dir`, for at most a minute.
fn git(temp: &TempRoot, dir: &std::path::Path, args: &[&str]) {
    let mut command = temp.command("git");
    command.arg("-C").arg(dir).args(args);
    let ran = cw_supervise::Run::new(command, std::time::Duration::from_secs(60))
        .run()
        .unwrap();
    assert!(
        matches!(ran.end, cw_supervise::End::Exited(status) if status.success()),
        "git {args:?}: {:?} {}",
        ran.end,
        String::from_utf8_lossy(&ran.stderr.bytes)
    );
}

/// Makes `dir` a repository whose one commit holds every file in it.
fn commit_all(temp: &TempRoot, dir: &std::path::Path) {
    git(temp, dir, &["init", "-q"]);
    git(temp, dir, &["add", "-A"]);
    git(
        temp,
        dir,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "repo",
        ],
    );
}

#[cfg(unix)]
#[test]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up a repository with files and git; production code may not"
)]
fn the_reflog_read_states_its_output_options() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("repo");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("file"), b"STD-01 \xc2\xa7R1\n").unwrap();
    commit_all(&temp, &dir);
    git(
        &temp,
        &dir,
        &[
            "update-ref",
            "--create-reflog",
            "refs/remotes/origin/main",
            "HEAD",
        ],
    );

    // A `git` that records its arguments, one call a line, then runs git.
    let bin = temp.path().join("recorder");
    let calls = temp.path().join("calls");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(
        bin.join("git"),
        format!(
            "#!/bin/sh\n{{ printf '%s ' \"$@\"; echo; }} >>'{}'\nPATH='{SEARCH_PATH}' exec git \"$@\"\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(bin.join("git"), std::fs::Permissions::from_mode(0o700)).unwrap();
    let repository = Repository::new(dir, Some(bin.into_os_string()));

    let head = repository.commit("HEAD").unwrap();
    assert!(repository.fetched("origin/main", &head).unwrap().is_some());

    let calls = std::fs::read_to_string(calls).unwrap();
    let reads: Vec<&str> = calls
        .lines()
        .filter(|call| call.split(' ').any(|word| matches!(word, "log" | "reflog")))
        .collect();
    assert_eq!(reads.len(), 1, "one for the read above: {calls}");
    for read in reads {
        for option in ["--no-show-signature", "--no-ext-diff", "--no-textconv"] {
            assert!(
                read.split(' ').any(|word| word == option),
                "{option}: {read}"
            );
        }
    }
}
