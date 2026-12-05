//! Each MCP tool against its command (STD-01 R6, R10, R19): for the same
//! inputs, a tool returns the payload `--json` prints and fails with the
//! code the command line reports.
//!
//! A case runs on twin fixtures, built the same way: the tool on one, the
//! command line on the other, so neither sees the other's writes. Git
//! commits are made at a fixed time by a fixed author, so the twins' commits
//! are the same. Before comparing, each twin's directory is replaced with
//! one placeholder and each time with one instant.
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

/// When every fixture commit is made.
const COMMITTED: &str = "2026-11-01T12:00:00Z";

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
    tool_answer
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

/// `text` with every RFC 3339 UTC time, to the second, as one instant.
fn fixed_times(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("20") {
        let candidate = rest.get(at..at + 20).unwrap_or_default();
        let bytes = candidate.as_bytes();
        let time = bytes.len() == 20
            && bytes[4] == b'-'
            && bytes[10] == b'T'
            && bytes[19] == b'Z'
            && candidate.chars().enumerate().all(|(index, char)| {
                [4, 7, 10, 13, 16, 19].contains(&index) || char.is_ascii_digit()
            });
        out.push_str(&rest[..at]);
        if time {
            out.push_str("2026-01-01T00:00:00Z");
            rest = &rest[at + 20..];
        } else {
            out.push_str("20");
            rest = &rest[at + 2..];
        }
    }
    out.push_str(rest);
    out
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

/// [`parity`], requiring a payload.
fn answers(
    tool: &str,
    setup: impl Fn(&Fixture) -> Ready,
    args: impl Fn(&Ready) -> (Value, Vec<String>),
) -> Value {
    payload(&parity(tool, setup, args))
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

#[test]
fn init_lint_and_migrate_answer_as_their_commands() {
    let init = answers(
        "init",
        |fx| Ready::at(fx.elsewhere("new")),
        |ready| {
            (
                json!({"name": "my-rules", "dir": ready.dir()}),
                words(&["init", "my-rules", ready.dir()]),
            )
        },
    );
    assert!(init["files"].is_array());
    answers(
        "lint",
        |fx| Ready::at(canon(fx)),
        |ready| (json!({"dir": ready.dir()}), words(&["lint", ready.dir()])),
    );
    answers(
        "migrate",
        |fx| Ready::at(fx.legacy("legacy")),
        |ready| {
            (
                json!({"name": "example", "dir": ready.dir()}),
                words(&["migrate", "example", ready.dir()]),
            )
        },
    );
}

#[test]
fn the_canon_tools_answer_as_their_commands() {
    answers(
        "status",
        |fx| Ready::at(canon(fx)),
        |ready| (json!({"dir": ready.dir()}), words(&["status", ready.dir()])),
    );
    answers(
        "foresight",
        |fx| Ready::at(canon(fx)),
        |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["foresight", ready.dir()]),
            )
        },
    );
    answers("amend", with_change, |ready| {
        (
            json!({"change": change(), "dir": ready.dir()}),
            words(&["amend", "--input", ready.other(), ready.dir()]),
        )
    });
}

#[test]
fn the_upkeep_tools_answer_as_their_commands() {
    answers(
        "upkeep",
        |fx| Ready::at(canon(fx)),
        |ready| (json!({"dir": ready.dir()}), words(&["upkeep", ready.dir()])),
    );
    answers(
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
    );
    answers(
        "upkeep_close",
        |fx| Ready::at(canon(fx)),
        |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["upkeep", "close", ready.dir()]),
            )
        },
    );
}

#[test]
fn the_adopter_tools_answer_as_their_commands() {
    answers("adopt", adopter, |ready| {
        (
            json!({"ids": ["STD-02"], "dir": ready.dir()}),
            words(&["adopt", "STD-02", "--dir", ready.dir()]),
        )
    });
    answers("fetch", adopter, |ready| {
        (
            json!({"dir": ready.dir()}),
            words(&["fetch", "--dir", ready.dir()]),
        )
    });
    answers("sync", adopter, |ready| {
        (
            json!({"canon": ready.other(), "dir": ready.dir()}),
            words(&["sync", "--canon", ready.other(), "--dir", ready.dir()]),
        )
    });
    answers("check", synced, |ready| {
        (
            json!({"canon": ready.other(), "dir": ready.dir()}),
            words(&["check", "--canon", ready.other(), "--dir", ready.dir()]),
        )
    });
    answers("resolve", synced, |ready| {
        (
            json!({"standard": "STD-01", "dir": ready.dir()}),
            words(&["resolve", "--standard", "STD-01", "--dir", ready.dir()]),
        )
    });
}

