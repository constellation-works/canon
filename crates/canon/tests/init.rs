//! `canon init` through the built binary: it writes `canon.toml` and the
//! template and nothing else, the canon it starts lints clean, it is audited
//! in the data directory, and it preserves concurrent work when it refuses
//! a collision or rolls back after a write fails.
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
#[cfg(unix)]
use std::io::Write as _;
use std::path::Path;
use std::process::Output;

#[cfg(unix)]
use support::CommandDeadline as _;
use support::Fixture;

/// The variable that loads [`publication_probe`]'s library into the CLI.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const PRELOAD: &str = if cfg!(target_os = "macos") {
    "DYLD_INSERT_LIBRARIES"
} else {
    "LD_PRELOAD"
};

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
            #[cfg(windows)]
            let rel = rel.replace('\\', "/");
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

/// A staging directory left by another run was once reused: its files were
/// replaced, and it was published or removed whole. The shell takes the name
/// its own process will stage under, then becomes `canon`.
#[test]
#[cfg(unix)]
fn init_refuses_a_staging_directory_already_there() {
    use std::os::unix::fs::PermissionsExt as _;
    const LEAVE: &str = r#"
staging="docs/standards/.canon-init-$$.tmp"
mkdir -p "$staging"
echo mine > "$staging/STD-nn.md"
echo keep > "$staging/notes"
chmod "$MODE" .
exec "$0" init my-rules --json
"#;
    let fx = Fixture::new();
    // With mode 555 the declaration could not be published, so a run that got
    // past staging would roll back.
    for mode in ["755", "555"] {
        let dir = work(&fx).join(mode);
        std::fs::create_dir(&dir).unwrap();
        let out = fx
            .command("sh")
            .args(["-c", LEAVE, env!("CARGO_BIN_EXE_canon")])
            .env("MODE", mode)
            .current_dir(&dir)
            .output_with_deadline()
            .unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(out.status.code(), Some(1), "{mode}: {}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "canon_exists", "{mode}: {error}");
        // The directory itself is refused, not only the file init would replace.
        let message = error["error"].as_str().unwrap();
        assert!(message.contains(".tmp already exists"), "{mode}: {message}");
        let left = files(&dir);
        let held: Vec<_> = left.values().map(Vec::as_slice).collect();
        assert_eq!(held, [b"mine\n", b"keep\n"], "{mode}: {:?}", left.keys());
        assert!(
            left.keys()
                .all(|path| path.starts_with("docs/standards/.canon-init-")),
            "{mode}: {:?}",
            left.keys()
        );
    }
}

/// A link at the staging name is refused as a link, not as taken: init never
/// follows it, so the link keeps its target and a live target keeps its
/// files. The shell takes the name its own process stages under, then execs
/// `canon`, which keeps that process id.
#[test]
#[cfg(unix)]
fn init_refuses_a_staging_link_without_following_it() {
    const LINK: &str = r#"
staging="docs/standards/.canon-init-$$.tmp"
ln -s "$TARGET" "$staging"
exec "$0" init my-rules --json
"#;
    let fx = Fixture::new();
    let parent = work(&fx);
    for (case, live) in [("live", true), ("dangling", false)] {
        let dir = parent.join(case);
        std::fs::create_dir_all(dir.join("docs/standards")).unwrap();
        let target = parent.join(format!("{case}-target"));
        let held = if live {
            std::fs::create_dir(&target).unwrap();
            std::fs::write(target.join("keep"), "keep\n").unwrap();
            files(&target)
        } else {
            BTreeMap::new()
        };
        let out = fx
            .command("sh")
            .args(["-c", LINK, env!("CARGO_BIN_EXE_canon")])
            .env("TARGET", &target)
            .current_dir(&dir)
            .output_with_deadline()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{case}: {}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "path_link", "{case}: {error}");
        let message = error["error"].as_str().unwrap();
        assert!(
            message.starts_with("docs/standards/.canon-init-")
                && message.ends_with("is a symbolic link, which is never followed"),
            "{case}: {message}"
        );
        // The link is the only entry: nothing else was written under the root.
        let left: Vec<String> = files(&dir).into_keys().collect();
        assert_eq!(left.len(), 1, "{case}: {left:?}");
        let name = left.first().unwrap();
        assert!(
            name.starts_with("docs/standards/.canon-init-") && name.ends_with(".tmp"),
            "{case}: {name}"
        );
        assert_eq!(
            std::fs::read_link(dir.join(name)).unwrap(),
            target,
            "{case}"
        );
        if live {
            assert_eq!(files(&target), held, "{case}");
        } else {
            assert!(
                std::fs::symlink_metadata(&target).is_err(),
                "{case}: the dangling target was created"
            );
        }
    }
}

