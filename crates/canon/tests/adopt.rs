//! `canon adopt` through the built binary: it edits `[adopt] standards` in
//! `canon.toml` and nothing else, keeping every other byte; it starts the
//! table only with a canon URL; it refuses, writing nothing, a duplicate,
//! an undeclared or a malformed id; it looks added ids up in the canon's
//! mirror, which it fetches only when there is none, and refuses one the
//! canon does not offer; `--list` shows the ones it does and writes nothing
//! anywhere; a change is audited; and `canon lint` then validates the
//! declaration, beside a canon's own table too. A format 2 table is edited
//! the same way, a change that would give it a lint error is refused, a new
//! table takes the canon's format, and a refused vocabulary names the fetch
//! only when that run made it.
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
    reason = "a test writes canon.toml and config.toml and reads what the binary wrote"
)]

mod support;

use cw_testkit::Goldens;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{CommandDeadline as _, Fixture};

/// The canon [`DECLARED`] adopts from.
const URL: &str = "https://example.invalid/canon";

/// A declaration with comments, a canon table and a multi-line list.
const DECLARED: &str = "\
# This repository hosts a canon and adopts another.
[canon]
format = 1
name = \"team\"

[adopt]
canon = \"https://example.invalid/canon\" # the upstream canon
standards = [
  \"STD-01\", # cli
  \"STD-02\",
]

[adopt.gates]
\"STD-01 §R5\" = \"make cli-contract\"
";

/// A format 2 adopter that hosts a format 2 canon, with a deviation from
/// STD-01 and a decline of STD-09.
const DECLARED_TWO: &str = "\
[canon]
format = 2
name = \"team\" # its own table stays

# What it adopts.
[adopt]
format = 2
canon = \"https://example.invalid/canon\"
standards = [
  \"STD-01\", # cli
  \"STD-02\",
]

[[adopt.deviation]]
rule = \"STD-01@3 §R5\"
decision = \"docs/decisions.md#cli\"

# Not for us.
[[adopt.declined]]
standard = \"STD-09\"
version = 1
reason = \"a draft\"
decision = \"docs/decisions.md#draft\"
";

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// A working directory in the fixture holding `config` as `canon.toml`,
/// or no `canon.toml` when `None`.
fn repo(fx: &Fixture, name: &str, config: Option<&str>) -> PathBuf {
    let dir = fx.elsewhere(name);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(config) = config {
        std::fs::write(dir.join("canon.toml"), config).unwrap();
    }
    dir
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output_with_deadline().unwrap()
}

/// A canon committed at `name` that offers STD-01, STD-02, STD-05 and a
/// draft STD-09 and has retired STD-04 into STD-05, read wherever git would
/// reach each of `urls`.
fn canon(fx: &Fixture, name: &str, urls: &[&str]) -> PathBuf {
    let dir = fx.elsewhere(name);
    for (id, version, status) in [
        ("STD-01", 3, "active"),
        ("STD-02", 1, "active"),
        ("STD-05", 2, "active"),
        ("STD-09", 1, "draft"),
    ] {
        let at = dir.join(format!("standards/{id}-topic"));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(
            at.join(format!("{id}.md")),
            format!("---\ntitle: \"Topic {id}\"\nversion: {version}\nstatus: {status}\n---\n"),
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("canon.toml"),
        "[canon]\nformat = 1\nname = \"example\"\npath = \"standards\"\nretired = [{ id = \"STD-04\", into = \"STD-05\" }]\n",
    )
    .unwrap();
    fx.git(&dir, &["init", "-q", "-b", "main"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon v1"]);
    for url in urls {
        fx.serve(url, &dir);
    }
    dir
}

/// A format 2 canon committed at `name` and served at `url`.
fn canon_two(fx: &Fixture, name: &str, url: &str) -> PathBuf {
    canon_two_edited(fx, name, url, |_| {})
}

/// A format 2 canon committed at `name` and served at `url`, after `edit`
/// changes the copy of its fixture in the given directory.
fn canon_two_edited(fx: &Fixture, name: &str, url: &str, edit: impl FnOnce(&Path)) -> PathBuf {
    let source = fx.elsewhere(name);
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &source,
    );
    edit(&source);
    fx.git(&source, &["init", "-q", "-b", "main"]);
    fx.git(&source, &["add", "-A"]);
    fx.git(&source, &["commit", "-q", "-m", "canon"]);
    fx.serve(url, &source);
    source
}

/// The binary with `args`, run in `dir` with a `git` first on its PATH that
/// logs its arguments, runs `hook` and then the real one, and the log.
fn run_logged(fx: &Fixture, dir: &Path, args: &[&str], hook: &str) -> (Output, String) {
    let shim = fx.elsewhere("shim/git");
    let log = fx.elsewhere("git-calls");
    std::fs::write(&log, "").unwrap();
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap()
        .into_string()
        .unwrap();
    support::write_executable(
        &shim,
        format!(
            "#!/bin/sh\nPATH='{inherited}'\nprintf '%s\\n' \"$*\" >> '{}'\n{hook}\nexec git \"$@\"\n",
            log.display()
        ),
    );
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir).env(
        "PATH",
        format!("{}:{inherited}", shim.parent().unwrap().display()),
    );
    let out = cmd.output_with_deadline().unwrap();
    (out, std::fs::read_to_string(&log).unwrap())
}

/// The one JSON document in `bytes`.
fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).unwrap_or_else(|err| panic!("{err}: {}", text(bytes)))
}

