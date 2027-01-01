//! Integration coverage for the plugin mirror and manifest check.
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
    reason = "a test sets up fixture files and runs the copied script; production code may not"
)]

mod support;

#[cfg(unix)]
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use support::CommandDeadline;
use support::script::copy_script;

const MANIFEST: &str = r#"{"name": "canon", "version": "0.1.0"}"#;

const SERVERS: &str = r#"{"mcpServers": {"canon": {"command": "canon", "args": ["mcp"]}}}"#;

const CODEX: &str = r#"{"name": "canon", "version": "0.1.0",
    "mcpServers": {"canon": {"type": "stdio", "command": "canon", "args": ["mcp"]}}}"#;

const MARKETPLACE: &str = r#"{"plugins": [{"name": "canon"}, {"name": "other"}]}"#;

const FILES: [(&str, &str); 9] = [
    ("Cargo.toml", "[workspace.package]\nversion = \"0.1.0\"\n"),
    ("skills/canon/SKILL.md", "# Canon\n"),
    ("plugin/plugin.json", MANIFEST),
    ("plugin/.claude-plugin/plugin.json", MANIFEST),
    ("plugin/.codex-plugin/plugin.json", CODEX),
    ("plugin/.mcp.json", SERVERS),
    ("plugin/mcp.json", SERVERS),
    (".claude-plugin/marketplace.json", MARKETPLACE),
    (".agents/plugins/marketplace.json", MARKETPLACE),
];

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn sync_plugin_names_the_file_and_place_of_each_malformed_document() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    let script = copy_script("sync-plugin.py", &root);
    for (relative, text) in FILES {
        write(&root, relative, text);
    }
    let run = |args: &[&str]| {
        let out = temp
            .command("python3")
            .arg("-I")
            .arg(&script)
            .args(args)
            .output_with_deadline()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    // The first run writes the mirror; the check then agrees with it.
    let (code, stderr) = run(&[]);
    assert_eq!(code, Some(0), "{stderr}");
    let (code, stderr) = run(&["--check"]);
    assert_eq!(code, Some(0), "{stderr}");

    for (relative, text, expected) in [
        ("plugin/.mcp.json", "null", ": null, expected an object"),
        ("plugin/mcp.json", "[]", ": a list, expected an object"),
        (
            "plugin/plugin.json",
            "\"canon\"",
            ": a string, expected an object",
        ),
        (
            "plugin/.claude-plugin/plugin.json",
            "true",
            ": a boolean, expected an object",
        ),
        (
            "plugin/.codex-plugin/plugin.json",
            "7",
            ": a number, expected an object",
        ),
        (
            ".claude-plugin/marketplace.json",
            "null",
            ": null, expected an object",
        ),
        ("plugin/.mcp.json", "{", ": unreadable: "),
        (
            "plugin/.mcp.json",
            r#"{"mcpServers": null}"#,
            ": mcpServers: null, expected an object",
        ),
        (
            "plugin/mcp.json",
            r#"{"mcpServers": ["canon"]}"#,
            ": mcpServers: a list, expected an object",
        ),
        (
            "plugin/mcp.json",
            r#"{"mcpServers": {"canon": null}}"#,
            ": mcpServers.canon: null, expected an object",
        ),
        ("plugin/mcp.json", "{}", ": servers [], expected ['canon']"),
        (
            ".agents/plugins/marketplace.json",
            r#"{"plugins": null}"#,
            ": plugins: null, expected a list",
        ),
        (
            ".agents/plugins/marketplace.json",
            r#"{"plugins": [{"name": "canon"}, null]}"#,
            ": plugins[1]: null, expected an object",
        ),
    ] {
        let valid = fs::read_to_string(root.join(relative)).unwrap();
        write(&root, relative, text);
        let (code, stderr) = run(&["--check"]);
        assert_eq!(code, Some(1), "{relative} {text}: {stderr}");
        assert!(
            stderr.starts_with(&format!("{relative}{expected}"))
                && stderr.ends_with("plugin: 1 problem(s)\n"),
            "{relative} {text}: {stderr}"
        );
        write(&root, relative, &valid);
    }
}

/// Every entry under `dir` by relative path: a file's text, a link's target, a directory's `/`.
#[cfg(unix)]
fn tree(dir: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            let kind = fs::symlink_metadata(&path).unwrap().file_type();
            let held = if kind.is_symlink() {
                format!("-> {}", fs::read_link(&path).unwrap().display())
            } else if kind.is_dir() {
                pending.push(path.clone());
                "/".to_owned()
            } else {
                fs::read_to_string(&path).unwrap()
            };
            found.insert(path.strip_prefix(dir).unwrap().display().to_string(), held);
        }
    }
    found
}