/// Pause the real CLI immediately before publishing the declaration, or
/// before renaming the completed staging directory. The peer finishes its
/// writes before the syscall resumes, independent of scheduling.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn publication_probe(fx: &Fixture) -> std::path::PathBuf {
    let source = fx.elsewhere("publication.c");
    let library = fx.elsewhere("publication.so");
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

/* dyld leaves calls from the interposing image alone, so a hook reaches the
 * original by its own name there. */
#ifdef __APPLE__
#define HOOK(name) probe_##name
#define REAL(name) name
#define INTERPOSE(name) \
    __attribute__((used)) static struct { const void *hook; const void *original; } \
    interpose_##name __attribute__((section("__DATA,__interpose"))) = { \
        (const void *)&probe_##name, (const void *)&name };
#else
#define HOOK(name) name
#define REAL(name) ((__typeof__(&name))dlsym(RTLD_NEXT, #name))
#define INTERPOSE(name)
#endif

static int pause_publication(void) {
    int fd = open(getenv("INIT_READY"), O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd < 0) return -1;
    close(fd);
    for (int i = 0; i < 3000; i++) {
        if (!access(getenv("INIT_RELEASE"), F_OK)) return 0;
        usleep(10000);
    }
    return -1;
}

static int fail_sync;
static int fail_undo_sync;

static int removal(const char *to) {
    const char *end = strrchr(to, '.');
    return getenv("INIT_FAIL_UNDO") && end && !strcmp(end, ".del");
}

static int declaration_unlink(const char *path) {
    const char *name = strrchr(path, '/');
    return getenv("INIT_FAIL_UNLINK_DECLARATION")
        && !strcmp(name ? name + 1 : path, "canon.toml");
}

/* The last staged file's temporary is gone: the staging directory is whole. */
static int stage_complete(const char *path) {
    static int files;
    return getenv("INIT_AFTER_STAGE") && strstr(path, "/.canon-init-") && ++files == 5;
}

int HOOK(unlink)(const char *path) {
    if (stage_complete(path)) {
        int result = REAL(unlink)(path);
        pause_publication();
        return result;
    }
    if (declaration_unlink(path)) {
        errno = EACCES;
        return -1;
    }
    return REAL(unlink)(path);
}
INTERPOSE(unlink)

int HOOK(linkat)(int from_fd, const char *from, int to_fd, const char *to, int flags) {
    const char *name = strrchr(to, '/');
    if (strcmp(name ? name + 1 : to, "canon.toml"))
        return REAL(linkat)(from_fd, from, to_fd, to, flags);
    if (getenv("INIT_AFTER_LINK")) {
        int result = REAL(linkat)(from_fd, from, to_fd, to, flags);
        if (!result) {
            pause_publication();
            fail_sync = 1;
        }
        return result;
    }
    if (!getenv("INIT_STAGE") && !getenv("INIT_BEFORE_RENAME")) {
        if (pause_publication() < 0 || getenv("INIT_FAIL")) {
            errno = EIO;
            return -1;
        }
    }
    return REAL(linkat)(from_fd, from, to_fd, to, flags);
}
INTERPOSE(linkat)