/// How many mirrors the data directory holds.
fn mirrors(fx: &Fixture) -> usize {
    std::fs::read_dir(fx.root().join("canons")).map_or(0, Iterator::count)
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// `canon.toml` in `dir`.
fn config(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("canon.toml")).unwrap()
}

#[test]
fn adopt_edits_only_the_list_and_keeps_every_other_byte() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let dir = repo(&fx, "repo", Some(DECLARED));

    let out = run_in(&fx, &dir, &["adopt", "STD-05", "--json"]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    goldens().assert("output/adopt.json", &text(&out.stdout));
    assert_eq!(
        config(&dir),
        DECLARED.replace("  \"STD-02\",\n", "  \"STD-02\", \"STD-05\",\n")
    );
    let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    assert_eq!(entries.len(), 1, "adopt vendors nothing: {entries:?}");

    let removed = run_in(&fx, &dir, &["adopt", "--remove", "STD-01", "STD-05"]);

    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    assert_eq!(
        config(&dir),
        DECLARED.replace(
            "  \"STD-01\", # cli\n  \"STD-02\",\n",
            "   # cli\n  \"STD-02\" \n"
        )
    );
}

#[test]
fn a_format_two_record_changes_only_its_list_and_takes_no_new_lint_error() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let dir = repo(&fx, "repo", Some(DECLARED_TWO));

    let added = run_in(&fx, &dir, &["adopt", "STD-05"]);

    assert_eq!(added.status.code(), Some(0), "{}", text(&added.stderr));
    assert!(!text(&added.stderr).contains("warning:"));
    assert_eq!(
        config(&dir),
        DECLARED_TWO.replace("  \"STD-02\",\n", "  \"STD-02\", \"STD-05\",\n")
    );

    // A deviation that names a dropped standard is a lint warning.
    std::fs::write(dir.join("canon.toml"), DECLARED_TWO).unwrap();
    let removed = run_in(&fx, &dir, &["adopt", "--remove", "STD-01"]);

    let said = text(&removed.stderr);
    assert_eq!(removed.status.code(), Some(0), "{said}");
    assert!(
        said.contains("warning: not_adopted: canon.toml: [[adopt.deviation]] names STD-01"),
        "{said}"
    );
    assert_eq!(
        config(&dir),
        DECLARED_TWO.replace("  \"STD-01\", # cli\n", "   # cli\n")
    );

    // Adopting what the record declines is a lint error: nothing is written.
    let before = config(&dir);
    let refused = run_in(&fx, &dir, &["adopt", "STD-05", "STD-09", "--json"]);

    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stderr));
    let error = json(&refused.stderr);
    assert_eq!(error["code"], "declined_invalid", "{error}");
    assert_eq!(config(&dir), before);

    // An error the record already had does not block another change.
    let broken = DECLARED_TWO.replace("[\n  \"STD-01\"", "[\n  \"STD-09\", \"STD-01\"");
    std::fs::write(dir.join("canon.toml"), &broken).unwrap();
    let kept = run_in(&fx, &dir, &["adopt", "STD-05"]);

    assert_eq!(kept.status.code(), Some(0), "{}", text(&kept.stderr));
}

#[test]
fn a_new_table_takes_the_format_of_its_canon_and_passes_sync_check_and_lint() {
    let fx = Fixture::new();
    canon_two(&fx, "canon", URL);
    let dir = repo(&fx, "new", None);
    std::fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap();
    fx.git(&dir, &["init", "-q"]);

    let out = run_in(
        &fx,
        &dir,
        &["adopt", "STD-01", "STD-02", "--canon-url", URL],
    );

    let said = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{said}");
    assert!(
        said.contains("has no profile, so every part applies")
            && said.contains("for the profile key(s) rust;")
            && said.contains("[adopt] profile narrows what applies"),
        "{said}"
    );
    assert_eq!(
        config(&dir),
        format!("[adopt]\nformat = 2\ncanon = \"{URL}\"\nstandards = [\"STD-01\", \"STD-02\"]\n")
    );
    for args in [&["sync"][..], &["check"], &["lint"]] {
        let out = run_in(&fx, &dir, args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}{}",
            text(&out.stdout),
            text(&out.stderr)
        );
    }

    // A later change joins the table and says nothing of a profile.
    let later = run_in(&fx, &dir, &["adopt", "--remove", "STD-02"]);
    assert_eq!(later.status.code(), Some(0), "{}", text(&later.stderr));
    assert!(!text(&later.stderr).contains("profile"));
}

