//! Each MCP tool against its command (STD-01 R6, R10, R19): for the same
//! inputs, a tool returns the payload `--json` prints and fails with the
//! code the command line reports.
//!
//! A case runs on twin fixtures, built the same way: the tool on one, the
//! command line on the other, so neither sees the other's writes. Git
//! commits are made at a fixed time by a fixed author, so the twins' commits
//! are the same. Each answer is compared, then each twin's effects: its
//! files, its inbox rows and its audit lines, whose surface and actor are
//! the one expected difference. Before comparing, each twin's directory is
//! replaced with one placeholder, a commit's time with `<committed>` and
//! every other time with `<now>`. A tool `tools/list` gives without a
//! success case and a refusal case fails the tests.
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
    reason = "a test writes fixture files and runs git and the built binary"
)]

mod support;

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use support::mcp::Session;
use support::{CommandDeadline as _, Fixture};

/// The commands that are not tools, each recorded in 4_decisions, "The MCP
/// surface": `setup` writes what the client's own harness loads, so a tool
/// would let an agent choose its own configuration (STD-05), and
/// `completions` prints a script for the owner's shell, which no client runs.
const NOT_TOOLS: [&str; 2] = ["setup", "completions"];

/// When every fixture commit is made.
const COMMITTED: &str = "2026-11-01T12:00:00Z";