static int template(const char *to) {
    const char *name = strrchr(to, '/');
    return !strcmp(name ? name + 1 : to, "_template");
}

static int before_rename(const char *to) {
    if (removal(to)) {
        errno = EACCES;
        return -1;
    }
    if (!template(to)) return 0;
    if (getenv("INIT_STAGE") || getenv("INIT_UNSUPPORTED")) {
        pause_publication();
        errno = EIO;
        return -1;
    }
    if (getenv("INIT_BEFORE_RENAME") && pause_publication()) {
        errno = EIO;
        return -1;
    }
    return 0;
}

static int after_rename(const char *to, int result) {
    if (!result && template(to) && getenv("INIT_AFTER_RENAME")) {
        pause_publication();
        fail_sync = 1;
    }
    return result;
}

int HOOK(rename)(const char *from, const char *to) {
    if (before_rename(to)) return -1;
    return after_rename(to, REAL(rename)(from, to));
}
INTERPOSE(rename)

/* The rename that never replaces, and what a filesystem without it answers. */
#ifdef __APPLE__
#define RENAME_NEW renameatx_np
#define NO_RENAME_NEW ENOTSUP
#else
#define RENAME_NEW renameat2
#define NO_RENAME_NEW EINVAL
#endif
#define EACH(macro, name) macro(name)

int EACH(HOOK, RENAME_NEW)(int from_fd, const char *from, int to_fd, const char *to,
                           unsigned flags) {
    if (before_rename(to)) {
        if (getenv("INIT_UNSUPPORTED")) errno = NO_RENAME_NEW;
        return -1;
    }
    return after_rename(to, EACH(REAL, RENAME_NEW)(from_fd, from, to_fd, to, flags));
}
EACH(INTERPOSE, RENAME_NEW)

int HOOK(fsync)(int fd) {
    if (fail_sync) {
        fail_sync = 0;
        if (getenv("INIT_FAIL_UNDO_SYNC")) {
            fail_undo_sync = 1;
        }
        errno = EIO;
        return -1;
    }
    if (fail_undo_sync) {
        fail_undo_sync = 0;
        errno = EIO;
        return -1;
    }
    return REAL(fsync)(fd);
}
INTERPOSE(fsync)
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
    let built = cc.output_with_deadline().unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));
    library
}