#[test]
fn a_new_format_two_table_is_written_when_the_repository_cannot_be_walked() {
    let fx = Fixture::new();
    canon_two(&fx, "canon", URL);
    let dir = repo(&fx, "unreadable", None);
    std::fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap();
    let blocked = dir.join("db");
    std::fs::create_dir(&blocked).unwrap();
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();

    let out = run_in(&fx, &dir, &["adopt", "STD-01", "--canon-url", URL]);
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o700)).unwrap();

    let said = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{said}");
    assert_eq!(
        config(&dir),
        format!("[adopt]\nformat = 2\ncanon = \"{URL}\"\nstandards = [\"STD-01\"]\n")
    );
    assert!(
        said.contains("has no profile, so every part applies")
            && said.contains("matching profile keys could not be determined (db:")
            && said.to_lowercase().contains("permission denied")
            && said.contains("[adopt] profile narrows what applies"),
        "{said}"
    );
    assert!(
        !said.contains("no profile key"),
        "should not claim that no key matches: {said}"
    );

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let odd = repo(&fx, "non-utf8", None);
        std::fs::write(odd.join(std::ffi::OsStr::from_bytes(b"bad-\xff")), "x\n").unwrap();

        let out = run_in(&fx, &odd, &["adopt", "STD-01", "--canon-url", URL]);

        let said = text(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{said}");
        assert_eq!(
            config(&odd),
            format!("[adopt]\nformat = 2\ncanon = \"{URL}\"\nstandards = [\"STD-01\"]\n")
        );
        assert!(
            said.contains(
                "matching profile keys could not be determined (.: holds a name that is not UTF-8)"
            ),
            "{said}"
        );
        assert!(
            !said.contains("no profile key"),
            "should not claim that no key matches: {said}"
        );
    }
}

#[test]
fn removing_standards_preserves_independent_comments() {
    let fx = Fixture::new();
    for (name, list, remove, expected) in [
        (
            "last",
            "[\n  # adoption policy\n  \"STD-01\",\n]",
            "STD-01",
            vec![],
        ),
        (
            "first",
            "[\n  \"STD-01\",\n  # adoption policy\n  \"STD-02\",\n]",
            "STD-01",
            vec!["STD-02"],
        ),
        (
            "second",
            "[\n  \"STD-01\",\n  # adoption policy\n  \"STD-02\"\n]",
            "STD-02",
            vec!["STD-01"],
        ),
    ] {
        let source = format!("[adopt]\ncanon = \"u\"\nstandards = {list}\n");
        let dir = repo(&fx, name, Some(&source));
        let out = run_in(&fx, &dir, &["adopt", "--remove", remove]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let result = config(&dir);
        assert!(result.contains("# adoption policy"), "{result}");
        let parsed = canon_core::format::config::parse(&result).unwrap();
        assert_eq!(parsed.adopt.unwrap().standards, expected);
    }
}

#[test]
fn adopt_starts_the_table_only_when_given_the_canon_url() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let canon_only = "[canon]\nformat = 1\nname = \"team\"\n";
    let dir = repo(&fx, "repo", Some(canon_only));
    let empty = repo(&fx, "empty", None);

    let refused = run_in(&fx, &dir, &["adopt", "STD-01", "--json"]);
    let started = run_in(
        &fx,
        &dir,
        &[
            "adopt",
            "STD-01",
            "--canon-url",
            "https://example.invalid/canon",
        ],
    );
    let created = run_in(
        &fx,
        &empty,
        &[
            "adopt",
            "STD-01",
            "--canon-url",
            "https://example.invalid/canon",
        ],
    );

    let error: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "adopt_not_declared");
    assert_eq!(started.status.code(), Some(0), "{}", text(&started.stderr));
    assert_eq!(
        config(&dir),
        format!(
            "{canon_only}\n[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n"
        )
    );
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    assert!(text(&created.stderr).contains("created canon.toml"));
}