#[test]
fn the_inbox_tools_answer_as_their_commands() {
    answers(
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
    );
    answers("inbox_list", filed, |ready| {
        (
            json!({"dir": ready.dir()}),
            words(&["inbox", "list", ready.dir()]),
        )
    });
    answers("inbox_show", filed, |_| {
        (json!({"id": "1"}), words(&["inbox", "show", "1"]))
    });
    answers("inbox_draft", filed, |ready| {
        (
            json!({"id": "1", "change": change()}),
            words(&["inbox", "draft", "1", "--input", ready.other()]),
        )
    });
    answers("inbox_resolve", drafted, |_| {
        (
            json!({"id": "1", "applied": "STD-01@2"}),
            words(&["inbox", "resolve", "1", "--applied", "STD-01@2"]),
        )
    });
    let imported = answers(
        "inbox_import",
        |fx| {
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
        },
        |ready| {
            (
                json!({"from": "scribe", "dir": ready.dir()}),
                words(&["inbox", "import", "--from", "scribe", ready.dir()]),
            )
        },
    );
    assert_eq!(imported["filed"].as_array().unwrap().len(), 1);
}

// The health tool arrives with its command: its parity case goes here.

#[test]
fn each_tool_refuses_with_its_commands_code() {
    // STD-01 R19: one refusal per tool, on a directory with no canon and no
    // declaration, or an id that names no item.
    let cases: [(&str, Args); 20] = [
        ("init", |ready| {
            (
                json!({"name": "Bad Name", "dir": ready.dir()}),
                words(&["init", "Bad Name", ready.dir()]),
            )
        }),
        ("lint", |ready| {
            (json!({"dir": ready.dir()}), words(&["lint", ready.dir()]))
        }),
        ("migrate", |ready| {
            (
                json!({"name": "example", "dir": ready.dir()}),
                words(&["migrate", "example", ready.dir()]),
            )
        }),
        ("status", |ready| {
            (json!({"dir": ready.dir()}), words(&["status", ready.dir()]))
        }),
        ("upkeep", |ready| {
            (json!({"dir": ready.dir()}), words(&["upkeep", ready.dir()]))
        }),
        ("upkeep_keep", |ready| {
            (
                json!({"rule": "STD-01 §R1", "reason": "r", "dir": ready.dir()}),
                words(&["upkeep", "keep", "STD-01 §R1", "--reason", "r", ready.dir()]),
            )
        }),
        ("upkeep_close", |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["upkeep", "close", ready.dir()]),
            )
        }),
        ("adopt", |ready| {
            (
                json!({"ids": ["STD-01"], "dir": ready.dir()}),
                words(&["adopt", "STD-01", "--dir", ready.dir()]),
            )
        }),
        ("amend", |ready| {
            (
                json!({"change": change(), "dir": ready.dir()}),
                words(&["amend", "--input", ready.other(), ready.dir()]),
            )
        }),
        ("fetch", |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["fetch", "--dir", ready.dir()]),
            )
        }),
        ("sync", |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["sync", "--dir", ready.dir()]),
            )
        }),
        ("foresight", |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["foresight", ready.dir()]),
            )
        }),
        ("check", |ready| {
            (
                json!({"dir": ready.dir()}),
                words(&["check", "--dir", ready.dir()]),
            )
        }),
        ("resolve", |ready| {
            (
                json!({"standard": "STD-01", "dir": ready.dir()}),
                words(&["resolve", "--standard", "STD-01", "--dir", ready.dir()]),
            )
        }),
        ("gap", |ready| {
            (
                json!({"rule": "new", "text": "t", "dir": ready.dir()}),
                words(&["gap", "--rule", "new", "--text", "t", ready.dir()]),
            )
        }),
        // With no canon named, a listing is every canon's items; a file
        // where the directory goes is refused.
        ("inbox_list", |ready| {
            (
                json!({"dir": ready.other()}),
                words(&["inbox", "list", ready.other()]),
            )
        }),
        ("inbox_show", |_| {
            (json!({"id": "9"}), words(&["inbox", "show", "9"]))
        }),
        ("inbox_draft", |ready| {
            (
                json!({"id": "9", "change": change()}),
                words(&["inbox", "draft", "9", "--input", ready.other()]),
            )
        }),
        ("inbox_resolve", |_| {
            (
                json!({"id": "9", "rejected": "no"}),
                words(&["inbox", "resolve", "9", "--rejected", "no"]),
            )
        }),
        ("inbox_import", |ready| {
            (
                json!({"from": "scribe", "dir": ready.dir()}),
                words(&["inbox", "import", "--from", "scribe", ready.dir()]),
            )
        }),
    ];
    for (tool, args) in cases {
        let answer = parity(tool, nothing, args);
        assert!(matches!(answer, Answer::Refused(_)), "{tool}: {answer:?}");
    }

    // Every tool the server lists has its case here, and none is extra.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let listed: BTreeSet<String> = session
        .tools()
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    session.close();
    let covered: BTreeSet<String> = cases.iter().map(|(tool, _)| (*tool).to_owned()).collect();
    assert_eq!(listed, covered);
}