/// Another writer can take `_template` after init found it vacant. What it
/// puts there is kept and reported, an empty directory included, which a plain
/// rename would replace. Left vacant, the same pause publishes everything. A
/// rename that fails, or that the filesystem does not have, leaves nothing. A
/// staging directory that is no longer init's own is neither published nor
/// removed.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn init_keeps_what_another_writer_puts_at_the_template_before_the_rename() {
    use std::os::unix::fs::MetadataExt as _;
    use support::pause::{Release, within_wait};

    let fx = Fixture::new();
    let parent = work(&fx);
    let library = publication_probe(&fx);
    let plain = run_in(&fx, &parent, &["init", "my-rules", "plain"]);
    assert!(plain.status.success(), "{}", text(&plain.stderr));
    for (case, pause, code) in [
        ("vacant", "INIT_BEFORE_RENAME", None),
        (
            "empty-directory",
            "INIT_BEFORE_RENAME",
            Some("canon_exists"),
        ),
        ("directory", "INIT_BEFORE_RENAME", Some("canon_exists")),
        ("file", "INIT_BEFORE_RENAME", Some("canon_exists")),
        ("dangling-link", "INIT_BEFORE_RENAME", Some("path_link")),
        ("failed-rename", "INIT_STAGE", Some("io_failed")),
        ("unsupported", "INIT_UNSUPPORTED", Some("io_failed")),
        (
            "replaced-staging",
            "INIT_AFTER_STAGE",
            Some("concurrent_edit"),
        ),
    ] {
        let root = parent.join(case);
        let standards = root.join("docs/standards");
        let ready = fx.elsewhere(&format!("{case}.ready"));
        let release = fx.elsewhere(&format!("{case}.release"));
        let mut cmd = fx.cmd(&["init", "my-rules", case, "--json"]);
        cmd.current_dir(&parent)
            .env(PRELOAD, &library)
            .env(pause, "1")
            .env("INIT_READY", &ready)
            .env("INIT_RELEASE", &release)
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn_guarded().unwrap();
        let mut release = Release::new(&release);
        within_wait(&mut child, &ready).unwrap();
        let names = || -> Vec<_> {
            std::fs::read_dir(&standards)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect()
        };
        let staged = names();
        assert!(
            staged.len() == 1 && staged[0].starts_with(".canon-init-"),
            "{case}: {staged:?}"
        );
        // The name another writer takes.
        let name = if case == "replaced-staging" {
            staged[0].as_str()
        } else {
            "_template"
        };
        let taken = standards.join(name);
        let mut expected = BTreeMap::new();
        match case {
            "empty-directory" => std::fs::create_dir(&taken).unwrap(),
            "directory" => {
                std::fs::create_dir(&taken).unwrap();
                std::fs::write(taken.join("peer.md"), b"peer\n").unwrap();
                expected.insert("_template/peer.md".to_owned(), b"peer\n".to_vec());
            }
            "file" => {
                std::fs::write(&taken, b"peer\n").unwrap();
                expected.insert("_template".to_owned(), b"peer\n".to_vec());
            }
            "dangling-link" => {
                std::os::unix::fs::symlink("missing", &taken).unwrap();
                expected.insert("_template".to_owned(), b"missing".to_vec());
            }
            "replaced-staging" => {
                std::fs::rename(&taken, fx.elsewhere("staged-aside")).unwrap();
                std::fs::create_dir(&taken).unwrap();
            }
            _ => {}
        }
        let peer = std::fs::symlink_metadata(&taken)
            .ok()
            .map(|meta| meta.ino());
        release.signal();
        let out = child.finish();
        let Some(code) = code else {
            assert!(out.status.success(), "{case}: {}", text(&out.stderr));
            assert_eq!(files(&root), files(&parent.join("plain")), "{case}");
            continue;
        };
        assert!(!out.status.success(), "{case}: {}", text(&out.stdout));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{case}: {error}");
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains(&format!("docs/standards/{name}")),
            "{case}: {message}"
        );
        // Only a name the error does not already report as taken is listed.
        assert_eq!(
            message.ends_with(&format!("; review before retrying: docs/standards/{name}")),
            case == "replaced-staging",
            "{case}: {message}"
        );
        assert_eq!(
            message.contains("use a directory on another filesystem"),
            case == "unsupported",
            "{case}: {message}"
        );
        let Some(peer) = peer else {
            assert!(!root.exists(), "{case}: init left a directory");
            continue;
        };
        let kept = std::fs::symlink_metadata(&taken).unwrap().ino();
        assert_eq!(kept, peer, "{case}: another writer's entry was replaced");
        assert!(!root.join("canon.toml").exists(), "{case}");
        assert_eq!(files(&standards), expected, "{case}");
        assert_eq!(names(), [name], "{case}: init left its staging directory");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn init_rollback_keeps_peer_changes_and_removes_unchanged_owned_entries() {
    use support::pause::{Release, within_wait};

    let fx = Fixture::new();
    let parent = work(&fx);
    let library = publication_probe(&fx);
    for (case, new_root, code) in [
        ("existing-root-collision", false, "canon_exists"),
        ("new-root-collision", true, "canon_exists"),
        ("edited-template", true, "canon_exists"),
        ("edited-stage", false, "io_failed"),
        ("template-sync-failure", true, "io_failed"),
        ("edited-declaration", true, "io_failed"),
        ("replaced-template", true, "io_failed"),
        ("replaced-docs", true, "io_failed"),
        ("file-for-docs", true, "io_failed"),
        ("replaced-root", true, "io_failed"),
        ("linked-root-slash", false, "io_failed"),
        ("linked-root-dot", false, "io_failed"),
    ] {
        let root = parent.join(case);
        if !new_root {
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("unrelated"), b"original bytes\n").unwrap();
        }
        let ready = fx.elsewhere(&format!("{case}.ready"));
        let release = fx.elsewhere(&format!("{case}.release"));
        let argument = match case {
            "linked-root-slash" => format!("{case}/"),
            "linked-root-dot" => format!("{case}/."),
            _ => case.to_owned(),
        };
        let mut cmd = fx.cmd(&["init", "my-rules", &argument, "--json"]);
        cmd.current_dir(&parent)
            .env(PRELOAD, &library)
            .env("INIT_READY", &ready)
            .env("INIT_RELEASE", &release)
            .stderr(std::process::Stdio::piped());
        match case {
            "edited-stage" => cmd.env("INIT_STAGE", "1"),
            "template-sync-failure" | "linked-root-slash" | "linked-root-dot" => {
                cmd.env("INIT_AFTER_RENAME", "1")
            }
            "edited-declaration" => cmd.env("INIT_AFTER_LINK", "1"),
            _ if code == "io_failed" => cmd.env("INIT_FAIL", "1"),
            _ => &mut cmd,
        };
        let mut child = cmd.spawn_guarded().unwrap();
        let mut release = Release::new(&release);
        within_wait(&mut child, &ready).unwrap();
        let standards = root.join("docs/standards");
        let template = if case == "edited-stage" {
            std::fs::read_dir(&standards)
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path()
        } else {
            standards.join("_template")
        };
        assert!(template.join("why.md").is_file(), "{case}");

        let retired = parent.join(format!("{case}-moved"));
        let replaced = match case {
            "replaced-root" | "linked-root-slash" | "linked-root-dot" => Some(root.clone()),
            "replaced-docs" | "file-for-docs" => Some(root.join("docs")),
            "replaced-template" => Some(template.clone()),
            _ => None,
        };
        let mut expected = BTreeMap::new();
        if !new_root {
            expected.insert("unrelated".to_owned(), b"original bytes\n".to_vec());
        }
        if code == "canon_exists" || case == "edited-declaration" {
            let peer = b"peer declaration\n";
            std::fs::write(root.join("canon.toml"), peer).unwrap();
            expected.insert("canon.toml".to_owned(), peer.to_vec());
        }
        if matches!(case, "edited-template" | "edited-stage") {
            for (at, bytes) in [
                (root.join("peer.txt"), &b"root addition\n"[..]),
                (root.join("docs/notes.md"), &b"intermediate addition\n"[..]),
                (template.join("peer.md"), &b"template addition\n"[..]),
                (template.join("why.md"), &b"in-place edit\n"[..]),
            ] {
                std::fs::write(&at, bytes).unwrap();
                expected.insert(
                    at.strip_prefix(&root).unwrap().to_str().unwrap().to_owned(),
                    bytes.to_vec(),
                );
            }
            // Even an identical-looking file can be a peer's replacement.
            let at = template.join("checks.md");
            let bytes = std::fs::read(&at).unwrap();
            std::fs::remove_file(&at).unwrap();
            std::fs::write(&at, &bytes).unwrap();
            expected.insert(
                at.strip_prefix(&root).unwrap().to_str().unwrap().to_owned(),
                bytes,
            );
        }
        let moved = replaced.as_ref().map(|at| {
            let before = files(at);
            std::fs::rename(at, &retired).unwrap();
            if case.starts_with("linked-root-") {
                std::os::unix::fs::symlink(&retired, at).unwrap();
            } else if case == "file-for-docs" {
                std::fs::write(at, b"peer file\n").unwrap();
                expected.insert("docs".to_owned(), b"peer file\n".to_vec());
            } else {
                std::fs::create_dir(at).unwrap();
            }
            before
        });
        release.signal();
        let out = child.finish();
        assert_eq!(out.status.code(), Some(1), "{case}: {}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{case}: {error}");
        // What a retry would meet is named with the original failure.
        let left = match case {
            "edited-template" | "replaced-template" | "file-for-docs" => {
                Some("docs/standards/_template".to_owned())
            }
            "edited-stage" => Some(template.strip_prefix(&root).unwrap().display().to_string()),
            "edited-declaration" => Some("canon.toml".to_owned()),
            _ => None,
        };
        let message = error["error"].as_str().unwrap();
        match left {
            Some(left) => assert!(
                message.ends_with(&format!("; review before retrying: {left}")),
                "{case}: {message}"
            ),
            None => assert!(!message.contains("review before"), "{case}: {message}"),
        }
        if case.starts_with("linked-root-") {
            assert_eq!(std::fs::read_link(&root).unwrap(), retired, "{case}");
        } else if case == "template-sync-failure" {
            assert!(
                !root.exists(),
                "init's root survived its failed rename sync"
            );
        } else {
            let actual = files(&root);
            assert_eq!(
                actual.keys().collect::<Vec<_>>(),
                expected.keys().collect::<Vec<_>>(),
                "{case}"
            );
            for (path, bytes) in expected {
                assert_eq!(actual[&path], bytes, "{case}: {path}");
            }
        }
        if let Some(at) = replaced {
            assert!(at.exists(), "the replacement was removed: {at:?}");
            assert_eq!(files(&retired), moved.unwrap(), "{case}");
        } else if matches!(case, "existing-root-collision" | "new-root-collision") {
            assert!(!root.join("docs").exists(), "init's directories are undone");
            std::fs::remove_file(root.join("canon.toml")).unwrap();
            let retry = run_in(&fx, &parent, &["init", "my-rules", case]);
            assert!(retry.status.success(), "{case}: {}", text(&retry.stderr));
        }
    }
}

