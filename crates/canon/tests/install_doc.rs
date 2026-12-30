//! Integration coverage for the documented release install: the commands run
//! `install.sh` only after verifying it, and the document check refuses others.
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
    reason = "a test sets up fixture files and runs documented commands; production code may not"
)]

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use support::script::{copy_script, repo_root};
use support::{CommandDeadline, write_executable};

/// Serves `$ASSETS/<name>` for the last argument's URL, as `curl --output` does.
const CURL: &str = r#"#!/bin/sh
while [ "$1" != "--output" ]; do shift; done
cp "$ASSETS/${3##*/}" "$2"
"#;

/// Records that it ran, and installs a `canon` for the release smoke test.
const INSTALLER: &str = r#"#!/bin/sh
echo "$1" > "$RAN"
if [ -n "${CANON_INSTALL_DIR:-}" ]; then
    mkdir -p "$CANON_INSTALL_DIR"
    printf '#!/bin/sh\necho canon\n' > "$CANON_INSTALL_DIR/canon"
    chmod +x "$CANON_INSTALL_DIR/canon"
fi
"#;

/// Build fixture metadata beside the installer.
const LIST: &str = "sh ../fixture-release.sh . vX.Y.Z";

/// A signed release in a fixture directory, with a fake `curl` that serves it.
struct Release {
    temp: cw_testkit::TempRoot,
}

impl Release {
    fn new() -> Self {
        let temp = cw_testkit::TempRoot::new("CANON").unwrap();
        for dir in ["bin", "assets", "tmp"] {
            fs::create_dir_all(temp.path().join(dir)).unwrap();
        }
        write_executable(&temp.path().join("bin/curl"), CURL);
        fs::copy(
            repo_root().join("scripts/fixture-release.sh"),
            temp.path().join("fixture-release.sh"),
        )
        .unwrap();
        let release = Self { temp };
        release.shell("openssl genrsa -out key.pem 2048");
        release.shell("openssl rsa -in key.pem -pubout -out release-signing.pub");
        release.shell("cp release-signing.pub canon-release-signing.pub");
        release.publish();
        release
    }

    fn path(&self, name: &str) -> PathBuf {
        self.temp.path().join(name)
    }

    /// Write a good installer and its signed list over whatever a case left.
    fn publish(&self) {
        fs::write(self.path("assets/install.sh"), INSTALLER).unwrap();
        self.shell(&format!("cd assets && {LIST}"));
        self.sign();
    }

    fn sign(&self) {
        self.shell(
            "cd assets && openssl dgst -sha256 -sign ../key.pem \
             -out canon-checksums.txt.sig canon-checksums.txt",
        );
    }

    /// Run `code` in the fixture; whether it succeeded.
    fn run(&self, code: &str) -> bool {
        let path = std::env::var("PATH").unwrap();
        let bin = self.path("bin");
        self.temp
            .command("sh")
            .args(["-c", code])
            .current_dir(self.temp.path())
            .env("PATH", format!("{}:{path}", bin.display()))
            .env("ASSETS", self.path("assets"))
            .env("RAN", self.path("ran"))
            .env("TMPDIR", self.path("tmp"))
            .output_with_deadline()
            .unwrap()
            .status
            .success()
    }

    fn shell(&self, code: &str) {
        assert!(self.run(code), "fixture command failed: {code}");
    }
}

