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

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use support::CommandDeadline;
use support::script::{copy_script, git};

const SKILL: &str = "skills/canon/SKILL.md";

const MIRROR: &str = "plugin/skills/canon/SKILL.md";

const PLUGIN: &str = "plugin/README.md";

const WIKI: &str = "wiki/Home.md";

const ADAPTER: &str = "plugin/.orbit-plugin/README.md";

const ADAPTER_PIN: &str = "plugin/.orbit-plugin/lib/canon_orbit/canon_cli.py";

const BUILD: &str = "cargo install --git https://github.com/constellation-works/canon --rev";

/// A command with a place for the commit: nobody can run it, so it is no route.
const TEMPLATE: &str = "cargo install --git https://github.com/constellation-works/canon \
                        --rev <commit> --locked canon\n";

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
            &format!("{BUILD} {} --locked canon\n\n{TEMPLATE}", commit('f')),
        );
        checkout
    }

    fn below_git_ceiling() -> (Self, PathBuf) {
        let temp = cw_testkit::TempRoot::new("CANON").unwrap();
        let outer = temp.path().join("outer");
        let ceiling = outer.join("ceiling");
        let root = ceiling.join("repo");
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
            &format!("{BUILD} {} --locked canon\n\n{TEMPLATE}", commit('f')),
        );
        git(&checkout.temp, &outer, &["init", "-q"]);
        (checkout, ceiling)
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
        let guide = format!("{} with `version=v{version}`\n", link(commit));
        let skill = format!("Install canon {version}.\n{npm}{guide}{build}");
        self.write(SKILL, &skill);
        self.write(MIRROR, &skill);
        let adapter = format!("{BUILD} {} --locked canon\n", self::commit('f'));
        self.write(
            PLUGIN,
            &format!("{npm}{guide}{build}\nFor the adapter:\n{adapter}"),
        );
        let release = "https://github.com/constellation-works/canon/releases/tag/v";
        let docs = format!("{}\n", link(&format!("v{version}"))).repeat(6);
        self.write(
            WIKI,
            &format!("This guide follows [Canon v{version}]({release}{version}).\n{npm}{docs}"),
        );
    }

    fn initialize_git(&self) {
        let run = |args: &[&str]| git(&self.temp, &self.root, args);
        run(&["init", "-q"]);
        for (key, value) in [
            ("user.name", "test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgsign", "false"),
            ("tag.gpgsign", "false"),
        ] {
            run(&["config", key, value]);
        }
        run(&["add", "-A"]);
        run(&["commit", "-qm", "release"]);
    }

    /// The gate's exit status and all it printed.
    fn check(&self) -> (Option<i32>, String) {
        self.check_with_ceiling(None)
    }

    fn check_with_ceiling(&self, ceiling: Option<&OsStr>) -> (Option<i32>, String) {
        let mut command = self.temp.command("python3");
        command.current_dir(&self.root).arg("-I").arg(&self.script);
        if let Some(ceiling) = ceiling {
            command.env("GIT_CEILING_DIRECTORIES", ceiling);
        }
        let out = command.output_with_deadline().unwrap();
        let mut text = String::from_utf8(out.stdout).unwrap();
        text.push_str(&String::from_utf8(out.stderr).unwrap());
        (out.status.code(), text)
    }
}

/// A commit ID of one repeated digit.
fn commit(digit: char) -> String {
    digit.to_string().repeat(40)
}

/// A link to a page of canon's docs at `at`, a tag or a commit.
fn link(at: &str) -> String {
    format!("[docs](https://github.com/constellation-works/canon/blob/{at}/docs/page.md)")
}