/// The template's rename and the declaration's link can each land and then
/// fail to sync. In a repository that already has its standards directory,
/// init undoes what landed, so the same command then succeeds. When the undo
/// fails as well, the error keeps both failures and names what is left.
#[test]
#[cfg(target_os = "linux")]
fn init_retries_cleanly_or_names_what_is_left_after_a_failure_past_publication() {
    let fx = Fixture::new();
    let parent = work(&fx);
    let library = publication_probe(&fx);
    // The probe goes on at once: no peer writes in this test.
    let release = fx.elsewhere("released");
    std::fs::write(&release, "").unwrap();
    for (step, landed) in [
        ("INIT_AFTER_RENAME", "docs/standards/_template"),
        ("INIT_AFTER_LINK", "canon.toml"),
    ] {
        for undo_fails in [false, true] {
            let case = format!("{step}-{undo_fails}");
            let root = parent.join(&case);
            std::fs::create_dir_all(root.join("docs/standards")).unwrap();
            std::fs::write(root.join("docs/standards/README.md"), "mine\n").unwrap();
            let before = files(&root);
            let mut cmd = fx.cmd(&["init", "my-rules", &case, "--json"]);
            cmd.current_dir(&parent)
                .env(PRELOAD, &library)
                .env("INIT_READY", fx.elsewhere(&format!("{case}.ready")))
                .env("INIT_RELEASE", &release)
                .env(step, "1");
            if undo_fails {
                cmd.env("INIT_FAIL_UNDO", "1");
            }
            let out = cmd.output_with_deadline().unwrap();
            assert_eq!(out.status.code(), Some(1), "{case}: {}", text(&out.stderr));
            let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
            let message = error["error"].as_str().unwrap();
            assert!(
                message.starts_with(&format!("{landed}: Input/output error")),
                "{case}: {message}"
            );
            if undo_fails {
                assert_eq!(error["code"], "rollback_failed", "{case}: {error}");
                for said in [
                    "_template/why.md: Permission denied",
                    "review before retrying: docs/standards/_template",
                ] {
                    assert!(message.contains(said), "{case}: {message}");
                }
                let hint = error["hint"].as_str().unwrap();
                assert!(hint.contains("canon init"), "{case}: {hint}");
                assert!(!root.join("canon.toml").exists(), "{case}");
                std::fs::remove_dir_all(root.join("docs/standards/_template")).unwrap();
            } else {
                assert_eq!(error["code"], "io_failed", "{case}: {error}");
            }
            assert_eq!(files(&root), before, "{case}");
            let retry = run_in(&fx, &parent, &["init", "my-rules", &case]);
            assert!(retry.status.success(), "{case}: {}", text(&retry.stderr));
        }
    }
}

