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