/// The one shell block of `document` that verifies the installer.
fn documented_block(document: &str) -> String {
    let text = fs::read_to_string(repo_root().join(document)).unwrap();
    let blocks: Vec<_> = text
        .split("```sh\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap())
        .filter(|block| block.contains("sh install.sh"))
        .collect();
    assert_eq!(blocks.len(), 1, "{document}");
    blocks[0].to_owned()
}

#[test]
fn the_documented_install_runs_only_an_installer_the_signed_list_names() {
    let release = Release::new();
    let altered_list = format!("echo '# more' >> install.sh; {LIST}");
    let other = LIST.replace("vX.Y.Z", "v1.2.3");
    for document in ["docs/reference/install.md", "RELEASING.md"] {
        let block = documented_block(document);
        let ran = release.path("ran");

        assert!(release.run(&block), "{document}: a good release installs");
        assert_eq!(fs::read_to_string(&ran).unwrap(), "vX.Y.Z\n");
        fs::remove_file(&ran).unwrap();

        for (case, change, signed) in [
            ("altered installer", "echo '# more' >> install.sh", false),
            ("altered list", altered_list.as_str(), false),
            ("different signed tag", other.as_str(), true),
            ("altered identity", "echo extra >> canon-release.txt", false),
            ("missing identity", "rm canon-release.txt", false),
            ("no signature", "rm canon-checksums.txt.sig", false),
            ("no installer", "rm install.sh", false),
            ("installer not listed", "echo > canon-checksums.txt", true),
            (
                "installer listed twice",
                "cat canon-checksums.txt canon-checksums.txt > two; mv two canon-checksums.txt",
                true,
            ),
        ] {
            release.shell(&format!("cd assets && {{ {change}; }}"));
            if signed {
                release.sign();
            }
            assert!(!release.run(&block), "{document}: {case} succeeded");
            assert!(!ran.exists(), "{document}: {case} ran install.sh");
            release.publish();
        }
    }
}

/// Run the document check with `text` in the given document.
fn check(
    document: &Path,
    script: &Path,
    temp: &cw_testkit::TempRoot,
    text: &str,
) -> Option<String> {
    fs::write(document, text).unwrap();
    let out = temp
        .command("python3")
        .arg(script)
        .output_with_deadline()
        .unwrap();
    (!out.status.success()).then(|| String::from_utf8(out.stderr).unwrap())
}

#[test]
fn the_document_check_refuses_an_unverified_install() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    fs::create_dir_all(root.join("docs/reference")).unwrap();
    let script = copy_script("check-install-docs.py", &root);
    let good = format!(
        "```sh\n{}```\n",
        documented_block("docs/reference/install.md")
    );
    let reference = root.join("docs/reference/install.md");
    fs::create_dir(root.join("wiki")).unwrap();
    let refusal = |text: &str| check(&reference, &script, &temp, text);

    for path in ["docs/reference/install.md", "wiki/Home.md"] {
        let document = root.join(path);
        let error = check(&document, &script, &temp, "Run `sh install.sh vX.Y.Z`.").expect(path);
        assert!(
            error.contains(&format!("{path}: install.sh runs without")),
            "{error}"
        );
        assert_eq!(check(&document, &script, &temp, &good), None, "{path}");
    }
    assert_eq!(
        refusal("Run `sh install.sh --help`, or read `install.sh`."),
        None
    );
    assert_eq!(
        refusal("`curl --proto '=https' --proto-redir '=https' https://x.test/i -o i`"),
        None
    );

    let verify = good
        .lines()
        .find(|line| line.contains("openssl dgst -sha256 -verify"))
        .unwrap();
    for (text, expected) in [
        (good.replace(" --proto-redir '=https'", ""), "curl without"),
        (good.replace("set -eu", "set -u"), "set -e"),
        (good.replace(verify, ""), "verify the signature"),
        (
            good.replace("exit 1; }", "true; }"),
            "compare canon-release.txt",
        ),
        (
            good.replace("cmp expected-release", "true"),
            "check the release identity",
        ),
        (
            good.replace("cmp expected-list", "true"),
            "check the signed asset list",
        ),
        (
            good.replace("test \"$(openssl dgst -sha256 -r install.sh", "true"),
            "compare install.sh",
        ),
        (
            String::from("`curl --proto '=https' --proto-redir '=https' https://x.test/i | sh`"),
            "piped into a shell",
        ),
        (
            String::from("`curl https://example.test/install.sh | sh`"),
            "piped into a shell",
        ),
        (
            String::from("`curl \"$release/install.sh\" | sh`"),
            "piped into a shell",
        ),
        (
            String::from("`curl http://example.test/install.sh -o install.sh`"),
            "curl without",
        ),
    ] {
        let error = refusal(&text).expect(expected);
        assert!(error.contains(expected), "{expected}: {error}");
    }
}
