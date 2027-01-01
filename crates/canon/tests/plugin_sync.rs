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

/// An entry that takes a checked one's name before the sync writes is left alone. The driver
/// swaps it at the script's own seam, between its check and its first change.
#[test]
#[cfg(unix)]
fn sync_plugin_changes_only_the_entries_it_checked() {
    const SWAP: &str = r#"
import importlib.util, os, sys
script, entry, peer, aside = sys.argv[1:]
spec = importlib.util.spec_from_file_location("sync_plugin", script)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
original = module.sync
def sync(*args):
    os.rename(entry, aside)
    os.rename(peer, entry)
    original(*args)
module.sync = sync
sys.argv = [script]
sys.exit(module.main())
"#;
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    for (case, entry) in ["", "references", "old", "SKILL.md", "stale.md"]
        .into_iter()
        .enumerate()
    {
        let fixture = temp.path().join(format!("swap-{case}"));
        let root = fixture.join("repo");
        let script = copy_script("sync-plugin.py", &root);
        for (relative, text) in FILES {
            write(&root, relative, text);
        }
        write(&root, "skills/canon/references/amend.md", "# Amend\n");
        let mirror = root.join("plugin/skills/canon");
        for relative in ["SKILL.md", "references/amend.md", "old/gone.md", "stale.md"] {
            write(&mirror, relative, "# Old\n");
        }
        let entry_path = if entry.is_empty() {
            mirror.clone()
        } else {
            mirror.join(entry)
        };
        let peer = fixture.join("peer");
        if entry_path.is_dir() {
            for relative in ["SKILL.md", "amend.md", "gone.md", "stale.md"] {
                write(&peer, relative, "peer\n");
            }
        } else {
            fs::write(&peer, "peer\n").unwrap();
        }
        let held = |path: &Path| {
            if path.is_dir() {
                tree(path)
            } else {
                BTreeMap::from([(String::new(), fs::read_to_string(path).unwrap())])
            }
        };
        let before = held(&peer);
        let out = temp
            .command("python3")
            .args(["-I", "-B", "-c", SWAP])
            .arg(&script)
            .arg(&entry_path)
            .arg(&peer)
            .arg(fixture.join("aside"))
            .output_with_deadline()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{entry}: {stderr}");
        assert!(
            stderr.starts_with("plugin/skills/canon/")
                || stderr.starts_with("the skill could not be mirrored: "),
            "{entry}: {stderr}"
        );
        // What took the name still holds exactly what it held before.
        assert_eq!(held(&entry_path), before, "{entry}");
    }
}