#[test]
fn pins_of_this_or_the_last_release_pass_without_a_git_checkout() {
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
fn an_absent_tag_is_skipped_in_a_git_checkout() {
    let checkout = Checkout::new();
    checkout.initialize_git();
    let (status, text) = checkout.check();
    assert_eq!(status, Some(0), "{text}");
    assert!(
        text.contains("refs/tags/v0.3.0: not in this checkout"),
        "{text}"
    );
}

#[test]
fn a_git_ceiling_hides_an_outer_checkout() {
    let (checkout, ceiling) = Checkout::below_git_ceiling();
    let (status, text) = checkout.check_with_ceiling(Some(ceiling.as_os_str()));
    assert_eq!(status, Some(0), "{text}");
    assert!(
        text.contains("refs/tags/v0.3.0: not in this checkout"),
        "{text}"
    );
}

#[test]
fn git_ceiling_discovery_matches_git_for_malformed_local_tag() {
    let (checkout, ceiling) = Checkout::below_git_ceiling();
    let outer = ceiling.parent().unwrap();
    let ceiling_link = checkout.temp.path().join("ceiling-link");
    symlink(&ceiling, &ceiling_link).unwrap();
    let outer_link = checkout.temp.path().join("outer-link");
    symlink(outer, &outer_link).unwrap();
    let tags_dir = outer.join(".git/refs/tags");
    fs::create_dir_all(&tags_dir).unwrap();
    fs::write(tags_dir.join("v0.3.0"), format!("{}\n", "0".repeat(40))).unwrap();

    let join = |parts: &[&OsStr]| {
        let mut value = OsString::new();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                value.push(":");
            }
            value.push(part);
        }
        value
    };
    let with_suffix = |path: &Path, suffix: &str| {
        let mut value = OsString::from(path);
        value.push(suffix);
        value
    };

    let dot_segment = outer.join(".").join("ceiling");
    let alias_parent = outer_link.join("ceiling");
    let ceiling_trailing = with_suffix(&ceiling, "/");
    let ceiling_double_trailing = with_suffix(&ceiling, "//");
    let link_trailing = with_suffix(&ceiling_link, "/");
    let empty_and_ceiling = join(&[OsStr::new(""), ceiling.as_os_str()]);
    let empty_and_trailing = join(&[OsStr::new(""), ceiling_trailing.as_os_str()]);
    let empty_and_double_trailing = join(&[OsStr::new(""), ceiling_double_trailing.as_os_str()]);
    let empty_and_dot = join(&[OsStr::new(""), dot_segment.as_os_str()]);
    let empty_and_link = join(&[OsStr::new(""), ceiling_link.as_os_str()]);
    let empty_and_link_trailing = join(&[OsStr::new(""), link_trailing.as_os_str()]);
    let empty_and_alias_parent = join(&[OsStr::new(""), alias_parent.as_os_str()]);
    let rel_empty_and_link = join(&[OsStr::new(".."), OsStr::new(""), ceiling_link.as_os_str()]);
    let rel_and_ceiling = join(&[OsStr::new(".."), ceiling.as_os_str()]);
    let link_and_empty = join(&[ceiling_link.as_os_str(), OsStr::new("")]);

    for (case, value, hidden) in [
        ("ordinary absolute ceiling", ceiling.as_os_str(), true),
        (
            "symlink before empty element",
            link_and_empty.as_os_str(),
            true,
        ),
        (
            "empty then ordinary absolute",
            empty_and_ceiling.as_os_str(),
            true,
        ),
        (
            "empty then single trailing slash",
            empty_and_trailing.as_os_str(),
            true,
        ),
        (
            "relative then ordinary absolute",
            rel_and_ceiling.as_os_str(),
            true,
        ),
        ("relative entry", OsStr::new(".."), false),
        ("empty then symlink", empty_and_link.as_os_str(), false),
        (
            "empty then symlink trailing slash",
            empty_and_link_trailing.as_os_str(),
            false,
        ),
        (
            "empty then symlink parent alias",
            empty_and_alias_parent.as_os_str(),
            false,
        ),
        (
            "relative then empty then symlink",
            rel_empty_and_link.as_os_str(),
            false,
        ),
        ("empty then dot segment", empty_and_dot.as_os_str(), false),
        (
            "empty then double trailing slash",
            empty_and_double_trailing.as_os_str(),
            false,
        ),
        ("empty ceiling", OsStr::new(""), false),
    ] {
        let (status, text) = checkout.check_with_ceiling(Some(value));
        if hidden {
            assert_eq!(status, Some(0), "{case}: {text}");
            assert!(
                text.contains("refs/tags/v0.3.0: not in this checkout"),
                "{case}: {text}"
            );
        } else {
            assert_eq!(status, Some(1), "{case}: {text}");
            assert!(text.contains("refs/tags/v0.3.0"), "{case}: {text}");
            assert!(!text.contains("skipped"), "{case}: {text}");
        }
    }
}