/// A link anywhere on or in either tree once let a sync write, remove or read outside it.
#[test]
#[cfg(unix)]
fn sync_plugin_acts_only_on_two_plain_trees() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let run = |script: &Path, args: &[&str]| {
        let out = temp
            .command("python3")
            .arg("-I")
            .arg(script)
            .args(args)
            .output_with_deadline()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for (case, link) in [
        "skills",
        "skills/canon",
        "skills/canon/references",
        "skills/canon/SKILL.md",
        "plugin/skills",
        "plugin/skills/canon",
        "plugin/skills/canon/references",
        "plugin/skills/canon/SKILL.md",
        "plugin/skills/canon/stale.md",
    ]
    .into_iter()
    .enumerate()
    {
        let fixture = temp.path().join(format!("case-{case}"));
        let root = fixture.join("repo");
        let script = copy_script("sync-plugin.py", &root);
        for (relative, text) in FILES {
            write(&root, relative, text);
        }
        write(&root, "skills/canon/references/amend.md", "# Amend\n");
        for (relative, text) in [
            ("SKILL.md", "# Old\n"),
            ("references/amend.md", "# Old\n"),
            ("stale.md", "stale\n"),
        ] {
            write(&root.join("plugin/skills/canon"), relative, text);
        }
        // Move the entry outside the repository and leave a link to it in its place.
        let outside = fixture.join("outside");
        fs::rename(root.join(link), &outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join(link)).unwrap();

        let before = tree(&fixture);
        for args in [&[][..], &["--check"]] {
            let (code, stderr) = run(&script, args);
            assert_eq!(code, Some(1), "{link} {args:?}: {stderr}");
            assert_eq!(
                stderr,
                format!("{link}: a link; the skill holds plain files only\nplugin: 1 problem(s)\n"),
                "{link} {args:?}"
            );
            assert_eq!(tree(&fixture), before, "{link} {args:?}");
        }

        // With the plain entry back, the same trees sync and the stale file goes.
        fs::remove_file(root.join(link)).unwrap();
        fs::rename(&outside, root.join(link)).unwrap();
        let (code, stderr) = run(&script, &[]);
        assert_eq!(code, Some(0), "{link}: {stderr}");
        assert_eq!(
            tree(&root.join("plugin/skills/canon")),
            tree(&root.join("skills/canon")),
            "{link}"
        );
    }
}

/// A plain file where the skill or a directory above it belongs is named as a place that needs a
/// directory, and the sync and the check both change nothing.
#[test]
#[cfg(unix)]
fn sync_plugin_says_a_directory_is_needed_where_a_plain_file_stands() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let run = |script: &Path, args: &[&str]| {
        let out = temp
            .command("python3")
            .arg("-I")
            .arg(script)
            .args(args)
            .output_with_deadline()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for (case, place) in ["skills", "plugin", "plugin/skills", "plugin/skills/canon"]
        .into_iter()
        .enumerate()
    {
        let fixture = temp.path().join(format!("file-{case}"));
        let root = fixture.join("repo");
        let script = copy_script("sync-plugin.py", &root);
        for (relative, text) in FILES {
            write(&root, relative, text);
        }
        // A whole mirror first, so the refusal below is the only difference from a clean run.
        let (code, stderr) = run(&script, &[]);
        assert_eq!(code, Some(0), "{place}: {stderr}");
        let (code, stderr) = run(&script, &["--check"]);
        assert_eq!(code, Some(0), "{place}: {stderr}");

        fs::remove_dir_all(root.join(place)).unwrap();
        fs::write(root.join(place), "a file\n").unwrap();
        let line = format!("{place}: a plain file; a directory is needed here");
        let before = tree(&fixture);
        for args in [&[][..], &["--check"]] {
            let (code, stderr) = run(&script, args);
            assert_eq!(code, Some(1), "{place} {args:?}: {stderr}");
            assert!(
                stderr.lines().any(|found| found == line),
                "{place} {args:?}: {stderr}"
            );
            assert_eq!(tree(&fixture), before, "{place} {args:?}");
        }
    }
}

/// A special file where the mirror belongs keeps the message for the entry found, which is not a
/// place that a directory would fix.
#[test]
#[cfg(unix)]
fn sync_plugin_names_a_special_file_where_the_mirror_belongs() {
    use std::os::unix::fs::FileTypeExt as _;

    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    let script = copy_script("sync-plugin.py", &root);
    for (relative, text) in FILES {
        write(&root, relative, text);
    }
    let fifo = root.join("plugin/skills/canon");
    fs::create_dir_all(fifo.parent().unwrap()).unwrap();
    let made = temp
        .command("mkfifo")
        .arg(&fifo)
        .output_with_deadline()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    for args in [&[][..], &["--check"]] {
        let out = temp
            .command("python3")
            .arg("-I")
            .arg(&script)
            .args(args)
            .output_with_deadline()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
        assert_eq!(
            stderr,
            "plugin/skills/canon: not a plain file or directory; the skill holds plain files only\n\
             plugin: 1 problem(s)\n",
            "{args:?}"
        );
        assert!(
            fs::symlink_metadata(&fifo).unwrap().file_type().is_fifo(),
            "{args:?}: the special file was changed"
        );
    }
}

