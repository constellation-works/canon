//! `canon init` through the built binary: it writes `canon.toml` and the
//! template and nothing else, the canon it starts lints clean, it is audited
//! in the data directory, and it refuses, writing nothing, when a target
//! exists or an argument is not one the format accepts.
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
    reason = "a test reads what the binary wrote and locks a directory's mode"
)]

mod support;

use cw_testkit::Goldens;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::process::Output;

use support::{CommandDeadline as _, Fixture};

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output().unwrap()
}

/// Every file and link under `dir`, relative to it, with its bytes (a
/// link's target), never following a link.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            let rel = path
                .strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let bytes = if kind.is_symlink() {
                std::fs::read_link(&path)
                    .unwrap()
                    .into_os_string()
                    .into_encoded_bytes()
            } else {
                std::fs::read(&path).unwrap()
            };
            found.insert(rel, bytes);
        }
    }
    found
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// A working directory in the fixture, outside the home and the data root.
fn work(fx: &Fixture) -> std::path::PathBuf {
    let dir = fx.elsewhere("work/.keep").parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn init_writes_the_declaration_and_the_template_and_the_canon_lints_clean() {
    let fx = Fixture::new();
    let work = work(&fx);
    let out = run_in(&fx, &work, &["init", "my-rules", "new", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    goldens().assert("output/init.json", &text(&out.stdout));
    let written: Vec<String> = files(&work.join("new")).into_keys().collect();
    assert_eq!(
        written,
        vec![
            "canon.toml",
            "docs/standards/_template/CHANGELOG.md",
            "docs/standards/_template/STD-nn.md",
            "docs/standards/_template/checks.md",
            "docs/standards/_template/exemplars.md",
            "docs/standards/_template/why.md",
        ]
    );
    let config = std::fs::read_to_string(work.join("new/canon.toml")).unwrap();
    assert_eq!(
        config,
        "[canon]\nformat = 1\nname = \"my-rules\"\npath = \"docs/standards\"\n"
    );
    let lint = run_in(&fx, &work, &["lint", "new"]);
    assert_eq!(lint.status.code(), Some(0), "{}", text(&lint.stderr));
}

#[test]
fn init_is_audited_in_the_data_directory_never_in_the_canon() {
    // The positional directory once shared the global `--root` flag's id, so
    // the canon's directory became the data directory.
    let fx = Fixture::new();
    let work = work(&fx);
    let out = run_in(&fx, &work, &["init", "my-rules", "new"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        !text(&out.stderr).contains("warning"),
        "{}",
        text(&out.stderr)
    );
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["command"], "init");
    assert_eq!(line["status"], "success");
    assert!(!work.join("new/audit.jsonl").exists());
}

#[test]
fn init_takes_a_standards_directory_of_its_own() {
    let fx = Fixture::new();
    let work = work(&fx);
    let out = run_in(&fx, &work, &["init", "my-rules", ".", "--path", "rules"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(work.join("rules/_template/STD-nn.md").is_file());
    assert_eq!(run_in(&fx, &work, &["lint"]).status.code(), Some(0));
}

#[test]
fn init_writes_nothing_over_a_declaration_or_a_template_already_there() {
    let fx = Fixture::new();
    let work = work(&fx);
    for existing in [
        "canon.toml",
        "docs/standards/_template/why.md",
        "docs/standards/_template",
    ] {
        let dir = work.join(existing.replace('/', "-"));
        let target = dir.join(existing);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        if existing.ends_with("_template") {
            std::fs::create_dir_all(&target).unwrap();
        } else {
            std::fs::write(&target, "mine\n").unwrap();
        }
        let before = files(&dir);
        let out = run_in(&fx, &dir, &["init", "my-rules", "--json"]);
        assert_eq!(out.status.code(), Some(1), "{existing}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "canon_exists", "{existing}");
        assert_eq!(files(&dir), before, "{existing}");
    }
}

/// Run `init` in `cwd` (naming `root_arg` as its root, or the working
/// directory itself) while a peer writes `peer` to `root/canon.toml`
/// between init's check and its publication. Deterministic coordination:
/// the peer is armed before the binary starts and writes as soon as
/// `root/docs` appears. That directory is created by init's first write
/// step, which runs after its precheck and before the template is staged,
/// so the declaration is introduced strictly between the check and the
/// publication. The standards path is deep, so that first step is followed
/// by many more directory creations before the declaration is published;
/// the peer needs only one of them to land its write.
fn raced_init(
    fx: &Fixture,
    cwd: &Path,
    root_arg: Option<&str>,
    root: &Path,
    peer: &[u8],
) -> Output {
    let deep = std::iter::repeat_n("a", 80).collect::<Vec<_>>().join("/");
    let path = format!("docs/{deep}/standards");
    let mut args: Vec<&str> = vec!["init", "my-rules"];
    if let Some(root_arg) = root_arg {
        args.push(root_arg);
    }
    args.extend(["--json", "--path", &path]);
    let (armed_send, armed_recv) = std::sync::mpsc::channel::<()>();
    let (done_send, done_recv) = std::sync::mpsc::channel::<Result<(), String>>();
    let peer_dir = root.to_path_buf();
    let peer = peer.to_vec();
    let peer_thread = std::thread::spawn(move || {
        let _ = armed_send.send(());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !peer_dir.join("docs").exists() {
            if std::time::Instant::now() >= deadline {
                let _ = done_send.send(Err("init never created docs/".to_owned()));
                return;
            }
            std::thread::yield_now();
        }
        let result = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(peer_dir.join("canon.toml"))
            .and_then(|mut file| file.write_all(&peer));
        let _ = done_send.send(result.map_err(|error| error.to_string()));
    });
    armed_recv
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap();
    let mut cmd = fx.cmd(&args);
    cmd.current_dir(cwd).stderr(std::process::Stdio::piped());
    let child = cmd.spawn_guarded().unwrap();
    let out = child.finish();
    peer_thread.join().unwrap();
    done_recv.recv().unwrap().unwrap();
    out
}

#[test]
fn init_keeps_a_declaration_introduced_between_its_check_and_publication() {
    let fx = Fixture::new();
    let dir = work(&fx).join("raced");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "unrelated\n").unwrap();
    let peer_bytes: Vec<u8> = b"peer declaration, not init's\n".to_vec();
    let out = raced_init(&fx, &dir, None, &dir, &peer_bytes);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_exists", "{error}");
    // The peer's declaration and the unrelated file survive byte-for-byte,
    // and everything init created for the template is undone.
    let mut expected = BTreeMap::new();
    expected.insert("canon.toml".to_owned(), peer_bytes);
    expected.insert("notes.txt".to_owned(), b"unrelated\n".to_vec());
    assert_eq!(files(&dir), expected);
    assert!(!dir.join("docs").exists(), "init's directories are undone");
}

#[test]
fn init_keeps_a_declaration_introduced_in_a_root_it_created() {
    // The root itself is init's creation, so undoing the run must not
    // remove it while the peer's declaration is inside it.
    let fx = Fixture::new();
    let parent = work(&fx);
    let dir = parent.join("new-root");
    let peer_bytes: Vec<u8> = b"peer declaration, not init's\n".to_vec();
    let out = raced_init(&fx, &parent, Some("new-root"), &dir, &peer_bytes);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "canon_exists", "{error}");
    let mut expected = BTreeMap::new();
    expected.insert("canon.toml".to_owned(), peer_bytes);
    assert_eq!(files(&dir), expected);
    assert!(!dir.join("docs").exists(), "init's directories are undone");
}

#[test]
fn init_refuses_a_name_or_a_path_the_format_does_not_accept() {
    let fx = Fixture::new();
    let work = work(&fx);
    let cases: [&[&str]; 9] = [
        &["Bad_Name"],
        &["a\"b"],
        &[""],
        &["ok", "--path", "../out"],
        &["ok", "--path", ""],
        &["ok", "--path", "a/./b"],
        &["ok", "--path", ".git/x"],
        &["ok", "--path", "a/.GIT"],
        &["ok", "--path", "a\tb"],
    ];
    for args in cases {
        let mut full = vec!["init", "--json"];
        full.extend_from_slice(args);
        let out = run_in(&fx, &work, &full);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "config_invalid", "{args:?}");
        if !args.contains(&"--path") {
            let message = error["error"].as_str().unwrap();
            assert!(message.starts_with("canon name "), "{args:?}: {message}");
        }
        assert!(files(&work).is_empty(), "{args:?}");
    }
}

#[test]
fn a_failure_after_the_template_is_written_removes_what_init_created() {
    // The template was once left behind when canon.toml could not be
    // written, and the retry then refused it as already there.
    use std::os::unix::fs::PermissionsExt as _;
    let fx = Fixture::new();
    let dir = work(&fx).join("locked");
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let probe = dir.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        std::fs::remove_file(probe).unwrap();
        let reason = concat!(
            "skip: this caller can bypass directory mode 0555 (for example, via ",
            "CAP_DAC_OVERRIDE); the rollback assertions did not run",
        );
        assert!(std::env::var_os("CI").is_none(), "{reason}");
        writeln!(std::io::stderr().lock(), "{reason}").unwrap();
        return;
    }
    let out = run_in(&fx, &dir, &["init", "my-rules", "--json"]);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(files(&dir).is_empty(), "{:?}", files(&dir).keys());
    let left: Vec<_> = std::fs::read_dir(dir.join("docs")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    let retry = run_in(&fx, &dir, &["init", "my-rules"]);
    assert_eq!(retry.status.code(), Some(0), "{}", text(&retry.stderr));
}

#[test]
fn a_failed_standards_path_removes_created_directories() {
    let fx = Fixture::new();
    let parent = work(&fx);
    let long = "x".repeat(300);
    let path = format!("a/{long}/standards");
    for root in ["new-root", "existing-root", "p/q/r"] {
        if root == "existing-root" {
            std::fs::create_dir(parent.join(root)).unwrap();
        }
        let out = run_in(
            &fx,
            &parent,
            &["init", "my-rules", root, "--path", &path, "--json"],
        );
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "io_failed");
        if root == "existing-root" {
            assert!(!parent.join(root).join("a").exists());
        } else {
            assert!(!parent.join(root).exists(), "{root} remains");
        }
    }
}

#[test]
fn a_root_that_is_not_a_directory_is_named() {
    let fx = Fixture::new();
    let work = work(&fx);
    std::fs::write(work.join("file"), "mine\n").unwrap();
    std::os::unix::fs::symlink("nowhere", work.join("dangling")).unwrap();
    for (root, code, message) in [
        ("file", "path_not_directory", "file: not a directory"),
        (
            "dangling",
            "path_link",
            "dangling: dangling is a symbolic link, which is never followed",
        ),
    ] {
        let out = run_in(&fx, &work, &["init", "my-rules", root, "--json"]);
        assert_eq!(out.status.code(), Some(1), "{root}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{root}");
        assert_eq!(error["error"], message, "{root}");
    }
    assert_eq!(files(&work).len(), 2);
}

#[test]
fn a_link_on_the_way_to_any_target_is_refused_and_nothing_is_written() {
    let fx = Fixture::new();
    let work = work(&fx);
    let outside = work.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    for (link, path, code) in [
        ("canon.toml", "docs/standards", "canon_exists"),
        ("docs", "docs/standards", "path_link"),
        ("docs/standards/_template", "docs/standards", "path_link"),
        ("_template", "_template", "path_link"),
        ("rules", "rules/inner", "path_link"),
    ] {
        let dir = work.join(link.replace('/', "-"));
        let at = dir.join(link);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&outside, &at).unwrap();
        let before = files(&dir);
        let out = run_in(&fx, &dir, &["init", "my-rules", "--json", "--path", path]);
        assert_eq!(out.status.code(), Some(1), "{link}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{link}: {error}");
        assert_eq!(files(&dir), before, "{link}");
        assert!(files(&outside).is_empty(), "{link}");
    }
}

#[test]
fn a_dangling_template_link_is_refused_without_writes() {
    let fx = Fixture::new();
    let dir = work(&fx);
    let parent = dir.join("docs/standards");
    std::fs::create_dir_all(&parent).unwrap();
    std::os::unix::fs::symlink("missing", parent.join("_template")).unwrap();
    let before = files(&dir);
    let out = run_in(&fx, &dir, &["init", "good", "--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "path_link");
    assert_eq!(files(&dir), before);
}

#[test]
fn a_directory_link_as_init_root_is_refused_without_writes() {
    let fx = Fixture::new();
    let work = work(&fx);
    let outside = work.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink("outside", work.join("link")).unwrap();
    let before = files(&work);
    for root in ["link", "link/", "link/."] {
        let out = run_in(&fx, &work, &["init", "good", root, "--json"]);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "path_link", "{root}");
        assert_eq!(files(&work), before);
        assert!(files(&outside).is_empty());
    }
}