#[test]
fn adopt_starts_no_table_with_a_url_sync_would_refuse() {
    let fx = Fixture::new();
    canon(
        &fx,
        "canon",
        &[
            URL,
            "git@example.invalid:canon.git",
            "ssh://git@example.invalid/canon",
        ],
    );
    let adopt = |dir: &Path, url: &str| {
        let flag = format!("--canon-url={url}");
        run_in(&fx, dir, &["adopt", "STD-09", &flag, "--json"])
    };
    let invalid = ("canon_url_invalid", 2);
    for (index, (url, (code, exit))) in [
        ("https://user:canary@example.invalid/canon", invalid),
        ("https://canary@example.invalid/canon", invalid),
        ("git:canary@example.invalid:canon", invalid),
        ("ext::canary", invalid),
        ("-canary", invalid),
        // A pasted line break is refused earlier, as a declaration error.
        (
            "https://user:canary@example.invalid/canon\n",
            ("config_invalid", 1),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = repo(&fx, &format!("refused-{index}"), None);
        let out = adopt(&dir, url);
        assert_eq!(
            out.status.code(),
            Some(exit),
            "{url}: {}",
            text(&out.stderr)
        );
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{url}");
        assert!(!text(&out.stderr).contains("canary"), "{url} was printed");
        assert!(!dir.join("canon.toml").exists(), "{url} was written");
    }
    for (index, url) in [
        "git@example.invalid:canon.git",
        "ssh://git@example.invalid/canon",
        "../canon",
    ]
    .into_iter()
    .enumerate()
    {
        let dir = repo(&fx, &format!("accepted-{index}"), None);
        let out = adopt(&dir, url);
        assert_eq!(out.status.code(), Some(0), "{url}: {}", text(&out.stderr));
        assert!(config(&dir).contains(url), "{url}");
    }
    // A declared table keeps its own URL, so the flag's is not judged.
    let declared = repo(&fx, "declared", Some(DECLARED));
    let out = adopt(&declared, "ext::canary");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(!config(&declared).contains("canary"));
}

#[test]
fn no_command_prints_the_line_a_malformed_declaration_breaks_on() {
    let fx = Fixture::new();
    let url = "https://user:canary@example.invalid/canon";
    for (name, declared) in [
        (
            "unclosed",
            format!("[adopt]\ncanon = \"{url}\nstandards = []\n"),
        ),
        (
            "mistyped",
            format!("[adopt]\ncanon = [\"{url}\"]\nstandards = []\n"),
        ),
        (
            "misplaced",
            format!("[adopt]\nstandards = \"{url}\"\ncanon = \"x\"\n"),
        ),
    ] {
        let dir = repo(&fx, name, Some(&declared));
        fx.git(&dir, &["init", "-q"]);
        fx.git(&dir, &["config", "user.name", "test"]);
        fx.git(&dir, &["config", "user.email", "test@example.invalid"]);
        fx.git(&dir, &["add", "-A"]);
        fx.git(&dir, &["commit", "-q", "-m", "a declaration"]);
        for args in [
            &["lint", "."][..],
            &["adopt", "STD-09"],
            &["sync"],
            &["fetch"],
            &["check"],
            &["resolve"],
            &["due"],
            &["status", "."],
            &["gap", "--rule", "new", "--text", "x"],
            &["inbox", "list", "."],
        ] {
            for mode in [&["--json"][..], &[]] {
                let out = run_in(&fx, &dir, &[args, mode].concat());
                let shown = format!("{}{}", text(&out.stdout), text(&out.stderr));
                assert_ne!(out.status.code(), Some(0), "{name} {args:?}: {shown}");
                assert!(!shown.contains("canary"), "{name} {args:?}: {shown}");
                assert!(shown.contains("line 2, column"), "{name} {args:?}: {shown}");
            }
        }
    }
    // The host's own file, whose inbox command may hold a token.
    let dir = repo(&fx, "host", None);
    let host = fx.root().join("config.toml");
    std::fs::write(&host, "[inbox]\ncommand = \"canary\"\n").unwrap();
    std::fs::set_permissions(&host, std::fs::Permissions::from_mode(0o600)).unwrap();
    let out = run_in(&fx, &dir, &["inbox", "list", ".", "--json"]);
    let shown = text(&out.stderr);
    assert_ne!(out.status.code(), Some(0), "{shown}");
    assert!(!shown.contains("canary"), "{shown}");
    assert!(shown.contains("line 2, column"), "{shown}");
}

#[test]
fn adopt_refuses_a_duplicate_an_undeclared_or_a_malformed_id_writing_nothing() {
    let fx = Fixture::new();
    let dir = repo(&fx, "repo", Some(DECLARED));
    // A malformed id is a usage error (exit 2); the others are refusals.
    let cases: [(&[&str], &str, i32); 5] = [
        (&["STD-01"], "standard_duplicate", 1),
        (&["STD-07", "STD-07"], "standard_duplicate", 1),
        (&["--remove", "STD-07"], "standard_not_adopted", 1),
        (&["STD-7"], "standard_invalid", 2),
        (&["STD-05", "std-06"], "standard_invalid", 2),
    ];

    for (args, code, exit) in cases {
        let mut full = vec!["adopt", "--json"];
        full.extend_from_slice(args);
        let out = run_in(&fx, &dir, &full);

        assert_eq!(out.status.code(), Some(exit), "{args:?}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{args:?}");
        assert_eq!(config(&dir), DECLARED, "{args:?} wrote");
    }
    assert_eq!(mirrors(&fx), 0, "a refused change fetches nothing");
}

#[test]
fn one_adopt_in_a_new_repository_fetches_the_canon_and_later_ones_stay_offline() {
    let fx = Fixture::new();
    let source = canon(&fx, "canon", &[URL]);
    let dir = repo(&fx, "new", None);

    let first = run_in(&fx, &dir, &["adopt", "STD-01", "--canon-url", URL]);
    // The source is gone, and git's calls are logged: nothing asks for it.
    std::fs::rename(&source, fx.elsewhere("moved")).unwrap();
    let (second, calls) = run_logged(&fx, &dir, &["adopt", "STD-05", "--json"], "");
    let (listed, list_calls) = run_logged(&fx, &dir, &["adopt", "--list", "--json"], "");

    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let said = text(&first.stderr);
    assert!(said.contains(&format!("fetched the canon {URL}")), "{said}");
    assert_eq!(mirrors(&fx), 1);
    assert_eq!(second.status.code(), Some(0), "{}", text(&second.stderr));
    assert_eq!(json(&second.stdout)["checked"], true);
    assert!(json(&second.stdout)["fetched_from"].is_null());
    assert!(!text(&second.stderr).contains("fetched"));
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    for calls in [calls, list_calls] {
        assert!(!calls.is_empty(), "the canon was read through git");
        for word in ["clone", "fetch", "ls-remote", "pull", "remote"] {
            assert!(
                !calls.split_whitespace().any(|arg| arg == word),
                "{word}: {calls}"
            );
        }
    }
    assert!(config(&dir).contains("[\"STD-01\", \"STD-05\"]"));
}

#[test]
fn adopt_refuses_an_id_the_canon_does_not_offer_writing_nothing() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let declared = repo(&fx, "declared", Some(DECLARED));
    let new = repo(&fx, "new", None);

    let absent = run_in(
        &fx,
        &new,
        &["adopt", "STD-55", "--canon-url", URL, "--json"],
    );
    let unknown = run_in(&fx, &declared, &["adopt", "STD-05", "STD-55", "--json"]);
    let retired = run_in(&fx, &declared, &["adopt", "STD-04", "--json"]);

    for (out, code) in [
        (&absent, "standard_unknown"),
        (&unknown, "standard_unknown"),
        (&retired, "standard_retired"),
    ] {
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        assert_eq!(json(&out.stderr)["code"], code);
    }
    let first = text(&absent.stderr);
    assert!(
        first.contains(&format!("fetched the canon {URL}")),
        "{first}"
    );
    let said = text(&unknown.stderr);
    assert!(
        said.contains("STD-55") && said.contains("STD-01, STD-02, STD-05, STD-09"),
        "{said}"
    );
    assert!(said.contains("canon fetch"), "{said}");
    assert!(!said.contains("fetched the canon"), "{said}");
    assert!(text(&retired.stderr).contains("its successor is STD-05"));
    assert_eq!(config(&declared), DECLARED);
    assert!(!new.join("canon.toml").exists());
}