/// A post-link cleanup failure inside `Worktree::create` for `canon.toml`
/// folds into `rollback_failed` with its remedy hint, even when `_template`
/// rolls back cleanly.
#[test]
#[cfg(target_os = "linux")]
fn init_folds_declaration_undo_failures_into_rollback_failed() {
    let fx = Fixture::new();
    let parent = work(&fx);
    let library = publication_probe(&fx);
    let release = fx.elsewhere("released-decl");
    std::fs::write(&release, "").unwrap();
    for (case, env_var, undo_error, left_declaration) in [
        (
            "unlink-declaration",
            "INIT_FAIL_UNLINK_DECLARATION",
            "canon.toml: Permission denied",
            true,
        ),
        (
            "sync-declaration-undo",
            "INIT_FAIL_UNDO_SYNC",
            ".: Input/output error",
            false,
        ),
    ] {
        let root = parent.join(case);
        std::fs::create_dir_all(root.join("docs/standards")).unwrap();
        std::fs::write(root.join("docs/standards/README.md"), "mine\n").unwrap();
        let before = files(&root);
        let out = fx
            .cmd(&["init", "my-rules", case, "--json"])
            .current_dir(&parent)
            .env(PRELOAD, &library)
            .env("INIT_READY", fx.elsewhere(&format!("{case}.ready")))
            .env("INIT_RELEASE", &release)
            .env("INIT_AFTER_LINK", "1")
            .env(env_var, "1")
            .output_with_deadline()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{case}: {}", text(&out.stderr));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        let message = error["error"].as_str().unwrap();
        assert_eq!(error["code"], "rollback_failed", "{case}: {error}");
        assert!(
            message.starts_with("canon.toml: Input/output error"),
            "{case}: {message}"
        );
        assert!(
            message.contains(&format!("; the rollback failed too: {undo_error}")),
            "{case}: {message}"
        );
        let hint = error["hint"].as_str().unwrap();
        assert!(hint.contains("canon init"), "{case}: {hint}");
        assert!(!root.join("docs/standards/_template").exists(), "{case}");
        if left_declaration {
            assert!(
                message.ends_with("; review before retrying: canon.toml"),
                "{case}: {message}"
            );
            assert!(root.join("canon.toml").is_file(), "{case}");
            std::fs::remove_file(root.join("canon.toml")).unwrap();
        } else {
            assert!(!message.contains("review before"), "{case}: {message}");
            assert!(!root.join("canon.toml").exists(), "{case}");
        }
        assert_eq!(files(&root), before, "{case}");
        let retry = run_in(&fx, &parent, &["init", "my-rules", case]);
        assert!(retry.status.success(), "{case}: {}", text(&retry.stderr));
    }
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
#[cfg(unix)]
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
        let message = error["error"].as_str().unwrap();
        assert_eq!(message.matches("os error").count(), 1, "{message}");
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
    #[cfg(unix)]
    std::os::unix::fs::symlink("nowhere", work.join("dangling")).unwrap();
    for (root, code, message) in [
        ("file", "path_not_directory", "file: not a directory"),
        #[cfg(unix)]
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
    assert_eq!(files(&work).len(), if cfg!(unix) { 2 } else { 1 });
}

#[test]
#[cfg(unix)]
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
#[cfg(unix)]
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
#[cfg(unix)]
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