/// One success case per tool: its twin and its inputs.
const ANSWERS: [(&str, Setup, Args); 24] = [
    (
        "init",
        |fx| Ready::at(fx.elsewhere("new")),
        |ready| {
            (
                json!({"name": "my-rules", "dir": ready.dir()}),
                words(&["init", "my-rules", ready.dir()]),
            )
        },
    ),
    (
        "lint",
        |fx| Ready::at(canon(fx)),
        |ready| (json!({"dir": ready.dir()}), words(&["lint", ready.dir()])),
    ),
    (
        "status",
        |fx| Ready::at(canon(fx)),
        |ready| (json!({"dir": ready.dir()}), words(&["status", ready.dir()])),
    ),
    (
        "upkeep",
        |fx| Ready::at(canon(fx)),
        |ready| (json!({"dir": ready.dir()}), words(&["upkeep", ready.dir()])),
    ),
    (
        "upkeep_keep",
        |fx| Ready::at(canon(fx)),
        |ready| {
            (
                json!({"rule": "STD-01 §R1", "reason": "still argued", "dir": ready.dir()}),
                words(&[
                    "upkeep",
                    "keep",
                    "STD-01 §R1",
                    "--reason",
                    "still argued",
                    ready.dir(),
                ]),
            )
        },
    ),
    (
        "upkeep_close",
        |fx| Ready::at(canon(fx)),
        |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["upkeep", "close", ready.dir()]),
            )
        },
    ),
    (
        "health",
        |fx| Ready::at(canon(fx)),
        |ready| (json!({"dir": ready.dir()}), words(&["health", ready.dir()])),
    ),
    ("adopt", adopting, |ready| {
        (
            json!({"ids": ["STD-01"], "dir": ready.dir()}),
            words(&["adopt", "STD-01", "--dir", ready.dir()]),
        )
    }),
    ("adopt", fetched, |ready| {
        (
            json!({"list": true, "dir": ready.dir()}),
            words(&["adopt", "--list", "--dir", ready.dir()]),
        )
    }),
    ("amend", with_change, |ready| {
        (
            json!({"change": change(), "dir": ready.dir()}),
            words(&["amend", "--input", ready.other(), ready.dir()]),
        )
    }),
    ("fetch", adopter, |ready| {
        (
            json!({"dir": ready.dir()}),
            words(&["fetch", "--dir", ready.dir()]),
        )
    }),
    ("sync", adopter, |ready| {
        (
            json!({"canon": ready.other(), "dir": ready.dir()}),
            words(&["sync", "--canon", ready.other(), "--dir", ready.dir()]),
        )
    }),
    (
        "foresight",
        |fx| Ready::at(canon(fx)),
        |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["foresight", ready.dir()]),
            )
        },
    ),
    ("check", synced, |ready| {
        (
            json!({"canon": ready.other(), "dir": ready.dir()}),
            words(&["check", "--canon", ready.other(), "--dir", ready.dir()]),
        )
    }),
    ("baseline", baselined, |ready| {
        (
            json!({"dir": ready.dir()}),
            words(&["baseline", "--dir", ready.dir()]),
        )
    }),
    ("resolve", synced, |ready| {
        (
            json!({"standard": "STD-01", "as_of": "2024-02-29", "dir": ready.dir()}),
            words(&[
                "resolve",
                "--standard",
                "STD-01",
                "--as-of",
                "2024-02-29",
                "--dir",
                ready.dir(),
            ]),
        )
    }),
    ("certify", certifiable, |ready| {
        (
            json!({
                "paths": ["src/a.rs"], "standard": "STD-01", "by": "a-reader",
                "open": ["R2"], "dir": ready.dir()
            }),
            words(&[
                "certify",
                "--standard",
                "STD-01",
                "--by",
                "a-reader",
                "--open",
                "R2",
                "--dir",
                ready.dir(),
                "src/a.rs",
            ]),
        )
    }),
    ("due", certifiable, |ready| {
        (
            json!({
                "standard": ["STD-01"], "limit": 2, "lines": 100,
                "skip": ["docs/**"], "dir": ready.dir()
            }),
            words(&[
                "due",
                "--standard",
                "STD-01",
                "--limit",
                "2",
                "--lines",
                "100",
                "--skip",
                "docs/**",
                "--dir",
                ready.dir(),
            ]),
        )
    }),
    (
        "gap",
        |fx| Ready::at(canon(fx)),
        |ready| {
            (
                json!({"rule": "new", "text": "no rule says", "dir": ready.dir()}),
                words(&[
                    "gap",
                    "--rule",
                    "new",
                    "--text",
                    "no rule says",
                    ready.dir(),
                ]),
            )
        },
    ),
    ("inbox_list", filed, |ready| {
        (
            json!({"dir": ready.dir()}),
            words(&["inbox", "list", ready.dir()]),
        )
    }),
    ("inbox_show", filed, |_| {
        (json!({"id": "1"}), words(&["inbox", "show", "1"]))
    }),
    ("inbox_draft", filed, |ready| {
        (
            json!({"id": "1", "change": change()}),
            words(&["inbox", "draft", "1", "--input", ready.other()]),
        )
    }),
    ("inbox_resolve", drafted, |_| {
        (
            json!({"id": "1", "applied": "STD-01@2"}),
            words(&["inbox", "resolve", "1", "--applied", "STD-01@2"]),
        )
    }),
    ("inbox_import", scribed, |ready| {
        (
            json!({"from": "scribe", "dir": ready.dir()}),
            words(&["inbox", "import", "--from", "scribe", ready.dir()]),
        )
    }),
];

