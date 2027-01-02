//! Integration coverage for the release version gate's install pins: the version
//! and commit that the skill, the plugin README and the wiki tell a user to install.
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
    reason = "a test sets up fixture files and runs a gate script; production code may not"
)]

mod support;

use std::fs;
use std::path::PathBuf;

use support::CommandDeadline;
use support::script::{copy_script, git};

const SKILL: &str = "skills/canon/SKILL.md";

const MIRROR: &str = "plugin/skills/canon/SKILL.md";

const PLUGIN: &str = "plugin/README.md";

const WIKI: &str = "wiki/Home.md";

const ADAPTER: &str = "plugin/.orbit-plugin/README.md";

const ADAPTER_PIN: &str = "plugin/.orbit-plugin/lib/canon_orbit/canon_cli.py";

const BUILD: &str = "cargo install --git https://github.com/constellation-works/canon --rev";

const MARK: &str = "**Do not install this version:** it was never published, use 0.5.0.";

/// A checkout whose manifests are at 0.4.0 and whose pins name 0.3.0, as between
/// the version bump and the step that moves the pins.
struct Checkout {
    temp: cw_testkit::TempRoot,
    root: PathBuf,
    script: PathBuf,
}

impl Checkout {
    fn new() -> Self {
        let temp = cw_testkit::TempRoot::new("CANON").unwrap();
        let root = temp.path().join("repo");
        let script = copy_script("check-release-version.py", &root);
        let checkout = Self { temp, root, script };
        checkout.bump("0.4.0");
        checkout.changelog(&[
            "## 0.4.0 - 2027-02-01",
            "## 0.3.0 - 2027-01-01",
            "## 0.2.0 - 2026-12-01",
        ]);
        checkout.pin("0.3.0", &commit('a'));
        checkout.write(
            ADAPTER_PIN,
            &format!("CANON_COMMIT = \"{}\"\n", commit('f')),
        );
        checkout.write(
            ADAPTER,
            &format!("{BUILD} {} --locked canon\n", commit('f')),
        );
        checkout
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn replace(&self, name: &str, from: &str, to: &str) {
        let text = fs::read_to_string(self.root.join(name)).unwrap();
        assert!(text.contains(from), "{name} holds no {from}");
        self.write(name, &text.replacen(from, to, 1));
    }

    fn bump(&self, version: &str) {
        self.write(
            "Cargo.toml",
            &format!("[workspace.package]\nversion = \"{version}\"\n"),
        );
        let lock: String = ["canon", "canon-core", "canon-store"]
            .iter()
            .map(|name| format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n\n"))
            .collect();
        self.write("Cargo.lock", &lock);
        let manifest = format!("{{\"version\": \"{version}\"}}");
        for name in [
            "npm/package.json",
            "plugin/plugin.json",
            "plugin/.claude-plugin/plugin.json",
            "plugin/.codex-plugin/plugin.json",
        ] {
            self.write(name, &manifest);
        }
        self.write(
            ".claude-plugin/marketplace.json",
            &format!("{{\"plugins\": [{{\"name\": \"canon\", \"version\": \"{version}\"}}]}}"),
        );
        self.write(
            "plugin/.orbit-plugin/plugin.yaml",
            &format!("metadata:\n  version: {version}\n"),
        );
        self.write("docs/reference/install.md", "# Install\n");
        self.write("npm/README.md", "# canon\n");
    }

    /// `sections` under an empty `Unreleased`, each a heading and its body.
    fn changelog(&self, sections: &[&str]) {
        let body = sections.join("\n\n- A change.\n\n");
        self.write(
            "CHANGELOG.md",
            &format!("# Changelog\n\n## Unreleased\n\n{body}\n\n- First.\n"),
        );
    }

    fn pin(&self, version: &str, commit: &str) {
        let npm = format!("npm install -g @orbit-tools/canon@{version}\n");
        let build = format!("{BUILD} {commit} --locked canon\n");
        let skill = format!("Install canon {version}.\n{npm}{build}");
        self.write(SKILL, &skill);
        self.write(MIRROR, &skill);
        let adapter = format!("{BUILD} {} --locked canon\n", self::commit('f'));
        self.write(
            PLUGIN,
            &format!("{npm}{build}\nFor the adapter:\n{adapter}"),
        );
        self.write(
            WIKI,
            &format!("This guide follows Canon v{version}.\n{npm}"),
        );
    }

    /// The gate's exit status and all it printed.
    fn check(&self) -> (Option<i32>, String) {
        let out = self
            .temp
            .command("python3")
            .arg("-I")
            .arg(&self.script)
            .output_with_deadline()
            .unwrap();
        let mut text = String::from_utf8(out.stdout).unwrap();
        text.push_str(&String::from_utf8(out.stderr).unwrap());
        (out.status.code(), text)
    }
}

/// A commit ID of one repeated digit.
fn commit(digit: char) -> String {
    digit.to_string().repeat(40)
}

#[test]
fn pins_of_this_or_the_last_release_pass() {
    for (version, moved) in [("0.3.0", false), ("0.4.0", true)] {
        let checkout = Checkout::new();
        checkout.pin(version, &commit('a'));
        let (status, text) = checkout.check();
        assert_eq!(status, Some(0), "{text}");
        assert!(
            text.contains(&format!("refs/tags/v{version}: not in this checkout")),
            "{text}"
        );
        assert_eq!(text.contains("move them once 0.4.0"), !moved, "{text}");
    }
}

#[test]
fn a_pin_that_differs_in_one_place_fails_and_names_it() {
    for (name, from, to) in [
        (SKILL, "canon@0.3.0", "canon@0.2.0"),
        (SKILL, "Install canon 0.3.0", "Install canon 0.4.0"),
        (MIRROR, "canon@0.3.0", "canon@0.4.0"),
        (WIKI, "Canon v0.3.0", "Canon v0.2.0"),
        (SKILL, "canon@0.3.0", "canon@latest"),
        (SKILL, &commit('a'), &commit('b')),
        (MIRROR, &commit('a'), "aaaaaaa"),
        (PLUGIN, &commit('a'), &commit('b')),
        (PLUGIN, &commit('a'), &commit('f')),
        (PLUGIN, &commit('f'), &commit('b')),
        (ADAPTER, &commit('f'), &commit('b')),
        (ADAPTER_PIN, &commit('f'), "main"),
    ] {
        let checkout = Checkout::new();
        checkout.replace(name, from, to);
        let (status, text) = checkout.check();
        assert_eq!(status, Some(1), "{name}: {to}: {text}");
        assert!(
            text.contains(&format!("release-versions: {name}: ")),
            "{name}: {to}: {text}"
        );
    }
}

#[test]
fn the_pinned_version_must_be_one_the_changelog_allows() {
    let broken = format!("## 0.4.0 - 2027-02-01\n\n{MARK}");
    let all_broken = [broken.clone(), format!("## 0.3.0 - 2027-01-01\n\n{MARK}")];
    for (case, workspace, sections, pin, allowed) in [
        (
            "two releases old",
            "0.5.0",
            vec![
                "## 0.5.0 - 2027-03-01",
                "## 0.4.0 - 2027-02-01",
                "## 0.3.0 - 2027-01-01",
            ],
            "0.3.0",
            Some("0.5.0 or 0.4.0"),
        ),
        (
            "past an unpublished version",
            "0.5.0",
            vec!["## 0.5.0 - 2027-03-01", &broken, "## 0.3.0 - 2027-01-01"],
            "0.3.0",
            None,
        ),
        (
            "at an unpublished version",
            "0.5.0",
            vec!["## 0.5.0 - 2027-03-01", &broken, "## 0.3.0 - 2027-01-01"],
            "0.4.0",
            Some("0.5.0 or 0.3.0"),
        ),
        (
            "every older version marked",
            "0.5.0",
            vec!["## 0.5.0 - 2027-03-01", &all_broken[0], &all_broken[1]],
            "0.3.0",
            Some("0.5.0 (RELEASING.md"),
        ),
        (
            "no older version",
            "0.5.0",
            vec!["## 0.5.0 - 2027-03-01"],
            "0.3.0",
            Some("0.5.0 (RELEASING.md"),
        ),
        (
            "this version marked",
            "0.4.0",
            vec![&broken, "## 0.3.0 - 2027-01-01"],
            "0.4.0",
            Some("0.3.0 (RELEASING.md"),
        ),
        (
            "numbers, not text",
            "0.11.0",
            vec![
                "## 0.11.0 - 2027-03-01",
                "## 0.10.0 - 2027-02-01",
                "## 0.9.0 - 2027-01-01",
            ],
            "0.10.0",
            None,
        ),
    ] {
        let checkout = Checkout::new();
        checkout.bump(workspace);
        checkout.changelog(&sections);
        checkout.pin(pin, &commit('a'));
        let (status, text) = checkout.check();
        assert_eq!(status, Some(i32::from(allowed.is_some())), "{case}: {text}");
        if let Some(allowed) = allowed {
            assert!(
                text.contains(&format!("CHANGELOG.md allows {allowed}")),
                "{case}: {text}"
            );
            assert!(text.contains(WIKI), "{case}: {text}");
        }
    }
}

#[test]
fn a_local_tag_settles_the_commit() {
    let checkout = Checkout::new();
    let run = |args: &[&str]| git(&checkout.temp, &checkout.root, args);
    run(&["init", "-q"]);
    run(&["add", "-A"]);
    run(&["commit", "-qm", "release"]);
    run(&["tag", "-am", "v0.3.0", "v0.3.0"]);
    let (status, text) = checkout.check();
    assert_eq!(status, Some(1), "{text}");
    assert!(text.contains("but refs/tags/v0.3.0 is "), "{text}");
    for name in [SKILL, MIRROR, PLUGIN] {
        assert!(text.contains(name), "{text}");
    }

    let tagged = text
        .split("refs/tags/v0.3.0 is ")
        .nth(1)
        .unwrap()
        .trim()
        .to_owned();
    checkout.pin("0.3.0", &tagged);
    let (status, text) = checkout.check();
    assert_eq!(status, Some(0), "{text}");
    assert!(!text.contains("skipped"), "{text}");
}