#[test]
fn a_refused_vocabulary_names_the_fetch_only_when_this_run_made_it() {
    const BROKEN: &str = "https://example.invalid/broken-canon";
    let fx = Fixture::new();
    canon_two_edited(&fx, "missing", URL, |dir| {
        std::fs::remove_file(dir.join("standards/vocabulary.toml")).unwrap();
    });
    canon_two_edited(&fx, "invalid", BROKEN, |dir| {
        std::fs::write(dir.join("standards/vocabulary.toml"), "[profile.rust\n").unwrap();
    });

    // This run makes the first fetch, then refuses the missing vocabulary.
    let first = repo(&fx, "first", None);
    let out = run_in(
        &fx,
        &first,
        &["adopt", "STD-01", "--canon-url", URL, "--json"],
    );
    let said = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert_eq!(json(&out.stderr)["code"], "canon_invalid", "{said}");
    assert!(said.contains("vocabulary.toml is missing"), "{said}");
    assert!(
        said.contains(&format!("this run fetched the canon {URL}")),
        "{said}"
    );
    assert!(!first.join("canon.toml").exists());

    // The mirror is there now, so the same refusal says nothing of a fetch.
    let second = repo(&fx, "second", None);
    let out = run_in(
        &fx,
        &second,
        &["adopt", "STD-01", "--canon-url", URL, "--json"],
    );
    let said = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert_eq!(json(&out.stderr)["code"], "canon_invalid", "{said}");
    assert!(said.contains("vocabulary.toml is missing"), "{said}");
    assert!(!said.contains("fetched"), "{said}");
    assert!(!second.join("canon.toml").exists());

    // An invalid vocabulary is refused the same way on the first fetch.
    let third = repo(&fx, "third", None);
    let out = run_in(
        &fx,
        &third,
        &["adopt", "STD-01", "--canon-url", BROKEN, "--json"],
    );
    let said = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert_eq!(json(&out.stderr)["code"], "canon_invalid", "{said}");
    assert!(
        said.contains(&format!("this run fetched the canon {BROKEN}")),
        "{said}"
    );
    assert!(!third.join("canon.toml").exists());
    assert_eq!(mirrors(&fx), 2);
}