/// One refusal per tool: its twin, its inputs and the code it must give,
/// each from the command's own logic, not from parsing its input.
const REFUSALS: [(&str, Setup, Args, &str); 23] = [
    (
        "init",
        nothing,
        |ready| {
            (
                json!({"name": "Bad Name", "dir": ready.dir()}),
                words(&["init", "Bad Name", ready.dir()]),
            )
        },
        "config_invalid",
    ),
    (
        "lint",
        nothing,
        |ready| (json!({"dir": ready.dir()}), words(&["lint", ready.dir()])),
        "canon_not_found",
    ),
    (
        "status",
        nothing,
        |ready| (json!({"dir": ready.dir()}), words(&["status", ready.dir()])),
        "git_failed",
    ),
    (
        "upkeep",
        nothing,
        |ready| (json!({"dir": ready.dir()}), words(&["upkeep", ready.dir()])),
        "git_failed",
    ),
    (
        "upkeep_keep",
        nothing,
        |ready| {
            (
                json!({"rule": "STD-01 §R1", "reason": "r", "dir": ready.dir()}),
                words(&["upkeep", "keep", "STD-01 §R1", "--reason", "r", ready.dir()]),
            )
        },
        "canon_not_found",
    ),
    (
        "upkeep_close",
        nothing,
        |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["upkeep", "close", ready.dir()]),
            )
        },
        "canon_not_found",
    ),
    (
        "health",
        nothing,
        |ready| (json!({"dir": ready.dir()}), words(&["health", ready.dir()])),
        "git_failed",
    ),
    (
        "adopt",
        nothing,
        |ready| {
            (
                json!({"ids": ["STD-01"], "dir": ready.dir()}),
                words(&["adopt", "STD-01", "--dir", ready.dir()]),
            )
        },
        "adopt_not_declared",
    ),
    (
        "amend",
        nothing,
        |ready| {
            (
                json!({"change": change(), "dir": ready.dir()}),
                words(&["amend", "--input", ready.other(), ready.dir()]),
            )
        },
        "canon_not_found",
    ),
    (
        "fetch",
        nothing,
        |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["fetch", "--dir", ready.dir()]),
            )
        },
        "adopt_not_declared",
    ),
    (
        "sync",
        nothing,
        |ready| {
            (
                json!({"canon": ready.dir(), "dir": ready.dir()}),
                words(&["sync", "--canon", ready.dir(), "--dir", ready.dir()]),
            )
        },
        "adopt_not_declared",
    ),
    (
        "foresight",
        nothing,
        |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["foresight", ready.dir()]),
            )
        },
        "canon_not_found",
    ),
    (
        "check",
        nothing,
        |ready| {
            (
                json!({"canon": ready.dir(), "dir": ready.dir()}),
                words(&["check", "--canon", ready.dir(), "--dir", ready.dir()]),
            )
        },
        "adopt_not_declared",
    ),
    // The fixture records no deviation on STD-01 §R1.
    (
        "baseline",
        synced,
        |ready| {
            (
                json!({"admit": "STD-01 §R1", "dir": ready.dir()}),
                words(&["baseline", "--admit", "STD-01 §R1", "--dir", ready.dir()]),
            )
        },
        "deviation_missing",
    ),
    (
        "resolve",
        synced,
        |ready| {
            (
                json!({"standard": "STD-01", "as_of": "2025-02-29", "dir": ready.dir()}),
                words(&[
                    "resolve",
                    "--standard",
                    "STD-01",
                    "--as-of",
                    "2025-02-29",
                    "--dir",
                    ready.dir(),
                ]),
            )
        },
        "as_of_invalid",
    ),
    // AGENTS.md is tracked, and STD-01 binds only src/**.
    (
        "certify",
        certifiable,
        |ready| {
            (
                json!({
                    "paths": ["AGENTS.md"], "standard": "STD-01", "by": "a-reader",
                    "dir": ready.dir()
                }),
                words(&[
                    "certify",
                    "--standard",
                    "STD-01",
                    "--by",
                    "a-reader",
                    "--dir",
                    ready.dir(),
                    "AGENTS.md",
                ]),
            )
        },
        "path_not_bound",
    ),
    // The fixture adopts STD-01 alone.
    (
        "due",
        certifiable,
        |ready| {
            (
                json!({"standard": ["STD-07"], "dir": ready.dir()}),
                words(&["due", "--standard", "STD-07", "--dir", ready.dir()]),
            )
        },
        "standard_not_adopted",
    ),
    (
        "gap",
        nothing,
        |ready| {
            (
                json!({"rule": "new", "text": "t", "dir": ready.dir()}),
                words(&["gap", "--rule", "new", "--text", "t", ready.dir()]),
            )
        },
        "canon_unknown",
    ),
    // With no canon named, a listing is every canon's items; a file where
    // the directory goes is refused.
    (
        "inbox_list",
        nothing,
        |ready| {
            (
                json!({"dir": ready.other()}),
                words(&["inbox", "list", ready.other()]),
            )
        },
        "path_not_regular",
    ),
    (
        "inbox_show",
        nothing,
        |_| (json!({"id": "9"}), words(&["inbox", "show", "9"])),
        "item_not_found",
    ),
    (
        "inbox_draft",
        nothing,
        |ready| {
            (
                json!({"id": "9", "change": change()}),
                words(&["inbox", "draft", "9", "--input", ready.other()]),
            )
        },
        "item_not_found",
    ),
    (
        "inbox_resolve",
        nothing,
        |_| {
            (
                json!({"id": "9", "rejected": "no"}),
                words(&["inbox", "resolve", "9", "--rejected", "no"]),
            )
        },
        "item_not_found",
    ),
    (
        "inbox_import",
        no_scribe,
        |ready| {
            (
                json!({"from": "scribe", "dir": ready.dir()}),
                words(&["inbox", "import", "--from", "scribe", ready.dir()]),
            )
        },
        "scribe_failed",
    ),
];