#[test]
fn cancellation_during_tag_check_exits_cleanly_for_each_signal() {
    for (name, signum) in [("TERM", 15), ("HUP", 1), ("INT", 2)] {
        let checkout = Checkout::new();
        support::write_executable(
            &checkout.temp.bin().join("git"),
            format!("#!/bin/sh\nkill -{name} \"$PPID\"\nexec sleep 60\n"),
        );

        let out = checkout
            .temp
            .command("python3")
            .arg("-I")
            .arg(&checkout.script)
            .output_with_deadline()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert_eq!(out.status.code(), Some(128 + signum), "{name}: {stderr}");
        assert_eq!(stdout, "", "{name}: {stdout}");
        assert!(
            stderr.contains(&format!("release-versions: cancelled by signal {signum}")),
            "{name}: {stderr}"
        );
        assert!(!stderr.contains("Traceback"), "{name}: {stderr}");
        assert!(
            !stderr.contains("bounded_run.Cancelled"),
            "{name}: {stderr}"
        );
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

/// Each change is made in every file that has the route, and each file must be named.
#[test]
fn a_route_without_its_full_pin_fails_and_names_both() {
    let npm = "npm install -g @orbit-tools/canon@0.3.0\n";
    let twice = "npm install -g @orbit-tools/canon@0.3.0 @orbit-tools/canon\n";
    let (guide, docs) = (link(&commit('a')), link("v0.3.0"));
    let (at_main, short) = (link("main"), link("aaaaaaa"));
    let build = format!("{BUILD} {} --locked canon\n", commit('a'));
    let adapter = format!("{BUILD} {} --locked canon\n", commit('f'));
    let skills = &[SKILL, MIRROR, PLUGIN][..];
    let releases = &[SKILL, MIRROR, PLUGIN, WIKI][..];
    let adapters = &[PLUGIN, ADAPTER][..];
    for (names, route, from, to) in [
        (releases, "@orbit-tools/canon", "canon@0.3.0", "canon"),
        (
            releases,
            "@orbit-tools/canon",
            "canon@0.3.0",
            "canon@latest",
        ),
        (releases, "@orbit-tools/canon", "canon@0.3.0", "canon@0.3"),
        (releases, "@orbit-tools/canon", npm, ""),
        (releases, "@orbit-tools/canon", npm, twice),
        (skills, "/canon/blob/", &guide, &at_main),
        (skills, "/canon/blob/", &guide, &short),
        (skills, "/canon/blob/", &guide, &docs),
        (skills, "/canon/blob/", &guide, ""),
        (skills, "version=", "version=v0.3.0", "version=main"),
        (skills, "version=", "version=v0.3.0", ""),
        (skills, "cargo install", &build, ""),
        (skills, "cargo install", &build, BUILD),
        (skills, "cargo install", "--rev ", "--branch "),
        (adapters, "cargo install", &adapter, ""),
        (adapters, "cargo install", &adapter, BUILD),
        (adapters, "cargo install", &adapter, TEMPLATE),
        (&[WIKI], "/canon/blob/", &docs, &at_main),
        (&[WIKI], "/canon/blob/", &docs, &guide),
        (&[WIKI], "/canon/blob/", &docs, ""),
        (&[WIKI], "/canon/releases/", "/tag/v0.3.0", "/latest"),
        (&[WIKI], "/canon/releases/", "/releases/tag/v0.3.0", ""),
    ] {
        let checkout = Checkout::new();
        for name in names {
            checkout.replace(name, from, to);
        }
        let (status, text) = checkout.check();
        assert_eq!(status, Some(1), "{from:?} to {to:?}: {text}");
        for name in names {
            assert!(
                text.lines().any(|line| {
                    line.starts_with(&format!("release-versions: {name}: ")) && line.contains(route)
                }),
                "{name}: {from:?} to {to:?}: {text}"
            );
        }
    }
}

#[test]
fn the_adapter_may_pin_the_release_itself() {
    let checkout = Checkout::new();
    checkout.pin("0.3.0", &commit('f'));
    let (status, text) = checkout.check();
    assert_eq!(status, Some(0), "{text}");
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
    checkout.initialize_git();
    git(
        &checkout.temp,
        &checkout.root,
        &["tag", "-am", "v0.3.0", "v0.3.0"],
    );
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

#[test]
fn a_non_commit_local_tag_fails_closed() {
    let checkout = Checkout::new();
    checkout.initialize_git();
    git(
        &checkout.temp,
        &checkout.root,
        &["update-ref", "refs/tags/v0.3.0", "HEAD^{tree}"],
    );

    let (status, text) = checkout.check();
    assert_eq!(status, Some(1), "{text}");
    assert!(
        text.contains("rev-parse --verify refs/tags/v0.3.0"),
        "{text}"
    );
    assert!(!text.contains("skipped"), "{text}");
}

#[test]
fn a_broken_local_tag_ref_fails_closed() {
    let checkout = Checkout::new();
    checkout.initialize_git();
    git(
        &checkout.temp,
        &checkout.root,
        &["update-ref", "refs/tags/v0.3.0", "HEAD"],
    );
    fs::write(
        checkout.root.join(".git/refs/tags/v0.3.0"),
        format!("{}\n", "0".repeat(40)),
    )
    .unwrap();

    let (status, text) = checkout.check();
    assert_eq!(status, Some(1), "{text}");
    assert!(text.contains("refs/tags/v0.3.0"), "{text}");
    assert!(!text.contains("skipped"), "{text}");
}

#[test]
fn a_git_failure_inside_a_checkout_fails_closed() {
    let checkout = Checkout::new();
    checkout.initialize_git();
    support::write_executable(
        &checkout.temp.bin().join("git"),
        "#!/bin/sh\necho 'fatal: detected dubious ownership in repository' >&2\nexit 128\n",
    );

    let (status, text) = checkout.check();
    assert_eq!(status, Some(1), "{text}");
    assert!(text.contains("detected dubious ownership"), "{text}");
    assert!(!text.contains("skipped"), "{text}");
}