#[test]
fn a_retired_id_of_a_format_two_canon_names_where_its_rules_went() {
    let fx = Fixture::new();
    let source = canon(&fx, "canon", &[URL]);
    std::fs::write(
        source.join("canon.toml"),
        "[canon]\nformat = 2\nname = \"example\"\npath = \"standards\"\nretired = [{ id = \"STD-04\", \
         rules = { R1 = [\"STD-05 §R1\"], R2 = [\"CP-1\"], R3 = [\"STD-05 §R2\"] } }]\n",
    )
    .unwrap();
    fx.git(&source, &["commit", "-qam", "format 2"]);
    let dir = repo(&fx, "repo", Some(DECLARED));

    let out = run_in(&fx, &dir, &["adopt", "STD-04", "--json"]);

    let error = json(&out.stderr);
    assert_eq!(error["code"], "standard_retired", "{error}");
    let said = error["error"].as_str().unwrap();
    assert!(said.contains("its successor is CP-1, STD-05"), "{said}");
    assert_eq!(config(&dir), DECLARED);
}

#[test]
fn a_failed_first_fetch_refuses_with_the_code_fetch_gives() {
    let fx = Fixture::new();
    fx.serve(URL, &fx.elsewhere("nowhere"));
    let dir = repo(&fx, "repo", Some(DECLARED));

    let fetched = run_in(&fx, &dir, &["fetch", "--json"]);
    let adopted = run_in(&fx, &dir, &["adopt", "STD-05", "--json"]);

    let code = json(&fetched.stderr)["code"].clone();
    assert_eq!(code, "git_failed");
    assert_eq!(adopted.status.code(), fetched.status.code());
    assert_eq!(json(&adopted.stderr)["code"], code);
    assert_eq!(config(&dir), DECLARED);
}

#[test]
fn list_shows_what_the_canon_offers_and_writes_nothing() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let declared = repo(&fx, "declared", Some(DECLARED));
    // A listing reads a format 2 record too.
    let second = "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\n\
                  standards = [\"STD-05\"]\n";
    let format_two = repo(&fx, "format-two", Some(second));
    let new = repo(&fx, "new", None);

    let listing = ["adopt", "--list", "--canon-url", URL, "--json"];
    let (before, calls) = run_logged(&fx, &new, &listing, "");
    let untouched = !fx.root().exists();
    let fetched = run_in(&fx, &new, &["fetch", "--canon-url", URL]);
    // From here on nothing may be written in the data directory.
    let audited = std::fs::read(fx.root().join("audit.jsonl")).unwrap();
    std::fs::set_permissions(fx.root(), std::fs::Permissions::from_mode(0o500)).unwrap();
    let first = run_in(&fx, &new, &listing);
    let table = run_in(&fx, &declared, &["adopt", "--list", "--format", "table"]);
    let two = run_in(&fx, &format_two, &["adopt", "--list", "--json"]);
    let undeclared = run_in(&fx, &new, &["adopt", "--list", "--json"]);
    std::fs::set_permissions(fx.root(), std::fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(before.status.code(), Some(1), "{}", text(&before.stderr));
    assert_eq!(json(&before.stderr)["code"], "canon_not_fetched");
    let error = json(&before.stderr);
    let said = error["error"].as_str().unwrap();
    assert!(
        said.ends_with(&format!("run canon fetch --canon-url '{URL}'")),
        "{said}"
    );
    let hostile = "https://example.invalid/$(id)';id";
    let quoted = run_in(
        &fx,
        &new,
        &["adopt", "--list", "--canon-url", hostile, "--json"],
    );
    let error = json(&quoted.stderr);
    let said = error["error"].as_str().unwrap();
    assert!(
        said.ends_with(r"--canon-url 'https://example.invalid/$(id)'\'';id'"),
        "{said}"
    );
    assert_eq!(calls, "", "a listing without a mirror runs no git");
    assert!(untouched, "a listing made the data directory");
    assert_eq!(fetched.status.code(), Some(0), "{}", text(&fetched.stderr));
    assert_eq!(
        std::fs::read(fx.root().join("audit.jsonl")).unwrap(),
        audited
    );
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    assert_eq!(text(&first.stderr), "");
    let commit = json(&first.stdout)["commit"].as_str().unwrap().to_owned();
    goldens().assert(
        "output/adopt-list.json",
        &text(&first.stdout).replace(&commit, "<commit>"),
    );
    assert_eq!(table.status.code(), Some(0), "{}", text(&table.stderr));
    goldens().assert("output/adopt-list.txt", &text(&table.stdout));
    assert_eq!(text(&table.stderr), "");
    let marked: Vec<_> = json(&two.stdout)["standards"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|standard| standard["declared"] == true)
        .map(|standard| standard["id"].clone())
        .collect();
    assert_eq!(marked, ["STD-05"]);
    assert_eq!(json(&undeclared.stderr)["code"], "adopt_not_declared");
    assert_eq!(std::fs::read_dir(&new).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&declared).unwrap().count(), 1);
    assert_eq!(config(&declared), DECLARED);
    assert_eq!(config(&format_two), second);
}