/// A directory or file renamed away while a sync runs, and the one that takes its name, both keep
/// what they held: the sync stops at its next change. The driver renames at the script's own
/// seams, so the order is fixed.
#[test]
#[cfg(unix)]
fn sync_plugin_stops_when_a_checked_entry_is_replaced() {
    const SWAP: &str = r#"
import importlib.util, os, sys
script, seam, entry, peer, aside = sys.argv[1:]
spec = importlib.util.spec_from_file_location("sync_plugin", script)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
owner, name, after = {
    "before the first change": (module, "sync", False),
    "after the first change": (module.Tree, "remove", True),
    "after a directory is created": (module.os, "mkdir", True),
}[seam]
original = getattr(owner, name)
def swapped(*args, **options):
    setattr(owner, name, original)
    if after:
        original(*args, **options)
    os.rename(entry, aside)
    os.rename(peer, entry)
    if not after:
        original(*args, **options)
setattr(owner, name, swapped)
sys.argv = [script]
sys.exit(module.main())
"#;
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let before = "before the first change";
    let after = "after the first change";
    let created = "after a directory is created";
    for (case, (seam, entry)) in [
        (before, "plugin"),
        (before, "plugin/skills"),
        (before, "plugin/skills/canon"),
        (before, "plugin/skills/canon/references"),
        (before, "plugin/skills/canon/old"),
        (before, "plugin/skills/canon/SKILL.md"),
        (before, "plugin/skills/canon/stale.md"),
        (after, "plugin"),
        (after, "plugin/skills"),
        (after, "plugin/skills/canon"),
        (after, "plugin/skills/canon/references"),
        (after, "plugin/skills/canon/old"),
        (after, "plugin/skills/canon/SKILL.md"),
        (after, "plugin/skills/canon/stale.md"),
        (created, "plugin/skills/canon/new"),
    ]
    .into_iter()
    .enumerate()
    {
        let fixture = temp.path().join(format!("swap-{case}"));
        let root = fixture.join("repo");
        let script = copy_script("sync-plugin.py", &root);
        for (relative, text) in FILES {
            write(&root, relative, text);
        }
        for relative in ["references/amend.md", "new/added.md"] {
            write(&root.join("skills/canon"), relative, "# New\n");
        }
        for relative in ["SKILL.md", "references/amend.md", "old/gone.md", "stale.md"] {
            write(&root.join("plugin/skills/canon"), relative, "# Old\n");
        }
        // The newcomer is a copy with other bytes, so acting on it by name would show.
        let (held, peer) = (root.join(entry), fixture.join("peer"));
        if held.is_dir() {
            for (path, text) in tree(&held) {
                if text != "/" {
                    write(&peer, &path, "peer\n");
                }
            }
        } else if held.exists() {
            fs::write(&peer, "peer\n").unwrap();
        } else {
            write(&peer, "added.md", "peer\n");
        }
        let start = tree(&fixture);
        let out = temp
            .command("python3")
            .args(["-I", "-B", "-c", SWAP])
            .arg(&script)
            .arg(seam)
            .arg(&held)
            .arg(&peer)
            .arg(fixture.join("aside"))
            .output_with_deadline()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{seam}, {entry}: {stderr}");
        assert!(
            stderr.contains("the skill could not be mirrored: "),
            "{seam}, {entry}: {stderr}"
        );

        // Everything the sync had changed when the entry was replaced, then the two renames.
        // Nothing else may differ, in the repository or outside it.
        let mut expected = start;
        let mirror = |relative: &str| format!("repo/plugin/skills/canon/{relative}");
        if seam != before {
            expected.remove(&mirror("old/gone.md"));
        }
        if seam == created {
            expected.remove(&mirror("old"));
            expected.remove(&mirror("stale.md"));
            expected.insert(mirror("SKILL.md"), "# Canon\n".to_owned());
            expected.insert(mirror("new"), "/".to_owned());
        }
        let at = format!("repo/{entry}");
        let expected: BTreeMap<_, _> = expected
            .into_iter()
            .map(|(path, text)| {
                let moved = |from: &str, to: &str| {
                    path.strip_prefix(from)
                        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                        .map(|rest| format!("{to}{rest}"))
                };
                let renamed = moved("peer", &at).or_else(|| moved(&at, "aside"));
                (renamed.unwrap_or(path), text)
            })
            .collect();
        assert_eq!(tree(&fixture), expected, "{seam}, {entry}");
    }
}