/// A twin's directories: the one a command is pointed at, and a second
/// one some need (the canon to sync from, a change's file), with the
/// `PATH` a tool and the command line run with when it is not the
/// fixture's.
struct Ready {
    dir: PathBuf,
    other: PathBuf,
    path: Option<OsString>,
}

impl Ready {
    fn at(dir: PathBuf) -> Self {
        let other = dir.clone();
        Self {
            dir,
            other,
            path: None,
        }
    }

    fn dir(&self) -> &str {
        self.dir.to_str().unwrap()
    }

    fn other(&self) -> &str {
        self.other.to_str().unwrap()
    }
}

/// A case's inputs for one twin: the tool's JSON and the command line's
/// words.
type Args = fn(&Ready) -> (Value, Vec<String>);

/// One command/tool parity success case.
type AnswerCase = (&'static str, Setup, Args);

/// One command/tool parity refusal case.
type RefusalCase = (&'static str, Setup, Args, &'static str);

/// How a case's twin is built.
type Setup = fn(&Fixture) -> Ready;

/// What a surface answered: the payload, or the code of its refusal.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Payload(String),
    Refused(String),
}

/// Run `tool` on one twin and the command line on the other, each built by
/// `setup`, and require the same answer. `args` gives the tool's JSON and
/// the command line's words for a twin. Returns the tool's answer.
fn parity(
    tool: &str,
    setup: impl Fn(&Fixture) -> Ready,
    args: impl Fn(&Ready) -> (Value, Vec<String>),
) -> Answer {
    let by_tool = Fixture::new();
    let ready = setup(&by_tool);
    let mut session = Session::like_the_binary(&by_tool, ready.path.as_ref());
    let reply = session.call(tool, &args(&ready).0);
    session.close();
    let tool_answer = if reply["isError"] == json!(false) {
        Answer::Payload(normal(&by_tool, &reply["structuredContent"]))
    } else {
        let code = reply["structuredContent"]["code"].as_str();
        Answer::Refused(code.unwrap_or_else(|| panic!("{tool}: {reply}")).to_owned())
    };

    let by_cli = Fixture::new();
    let ready = setup(&by_cli);
    let mut words = args(&ready).1;
    words.push(String::from("--json"));
    let mut cmd = by_cli.cmd(&words.iter().map(String::as_str).collect::<Vec<_>>());
    if let Some(path) = &ready.path {
        cmd.env("PATH", path);
    }
    let out = cmd.output_with_deadline().unwrap();
    let cli_answer = match serde_json::from_slice::<Value>(&out.stdout) {
        Ok(payload) => Answer::Payload(normal(&by_cli, &payload)),
        Err(_) => {
            let refusal: Value = serde_json::from_slice(&out.stderr)
                .unwrap_or_else(|_| panic!("{words:?}: {}", support::text(&out.stderr)));
            Answer::Refused(refusal["code"].as_str().unwrap().to_owned())
        }
    };
    assert_eq!(tool_answer, cli_answer, "{tool} against {words:?}");
    let (left, right) = (effects(&by_tool), effects(&by_cli));
    for key in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
        assert_eq!(left.get(key), right.get(key), "{tool}: the effect on {key}");
    }
    tool_answer
}