#[test]
fn fetch_takes_a_canon_url_only_where_no_canon_is_declared() {
    let fx = Fixture::new();
    let source = canon(&fx, "canon", &[URL]);
    let new = repo(&fx, "new", None);
    let declared = repo(&fx, "declared", Some(DECLARED));
    let broken = repo(&fx, "broken", Some("[adopt\n"));
    let other = "https://example.invalid/other";
    let fetch = |dir: &Path, url: &str| run_in(&fx, dir, &["fetch", "--canon-url", url, "--json"]);

    let refused = fetch(&broken, URL);
    let credentialed = fetch(&new, "https://user:secret@example.invalid/canon");
    let local = fetch(&new, "../canon");
    let none = mirrors(&fx);
    let cloned = fetch(&new, URL);
    fx.git(&source, &["commit", "-q", "--allow-empty", "-m", "later"]);
    let updated = fetch(&new, URL);
    let same = fetch(&declared, URL);
    let conflicting = fetch(&declared, other);
    let secret = fetch(&declared, "https://user:secret@example.invalid/other");

    assert_eq!(json(&refused.stderr)["code"], "config_invalid");
    assert_eq!(json(&credentialed.stderr)["code"], "canon_url_invalid");
    assert!(!text(&credentialed.stderr).contains("secret"));
    assert_eq!(json(&local.stderr)["code"], "canon_url_unsupported");
    assert_eq!(none, 0, "a refused fetch makes no mirror");
    assert_eq!(cloned.status.code(), Some(0), "{}", text(&cloned.stderr));
    assert_eq!(json(&cloned.stdout)["cloned"], true);
    assert_eq!(json(&updated.stdout)["cloned"], false);
    assert_ne!(
        json(&updated.stdout)["commit"],
        json(&cloned.stdout)["commit"]
    );
    assert_eq!(same.status.code(), Some(0), "{}", text(&same.stderr));
    assert_other_canon(&conflicting, URL, other);
    assert_eq!(json(&secret.stderr)["code"], "canon_url_invalid");
    assert!(!text(&secret.stderr).contains("secret"));
    assert_eq!(mirrors(&fx), 1, "no other canon was mirrored");
    assert_eq!(std::fs::read_dir(&new).unwrap().count(), 0);
}

/// Asserts that `out` refuses `given` beside a declaration of `declared`.
fn assert_other_canon(out: &std::process::Output, declared: &str, given: &str) {
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    let error = json(&out.stderr);
    assert_eq!(error["code"], "canon_url_conflict");
    let said = error["error"].as_str().unwrap();
    assert!(said.contains(declared) && said.contains(given), "{said}");
}

/// A listing of one repository, asked for from another that declares a
/// canon of its own: the command it names reads the repository it meant.
#[test]
fn the_fetch_command_a_listing_names_works_beside_another_declaration() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let new = repo(&fx, "it's new", None);
    let other = "https://example.invalid/other";
    let here = repo(&fx, "here", Some(&DECLARED.replace(URL, other)));
    let dir = new.to_str().unwrap();
    let list = |args: &[&str]| run_in(&fx, &here, &[&["adopt", "--list", "--json"], args].concat());
    let theirs = ["--canon-url", URL, "--dir", dir];

    assert_other_canon(&list(&["--canon-url", URL]), other, URL);
    let refused = list(&theirs);
    let error = json(&refused.stderr);
    assert_eq!(error["code"], "canon_not_fetched");
    let named = error["error"].as_str().unwrap();
    let named = named.split_once("; run canon ").unwrap().1;
    assert_eq!(
        named,
        format!(
            "fetch --canon-url '{URL}' --dir '{}'",
            dir.replace('\'', r"'\''")
        )
    );
    let fetched = run_in(&fx, &here, &["fetch", "--canon-url", URL, "--dir", dir]);
    assert_eq!(fetched.status.code(), Some(0), "{}", text(&fetched.stderr));
    let listed = list(&theirs);
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    assert_eq!(json(&listed.stdout)["url"], URL);
}