/// Run the success cases assigned to one bounded test group.
fn answer_cases(cases: &[AnswerCase]) -> std::collections::BTreeMap<String, Value> {
    let mut payloads = std::collections::BTreeMap::new();
    for (tool, setup, args) in cases {
        let answer = parity(tool, *setup, *args);
        payloads.insert((*tool).to_owned(), payload(&answer));
    }
    payloads
}

/// Run the refusal cases assigned to one bounded test group.
fn refusal_cases(cases: &[RefusalCase]) {
    let mut wrong = Vec::new();
    for (tool, setup, args, code) in cases {
        match parity(tool, *setup, *args) {
            Answer::Refused(got) if got == *code => {}
            Answer::Refused(got) => wrong.push(format!("{tool}: refused with {got}")),
            Answer::Payload(payload) => wrong.push(format!("{tool}: answered {payload}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What a twin holds after a call: each file under its directory, by its
/// path, as normalized text (or its size, when it is not text). A git
/// directory's internals and the inbox database are left out: a repository
/// is read as its head, status and refs, and the database
/// is read through `inbox list`, and the audit log's surface and actor,
/// the one difference a tool makes, are masked.
fn effects(fx: &Fixture) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let mut pending = vec![fx.base().to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name == ".git" {
                let repo = path.parent().unwrap();
                let key = repo.strip_prefix(fx.base()).unwrap().display().to_string();
                out.insert(format!("{key} <git>"), git_state(fx, repo));
                continue;
            }
            if name.starts_with("store.db") {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let mut key = path.strip_prefix(fx.base()).unwrap().display().to_string();
            // A lock is named by a hash of the path it guards.
            if let Some((stem, _)) = key.rsplit_once('-').filter(|_| key.ends_with(".lock")) {
                key = format!("{stem}-<hash>.lock");
            }
            let value = match std::fs::read_to_string(&path) {
                Ok(text) if name == "audit.jsonl" => text
                    .lines()
                    .map(|line| {
                        let mut line: Value = serde_json::from_str(line).unwrap();
                        line["surface"] = json!("<surface>");
                        line["self_reported_actor"] = json!("<actor>");
                        line["id"] = json!("<id>");
                        if !line["duration_ms"].is_null() {
                            line["duration_ms"] = json!("<ms>");
                        }
                        normal(fx, &line)
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                Ok(text) => normal(fx, &Value::String(text)),
                Err(_) => format!("{} bytes", std::fs::metadata(&path).unwrap().len()),
            };
            out.insert(key, value);
        }
    }
    let listed = fx
        .cmd(&[
            "inbox",
            "list",
            "--all",
            "--json",
            fx.base().to_str().unwrap(),
        ])
        .output_with_deadline()
        .unwrap();
    assert_eq!(
        listed.status.code(),
        Some(0),
        "inbox list: {}",
        support::text(&listed.stderr)
    );
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(listed["items"].is_array(), "{listed}");
    out.insert(String::from("<inbox>"), normal(fx, &listed));
    out
}

/// A repository's head, its working tree's status and its refs, each as
/// git prints it: the commits and refs a call made, which the walk skips
/// with `.git`.
fn git_state(fx: &Fixture, repo: &Path) -> String {
    let state = [
        &["rev-parse", "HEAD"][..],
        &["status", "--porcelain"],
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    ]
    .iter()
    .map(|args| {
        let out = fx
            .command("git")
            .arg("-C")
            .arg(repo)
            .args(*args)
            .output_with_deadline()
            .unwrap();
        format!(
            "{}: {}{}",
            args[0],
            support::text(&out.stdout),
            support::text(&out.stderr)
        )
    })
    .collect::<Vec<_>>()
    .join("\n");
    normal(fx, &Value::String(state))
}

/// `value` as text, with the fixture's directory as `<fixture>` (in either
/// spelling, through a link or not) and every time as one instant.
fn normal(fx: &Fixture, value: &Value) -> String {
    let mut text = value.to_string();
    let base = fx.base();
    let canonical = base.canonicalize().unwrap();
    for spelling in [canonical.as_path(), base] {
        text = text.replace(spelling.to_str().unwrap(), "<fixture>");
    }
    fixed_times(&text)
}

/// `text` with each RFC 3339 time (any fraction, `Z` or an offset) as
/// `<committed>` when it is [`COMMITTED`], the instant every fixture commit
/// is made, and as `<now>` otherwise. A field read from a commit must still
/// read `<committed>`, so the twins agreeing cannot hide one that drifted
/// to the clock.
fn fixed_times(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("20") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match time_len(rest) {
            Some((len, instant)) => {
                out.push_str(if instant == COMMITTED {
                    "<committed>"
                } else {
                    "<now>"
                });
                rest = &rest[len..];
            }
            None => {
                out.push_str("20");
                rest = &rest[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The length of the RFC 3339 time `text` starts with, and the time to the
/// second in UTC spelling when its offset is zero (else as written).
fn time_len(text: &str) -> Option<(usize, String)> {
    let bytes = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| {
        bytes
            .get(range)
            .is_some_and(|part| part.iter().all(u8::is_ascii_digit))
    };
    let shape = bytes.len() >= 19
        && digits(0..4)
        && bytes[4] == b'-'
        && digits(5..7)
        && bytes[7] == b'-'
        && digits(8..10)
        && bytes[10] == b'T'
        && digits(11..13)
        && bytes[13] == b':'
        && digits(14..16)
        && bytes[16] == b':'
        && digits(17..19);
    if !shape {
        return None;
    }
    let mut len = 19;
    if bytes.get(len) == Some(&b'.') {
        len += 1;
        while bytes.get(len).is_some_and(u8::is_ascii_digit) {
            len += 1;
        }
    }
    let second = &text[..19];
    match bytes.get(len) {
        Some(b'Z') => Some((len + 1, format!("{second}Z"))),
        Some(b'+' | b'-') if digits(len + 1..len + 3) && digits(len + 4..len + 6) => {
            let offset = &text[len..len + 6];
            let instant = if offset == "+00:00" {
                format!("{second}Z")
            } else {
                format!("{second}{offset}")
            };
            Some((len + 6, instant))
        }
        _ => None,
    }
}

/// Run git in `dir` as a fixed author at [`COMMITTED`], and require exit 0.
fn git(fx: &Fixture, dir: &Path, args: &[&str]) {
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_AUTHOR_DATE", COMMITTED)
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_DATE", COMMITTED)
        .output_with_deadline()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// The example canon, committed on `main`.
fn canon(fx: &Fixture) -> PathBuf {
    let dir = fx.canon("canon");
    git(fx, &dir, &["init", "-q", "-b", "main"]);
    git(fx, &dir, &["add", "-A"]);
    git(fx, &dir, &["commit", "-q", "-m", "canon v1"]);
    dir
}

/// An adopter declaring STD-01 from the canon at a URL the fixture's git
/// configuration points at the local canon, and the canon.
fn adopter(fx: &Fixture) -> Ready {
    let canon = canon(fx);
    let url = "https://example.invalid/canon";
    std::fs::write(
        fx.home().join(".gitconfig"),
        format!("[url \"{}\"]\n\tinsteadOf = {url}\n", canon.display()),
    )
    .unwrap();
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\ncanon = \"{url}\"\nstandards = [\"STD-01\"]\n"),
    )
    .unwrap();
    std::fs::write(dir.join("AGENTS.md"), "# Agents\n").unwrap();
    Ready {
        dir,
        other: canon,
        path: None,
    }
}

/// [`adopter`], with the canon's mirror in the data directory.
fn fetched(fx: &Fixture) -> Ready {
    let ready = adopter(fx);
    let out = fx
        .cmd(&["fetch", "--dir", ready.dir()])
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    ready
}

/// [`adopter`], declaring no standard yet.
fn adopting(fx: &Fixture) -> Ready {
    let ready = adopter(fx);
    let config = ready.dir.join("canon.toml");
    let declared = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, declared.replace("\"STD-01\"", "")).unwrap();
    ready
}

/// [`adopter`], synced from the local canon.
fn synced(fx: &Fixture) -> Ready {
    let ready = adopter(fx);
    let out = fx
        .cmd(&["sync", "--canon", ready.other(), "--dir", ready.dir()])
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    ready
}

/// [`synced`], with one finding in `src/a.rs` and a baseline that records
/// two there, which a baseline lowers.
fn baselined(fx: &Fixture) -> Ready {
    let ready = synced(fx);
    std::fs::create_dir_all(ready.dir.join("src")).unwrap();
    std::fs::write(ready.dir.join("src/a.rs"), "// TODO one\n").unwrap();
    std::fs::write(
        ready.dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\n",
    )
    .unwrap();
    ready
}

/// [`synced`], with `src/a.rs` beside it, all committed to a repository.
fn certifiable(fx: &Fixture) -> Ready {
    let ready = synced(fx);
    std::fs::create_dir_all(ready.dir.join("src")).unwrap();
    std::fs::write(ready.dir.join("src/a.rs"), "fn main() {}\n").unwrap();
    git(fx, &ready.dir, &["init", "-q", "-b", "main"]);
    git(fx, &ready.dir, &["add", "-A"]);
    git(fx, &ready.dir, &["commit", "-q", "-m", "adopt"]);
    ready
}

/// An editorial change to STD-01 §R2, as amend and inbox draft take it.
fn change() -> Value {
    json!({
        "op": "editorial", "standard": "STD-01", "expect_version": 1, "rule": "R2",
        "text": "A TODO SHOULD say, in one sentence, what is left.",
        "changelog": "R2 reworded."
    })
}

/// The canon, with [`change`] written to a file beside it as `other`.
fn with_change(fx: &Fixture) -> Ready {
    let dir = canon(fx);
    let other = fx.elsewhere("change.json");
    std::fs::write(&other, change().to_string()).unwrap();
    Ready {
        dir,
        other,
        path: None,
    }
}

/// The canon with one gap filed through the command line.
fn filed(fx: &Fixture) -> Ready {
    let ready = with_change(fx);
    let out = fx
        .cmd(&[
            "gap",
            "--rule",
            "new",
            "--text",
            "no rule says",
            ready.dir(),
        ])
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    ready
}

/// [`filed`], drafted with [`change`].
fn drafted(fx: &Fixture) -> Ready {
    let ready = filed(fx);
    let out = fx
        .cmd(&["inbox", "draft", "1", "--input", ready.other()])
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    ready
}

/// An empty directory: no canon, no declaration; [`change`] in a file
/// beside it as `other`.
fn nothing(fx: &Fixture) -> Ready {
    let dir = fx.elsewhere("nothing");
    std::fs::create_dir_all(&dir).unwrap();
    let other = fx.elsewhere("change.json");
    std::fs::write(&other, change().to_string()).unwrap();
    Ready {
        dir,
        other,
        path: None,
    }
}

/// Words as owned strings.
fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn payload(answer: &Answer) -> Value {
    match answer {
        Answer::Payload(text) => serde_json::from_str(text).unwrap(),
        Answer::Refused(code) => panic!("refused: {code}"),
    }
}

/// The names `tools/list` gives, in order.
fn listed() -> BTreeSet<String> {
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let tools = session.tools();
    session.close();
    tools
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The canon, with a fake scribe holding one owner's entry first on `PATH`.
fn scribed(fx: &Fixture) -> Ready {
    let mut ready = Ready::at(canon(fx));
    ready.path = Some(fx.fake_scribe(&json!({
        "entries": [{
            "id": "standard-1", "content": "Name the item a TODO is for.",
            "said": "#scribe standard", "quote": null, "project": "global",
            "cite": {"session": "s-1"}, "author": {"kind": "user"},
            "action": {"picked_up": false, "past_cancel_window": true}
        }],
        "truncated": false
    })));
    ready
}

/// The canon, with a `PATH` of one empty directory: no scribe, whatever
/// the host has installed.
fn no_scribe(fx: &Fixture) -> Ready {
    let mut ready = Ready::at(canon(fx));
    let empty = fx.elsewhere("empty-bin");
    std::fs::create_dir_all(&empty).unwrap();
    ready.path = Some(empty.into_os_string());
    ready
}

#[test]
fn each_tool_answers_group_1_of_4() {
    // STD-01 R6, R10: the payload `--json` prints, and the same files, inbox
    // rows and audit lines afterwards.
    let payloads = answer_cases(&ANSWERS[..6]);
    assert!(payloads["init"]["files"].is_array());
}

#[test]
fn each_tool_answers_group_2_of_4() {
    answer_cases(&ANSWERS[6..12]);
}

#[test]
fn each_tool_answers_group_3_of_4() {
    answer_cases(&ANSWERS[12..18]);
}

#[test]
fn each_tool_answers_group_4_of_4() {
    let payloads = answer_cases(&ANSWERS[18..24]);
    assert_eq!(
        payloads["inbox_import"]["filed"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn every_tool_has_an_answer_and_refusal_case() {
    let listed = listed();
    let covered: BTreeSet<String> = ANSWERS
        .iter()
        .map(|(tool, ..)| (*tool).to_owned())
        .collect();
    assert_eq!(listed, covered, "a success case per listed tool");
    let covered: BTreeSet<String> = REFUSALS
        .iter()
        .map(|(tool, ..)| (*tool).to_owned())
        .collect();
    assert_eq!(listed, covered, "a refusal case per listed tool");
    assert_eq!(
        ANSWERS.len(),
        24,
        "assign every success case to a test group"
    );
    assert_eq!(
        REFUSALS.len(),
        23,
        "assign every refusal case to a test group"
    );
}

#[test]
fn each_tool_refuses_group_1_of_4() {
    // STD-01 R19: the code the command line reports, from the command's own
    // logic, with the same effects.
    refusal_cases(&REFUSALS[..6]);
}

#[test]
fn each_tool_refuses_group_2_of_4() {
    refusal_cases(&REFUSALS[6..12]);
}

#[test]
fn each_tool_refuses_group_3_of_4() {
    refusal_cases(&REFUSALS[12..18]);
}

#[test]
fn each_tool_refuses_group_4_of_4() {
    refusal_cases(&REFUSALS[18..23]);
}

#[test]
fn every_command_but_the_recorded_exemptions_is_a_tool() {
    // Every leaf command is a tool, and `setup` is the one that is not: it
    // runs and is absent from tools/list.
    let commands: BTreeSet<String> = canon::every_command()
        .into_iter()
        .filter(|(path, cmd)| {
            path != "canon"
                && path != "canon mcp"
                && (cmd.get_subcommands().next().is_none()
                    || cmd.is_args_conflicts_with_subcommands_set())
        })
        .map(|(path, _)| path.trim_start_matches("canon ").replace(' ', "_"))
        .collect();
    let tools = listed();
    for exempt in NOT_TOOLS {
        assert!(commands.contains(exempt), "{exempt} is a command");
        assert!(!tools.contains(exempt), "{exempt} is no tool");
    }
    let expected: BTreeSet<String> = commands
        .into_iter()
        .filter(|name| !NOT_TOOLS.contains(&name.as_str()))
        .collect();
    assert_eq!(tools, expected);
}

#[test]
fn check_by_rule_matches_between_mcp_and_cli() {
    let answer = parity("check", synced, |ready| {
        (
            json!({"by_rule": true, "standard": ["STD-01"], "dir": ready.dir()}),
            words(&[
                "check",
                "--by-rule",
                "--standard",
                "STD-01",
                "--dir",
                ready.dir(),
            ]),
        )
    });
    assert!(payload(&answer)["rules"].is_array());
    // The fixture adopts STD-01 alone.
    let refused = parity("check", synced, |ready| {
        (
            json!({"by_rule": true, "standard": ["STD-07"], "dir": ready.dir()}),
            words(&[
                "check",
                "--by-rule",
                "--standard",
                "STD-07",
                "--dir",
                ready.dir(),
            ]),
        )
    });
    assert_eq!(refused, Answer::Refused("standard_not_adopted".to_owned()));
}