#[test]
fn a_canon_no_mirror_can_hold_is_adopted_from_unchecked_and_not_listed() {
    let fx = Fixture::new();
    let source = canon(&fx, "canon", &[]);
    let file = format!("file://{}", source.display());
    for (index, url) in ["../canon", "..", &file].into_iter().enumerate() {
        let dir = repo(&fx, &format!("repo-{index}"), None);

        let listed = run_in(
            &fx,
            &dir,
            &["adopt", "--list", "--canon-url", url, "--json"],
        );
        let (added, calls) = run_logged(
            &fx,
            &dir,
            &["adopt", "STD-55", "--canon-url", url, "--json"],
            "",
        );

        assert_eq!(listed.status.code(), Some(2), "{url}");
        assert_eq!(json(&listed.stderr)["code"], "canon_url_unsupported");
        assert_eq!(added.status.code(), Some(0), "{}", text(&added.stderr));
        assert_eq!(json(&added.stdout)["checked"], false);
        let said = text(&added.stderr);
        assert!(said.contains("STD-55 not checked"), "{said}");
        assert!(config(&dir).contains("STD-55"));
        // Its format is unknown, so the new table is format 1.
        assert!(!config(&dir).contains("format"), "{url}");
        assert_eq!(calls, "", "{url}");
    }
    assert_eq!(mirrors(&fx), 0);
}

#[test]
fn a_removal_reads_no_canon() {
    let fx = Fixture::new();
    let dir = repo(&fx, "repo", Some(DECLARED));

    let (out, calls) = run_logged(&fx, &dir, &["adopt", "--remove", "STD-02", "--json"], "");

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(calls, "");
    assert_eq!(mirrors(&fx), 0);
    assert_eq!(json(&out.stdout)["checked"], false);
    assert!(!text(&out.stderr).contains("not checked"));
}

#[test]
fn the_canon_is_read_without_the_repository_lock_and_for_the_url_then_declared() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let dir = repo(&fx, "repo", Some(DECLARED));
    // While git runs for the first adopt, a second one takes the lock and
    // writes: it is not refused, and its change is kept.
    let peer = format!(
        "'{}' --root '{}' adopt --remove STD-02 --dir '{}' >/dev/null 2>&1",
        support::BIN,
        fx.elsewhere("peer-data").display(),
        dir.display()
    );
    let (merged, _) = run_logged(&fx, &dir, &["adopt", "STD-05", "--json"], &peer);

    assert_eq!(merged.status.code(), Some(0), "{}", text(&merged.stderr));
    assert_eq!(
        json(&merged.stdout)["standards"],
        serde_json::json!(["STD-01", "STD-05"])
    );

    // An edit that moves the declaration to another canon is refused: the
    // id was looked up in the first one.
    let moved = "[adopt]\ncanon = \"https://example.invalid/other\"\nstandards = []\n";
    let swap = format!(
        "printf '%s' '{moved}' > '{}'",
        dir.join("canon.toml").display()
    );
    let (refused, _) = run_logged(&fx, &dir, &["adopt", "STD-09", "--json"], &swap);

    assert_eq!(json(&refused.stderr)["code"], "concurrent_edit");
    assert_eq!(config(&dir), moved);
}

#[test]
fn list_takes_no_ids_and_no_remove() {
    let fx = Fixture::new();
    let dir = repo(&fx, "repo", Some(DECLARED));
    for args in [
        &["adopt", "--list", "STD-05", "--json"][..],
        &["adopt", "--list", "--remove", "--json"],
        &["adopt", "--json"],
    ] {
        let out = run_in(&fx, &dir, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(json(&out.stderr)["code"], "usage_error", "{args:?}");
    }
}

#[test]
fn adopt_is_audited_in_the_data_directory() {
    let fx = Fixture::new();
    canon(&fx, "canon", &[URL]);
    let dir = repo(&fx, "repo", Some(DECLARED));

    let out = run_in(&fx, &dir, &["adopt", "STD-05"]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["command"], "adopt");
    assert_eq!(line["status"], "success");
    assert!(
        !audit.contains("STD-05"),
        "the audit line carries no argument"
    );
}

#[test]
fn lint_validates_the_declaration_alone_and_beside_a_canon() {
    let fx = Fixture::new();
    let adopter = repo(
        &fx,
        "adopter",
        Some("[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n"),
    );
    let broken = DECLARED
        .replace("\"STD-02\",", "\"STD-2\",")
        .replace("\"STD-01 §R5\"", "\"STD-01 R5\"");
    let both = repo(&fx, "both", Some(&broken));
    std::fs::create_dir_all(both.join("docs/standards")).unwrap();

    let clean = run_in(&fx, &adopter, &["lint", "--json"]);
    let failed = run_in(&fx, &both, &["lint", "--json"]);

    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean.stderr));
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed.stderr));
    let report: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    let problems: Vec<(String, String)> = report["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            (
                problem["standard"].as_str().unwrap().to_owned(),
                problem["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        problems,
        [
            ("adopt".to_owned(), "standard_invalid".to_owned()),
            ("adopt".to_owned(), "gate_invalid".to_owned()),
        ]
    );
}
