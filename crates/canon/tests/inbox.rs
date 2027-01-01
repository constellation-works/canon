//! The inbox through the built binary (design §7, §10, §15): `canon gap`
//! files each kind into one SQLite file with owner-only access, `canon
//! inbox` lists, shows, drafts and resolves, `canon amend --item` writes a
//! drafted change into the canon and leaves the item drafted, illegal
//! transitions are refused with stable codes, and `canon status` counts the
//! canon's unresolved items.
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
    reason = "a test builds a canon on disk, opens the data directory to others and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use support::{CommandDeadline as _, Fixture, text};

/// An editorial change of the fixture's STD-01 §R2.
const CHANGE: &str = concat!(
    r#"{"op":"editorial","standard":"STD-01","expect_version":1,"rule":"R2","#,
    r#""text":"A TODO SHOULD say, in one sentence, what is left.","#,
    r#""changelog":"reworded R2."}"#,
);

/// The warning a pickup leaves when neither noted nor queued, for the entry
/// `standard-1`: a later import retries it only while the entry is active and
/// not yet picked up.
const UNNOTED: &str = concat!(
    "scribe entry standard-1: pickup not noted or queued, ",
    "a later import retries it while the entry is active and not yet picked up:",
);

/// Sets one stored row's `filed` text. The store's own writes always hold
/// UTC, so no public command can file the times these tests need; the test
/// writes the row itself, through Python's SQLite module.
const SET_FILED: &str = r#"import sqlite3, sys
store, row, filed = sys.argv[1], int(sys.argv[2]), sys.argv[3]
con = sqlite3.connect(store)
with con:
    changed = con.execute("UPDATE inbox SET filed = ? WHERE id = ?", (filed, row)).rowcount
con.close()
sys.exit(0 if changed == 1 else f"no inbox row {row}")
"#;

/// Times whose UTC year RFC 3339 cannot carry as written: at 23:59 in UTC-1
/// on 9999-12-31 is year 10000 in UTC, and at 00:00 in UTC+1 on 0000-01-01
/// is year -1.
const OUT_OF_RANGE: [&str; 2] = ["9999-12-31T23:59:59-01:00", "0000-01-01T00:00:00+01:00"];

/// A command backend that files each item it is sent, except the one of
/// `scribe:standard-2`, whose answer the file `second-add` picks.
const REFUSING_BACKEND: &str = r#"#!/usr/bin/env python3
import json, os, sys
root = os.path.dirname(os.path.abspath(sys.argv[0]))
items = os.path.join(root, "items.json")
stored = json.load(open(items)) if os.path.exists(items) else []
request = json.load(sys.stdin)
if request["op"] == "list":
    print(json.dumps({"items": stored}))
    sys.exit(0)
item = request["item"]
mode = os.path.join(root, "second-add")
if item["source"] == "scribe:standard-2" and os.path.exists(mode):
    mode = open(mode).read()
    if mode == "refuse":
        print(json.dumps({"error": {"code": "too_long", "message": "title refused"}}))
    elif mode == "garble":
        print("not JSON")
    sys.exit(1 if mode == "exit" else 0)
item["id"] = str(len(stored) + 1)
with open(items, "w") as out:
    json.dump(stored + [item], out)
print(json.dumps({"item": item}))
"#;

/// The fixture's canon, committed, with the change written beside it.
fn canon(fx: &Fixture) -> PathBuf {
    let dir = fx.canon("example");
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-q", "-m", "canon"]);
    std::fs::write(fx.elsewhere("change.json"), CHANGE).unwrap();
    dir
}

/// Give a fixture the format 2 fields introduced on `[canon]`.
fn format_two(dir: &Path) {
    std::fs::write(
        dir.join("canon.toml"),
        "[canon]\nformat = 2\nname = \"example\"\npath = \"standards\"\n\n[canon.charter]\nstandard_min = 1\n",
    )
    .unwrap();
}

/// Run in `dir` with `--json`; the exit code and the JSON on stdout, or on
/// stderr for a refusal.
fn json(fx: &Fixture, dir: &PathBuf, args: &[&str]) -> (i32, Value) {
    let mut args = args.to_vec();
    args.push("--json");
    let out = fx.cmd(&args).current_dir(dir).output().unwrap();
    let code = out.status.code().unwrap();
    let stream = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    let value = serde_json::from_slice(stream)
        .unwrap_or_else(|_| panic!("{args:?}: {}", text(&out.stderr)));
    (code, value)
}

#[test]
fn each_kind_is_filed_listed_drafted_written_and_resolved() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let change = fx.elsewhere("change.json");
    let change = change.to_str().unwrap();
    let (code, gap) = json(
        &fx,
        &dir,
        &[
            "gap",
            "--rule",
            "STD-01@1 §R2",
            "--text",
            "says nothing of size",
            "--at",
            "a.rs:3",
        ],
    );
    assert_eq!(
        (code, &gap["id"], &gap["canon"]),
        (0, &"1".into(), &"example".into())
    );
    assert_eq!(
        (&gap["kind"], &gap["state"]),
        (&"gap".into(), &"open".into())
    );
    let (_, miss) = json(
        &fx,
        &dir,
        &["gap", "--miss", "--rule", "STD-01@1 R1", "--text", "x"],
    );
    assert_eq!(miss["rule"], "STD-01@1 §R1");
    let (_, correction) = json(
        &fx,
        &dir,
        &[
            "gap",
            "--correction",
            "--rule",
            "new",
            "--text",
            "one ask",
            "--quote",
            "ask once",
            "--source",
            "s-1",
        ],
    );
    assert_eq!(
        (&correction["quote"], &correction["source"]),
        (&"ask once".into(), &"s-1".into())
    );

    let store = fx.root().join("store.db");
    let mode = std::fs::metadata(&store).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the store is owner-only");

    let (_, listed) = json(&fx, &dir, &["inbox", "list"]);
    assert_eq!(listed["items"].as_array().unwrap().len(), 3);
    assert_eq!(listed["canon"], "example");

    let (code, drafted) = json(&fx, &dir, &["inbox", "draft", "1", "--input", change]);
    assert_eq!((code, &drafted["state"]), (0, &"drafted".into()));
    assert_eq!(drafted["draft"]["op"], "editorial");

    let (code, written) = json(&fx, &dir, &["amend", "--item", "1"]);
    assert_eq!(
        (code, &written["standard"]),
        (0, &"STD-01".into()),
        "{written}"
    );
    let (_, shown) = json(&fx, &dir, &["inbox", "show", "1"]);
    assert_eq!(
        shown["state"], "drafted",
        "amend --item leaves the item drafted"
    );

    for (id, args, state) in [
        ("1", ["--applied", "STD-01@1"], "applied"),
        ("2", ["--rejected", "by design"], "rejected"),
        ("3", ["--covered", "STD-01 §R1"], "covered"),
    ] {
        let mut resolve = vec!["inbox", "resolve", id];
        resolve.extend(args);
        let (code, resolved) = json(&fx, &dir, &resolve);
        assert_eq!((code, &resolved["state"]), (0, &state.into()), "{resolved}");
    }
    let (_, open) = json(&fx, &dir, &["inbox", "list"]);
    assert!(open["items"].as_array().unwrap().is_empty());
    let (_, all) = json(&fx, &dir, &["inbox", "list", "--all"]);
    assert_eq!(all["items"].as_array().unwrap().len(), 3);
}

#[test]
fn a_built_cli_reports_a_signaled_add_as_unknown_after_the_backend_persists_it() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let backend_dir = fx.elsewhere("signal-backend");
    std::fs::create_dir_all(&backend_dir).unwrap();
    let program = backend_dir.join("writer");
    std::fs::write(
        &program,
        "#!/bin/sh\ncat > \"$FAKE_BACKEND_DIR/request\"\nkill -TERM \"$$\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();

    let data = fx.root();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = data.join("config.toml");
    std::fs::write(
        &config,
        format!(
            "[inbox]\ncommand = [{:?}]\ntimeout = 30\nenv = [\"FAKE_BACKEND_DIR\"]\n",
            program.display().to_string()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();

    let mut command = fx.cmd(&[
        "gap",
        "--rule",
        "STD-01@1 §R2",
        "--text",
        "a backend can store an add before its signal exit",
        "--json",
    ]);
    let output = command
        .current_dir(&dir)
        .env("FAKE_BACKEND_DIR", &backend_dir)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let refusal: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(refusal["code"], "inbox_backend_outcome_unknown");
    assert!(
        refusal["error"]
            .as_str()
            .unwrap()
            .contains("run `canon inbox list` before filing it again"),
        "{refusal}"
    );
    let request: Value =
        serde_json::from_slice(&std::fs::read(backend_dir.join("request")).unwrap()).unwrap();
    assert_eq!(request["op"], "add");

    let missing_program = fx.elsewhere("missing-backend");
    std::fs::write(
        &config,
        format!(
            "[inbox]\ncommand = [{:?}]\n",
            missing_program.display().to_string()
        ),
    )
    .unwrap();
    let (code, start_error) = json(
        &fx,
        &dir,
        &[
            "gap",
            "--rule",
            "STD-01@1 §R2",
            "--text",
            "a command that cannot start has no side effect",
        ],
    );
    assert_eq!(code, 1);
    assert_eq!(start_error["code"], "inbox_backend_failed");
    assert!(
        start_error["error"]
            .as_str()
            .unwrap()
            .contains("could not start"),
        "{start_error}"
    );
}

#[test]
fn illegal_transitions_and_bad_input_are_refused_with_stable_codes() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let change = fx.elsewhere("change.json");
    let change = change.to_str().unwrap();
    for (args, expected) in [
        (
            vec!["gap", "--miss", "--rule", "new", "--text", "x"],
            "invalid_input",
        ),
        (
            vec!["gap", "--rule", "STD-1", "--text", "x"],
            "invalid_input",
        ),
        (
            vec![
                "gap",
                "--miss",
                "--correction",
                "--rule",
                "STD-01@1 §R1",
                "--text",
                "x",
            ],
            "invalid_input",
        ),
        (
            vec![
                "gap",
                "--correction",
                "--rule",
                "new",
                "--text",
                "x",
                "--quote",
                "q",
            ],
            "invalid_input",
        ),
        (
            vec!["gap", "--rule", "new", "--text", "x", "--quote", "q"],
            "invalid_input",
        ),
        (vec!["gap", "--rule", "new", "--text", "x"], "ok"),
        (
            vec!["inbox", "resolve", "1", "--applied", "STD-01@2"],
            "item_not_drafted",
        ),
        (vec!["amend", "--item", "1"], "item_not_drafted"),
        (vec!["inbox", "show", "9"], "item_not_found"),
        (vec!["inbox", "show", "x/y"], "usage_error"),
        (vec!["inbox", "resolve", "1", "--rejected", "no"], "ok"),
        (
            vec!["inbox", "resolve", "1", "--rejected", "no"],
            "item_closed",
        ),
        (
            vec!["inbox", "draft", "1", "--input", change],
            "item_closed",
        ),
        (vec!["amend", "--item", "1"], "item_closed"),
    ] {
        let (code, value) = json(&fx, &dir, &args);
        let got = if code == 0 {
            "ok"
        } else {
            value["code"].as_str().unwrap()
        };
        assert_eq!(got, expected, "{args:?}: {value}");
    }
    let elsewhere = fx.elsewhere("nowhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let (_, value) = json(&fx, &elsewhere, &["gap", "--rule", "new", "--text", "x"]);
    assert_eq!(value["code"], "canon_unknown");
}

/// Sets the stored `filed` of row `id` to `filed` through [`SET_FILED`], then
/// runs one canon write in `dir`. Closing the Python connection removes the
/// store's `-wal` and `-shm`, which a strict read refuses; canon's own write
/// keeps them (`cw-sqlite` persists the log), so the write restores reads.
fn set_stored_filed(fx: &Fixture, dir: &PathBuf, id: u32, filed: &str) {
    let out = fx
        .command("python3")
        .args(["-I", "-c", SET_FILED])
        .arg(fx.root().join("store.db"))
        .arg(id.to_string())
        .arg(filed)
        .output_with_deadline()
        .unwrap();
    assert!(out.status.success(), "{filed}: {}", text(&out.stderr));
    let (code, _) = json(fx, dir, &["gap", "--rule", "new", "--text", "after"]);
    assert_eq!(code, 0, "{filed}: the write after the edit failed");
}

#[test]
fn a_stored_filed_whose_utc_year_is_out_of_range_is_a_bad_row_not_a_panic() {
    for filed in OUT_OF_RANGE {
        let fx = Fixture::new();
        let dir = canon(&fx);
        let (_, correction) = json(
            &fx,
            &dir,
            &[
                "gap",
                "--correction",
                "--rule",
                "new",
                "--text",
                "one ask",
                "--quote",
                "ask once",
                "--source",
                "s-1",
            ],
        );
        assert_eq!(correction["id"], "1", "{correction}");
        let (_, gap) = json(&fx, &dir, &["gap", "--rule", "new", "--text", "two"]);
        assert_eq!(gap["id"], "2", "{gap}");
        set_stored_filed(&fx, &dir, 1, filed);

        let out = fx
            .cmd(&["inbox", "list"])
            .current_dir(&dir)
            .output_with_deadline()
            .unwrap();
        let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
        assert_eq!(out.status.code(), Some(0), "{filed}: {stderr}");
        assert!(
            stderr.contains("inbox row 1 is bad: invalid field 'filed'"),
            "{filed}: {stderr}"
        );
        assert!(
            stdout.contains("two") && stdout.contains("after") && !stdout.contains("one ask"),
            "{filed}: {stdout}"
        );

        let (code, listed) = json(&fx, &dir, &["inbox", "list"]);
        assert_eq!(code, 0, "{filed}: {listed}");
        assert_eq!(listed["items"][0]["id"], "2", "{filed}: {listed}");
        assert_eq!(listed["items"][1]["id"], "3", "{filed}: {listed}");
        assert_eq!(listed["items"].as_array().unwrap().len(), 2, "{filed}");
    }
}

#[test]
fn a_backend_item_whose_utc_year_is_out_of_range_is_refused_as_an_invalid_time() {
    for filed in OUT_OF_RANGE {
        let fx = Fixture::new();
        let dir = canon(&fx);
        let item = |id: &str, filed: &str| {
            serde_json::json!({
                "id": id, "canon": "example", "kind": "gap", "rule": "new",
                "repo": null, "at": null, "text": "t", "quote": null, "source": null,
                "state": "open", "outcome": null, "draft": null,
                "filed": filed, "updated": "2026-01-05T00:00:00Z"
            })
        };
        let listing = serde_json::json!({"items": [
            item("tok-1", filed),
            item("tok-2", "2026-01-05T00:00:00Z"),
        ]});
        let list = fx.elsewhere("answers/list.json");
        std::fs::write(&list, listing.to_string()).unwrap();
        let program = fx.elsewhere("answers/backend");
        support::write_executable(
            &program,
            format!("#!/bin/sh\ncat > /dev/null\ncat '{}'\n", list.display()),
        );
        configure_backend(&fx, &program, 30, &[]);

        let (code, listed) = json(&fx, &dir, &["inbox", "list"]);
        assert_eq!(code, 0, "{filed}: {listed}");
        assert_eq!(listed["items"].as_array().unwrap().len(), 1, "{filed}");
        assert_eq!(listed["items"][0]["id"], "tok-2", "{filed}: {listed}");
        let reason = listed["bad"][0]["reason"].as_str().unwrap();
        assert!(
            reason.contains(&format!("filed \"{filed}\" is not an RFC 3339 time")),
            "{filed}: {reason}"
        );
    }
}

#[test]
fn a_stored_filed_with_an_offset_reads_and_prints_as_the_same_instant_in_utc() {
    for (stored, utc) in [
        ("2026-12-05T11:00:00+01:00", "2026-12-05T10:00:00Z"),
        // The last instant of year 9999 in UTC, and the first of year 0.
        ("9999-12-31T22:59:59-01:00", "9999-12-31T23:59:59Z"),
        ("0000-01-01T01:00:00+01:00", "0000-01-01T00:00:00Z"),
    ] {
        let fx = Fixture::new();
        let dir = canon(&fx);
        json(&fx, &dir, &["gap", "--rule", "new", "--text", "one"]);
        set_stored_filed(&fx, &dir, 1, stored);
        let (code, shown) = json(&fx, &dir, &["inbox", "show", "1"]);
        assert_eq!(
            (code, &shown["filed"]),
            (0, &utc.into()),
            "{stored}: {shown}"
        );
    }
}

#[test]
fn status_counts_the_canons_unresolved_items_and_the_oldest() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let (_, before) = json(&fx, &dir, &["status"]);
    assert_eq!(before["inbox"]["gap"], 0);
    assert!(before["inbox"]["oldest"].is_null());
    assert!(
        !fx.root().join("store.db").exists(),
        "status creates no store"
    );
    json(&fx, &dir, &["gap", "--rule", "new", "--text", "first"]);
    json(
        &fx,
        &dir,
        &[
            "gap",
            "--correction",
            "--rule",
            "new",
            "--text",
            "t",
            "--quote",
            "q",
            "--source",
            "s",
        ],
    );
    json(
        &fx,
        &dir,
        &[
            "gap",
            "--canon",
            "other",
            "--rule",
            "new",
            "--text",
            "elsewhere",
        ],
    );
    json(&fx, &dir, &["gap", "--rule", "new", "--text", "closed"]);
    json(&fx, &dir, &["inbox", "resolve", "4", "--rejected", "no"]);
    let (code, after) = json(&fx, &dir, &["status"]);
    assert_eq!(code, 0);
    let inbox = &after["inbox"];
    assert_eq!(
        (&inbox["gap"], &inbox["miss"], &inbox["correction"]),
        (&1.into(), &0.into(), &1.into())
    );
    assert_eq!(
        (&inbox["oldest"]["id"], &inbox["oldest"]["kind"]),
        (&"1".into(), &"gap".into())
    );
}

/// The output goldens.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// `text` with every RFC 3339 time the inbox prints replaced by one fixed
/// time, so the golden does not depend on the clock.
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

#[test]
fn an_item_and_a_listing_match_their_goldens() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let change = fx.elsewhere("change.json");
    let change = change.to_str().unwrap();
    for args in [
        vec![
            "gap",
            "--rule",
            "STD-01@1 §R2",
            "--text",
            "says nothing of size",
            "--repo",
            "web",
            "--at",
            "a.rs:3",
        ],
        vec![
            "gap",
            "--correction",
            "--rule",
            "new",
            "--text",
            "one ask",
            "--quote",
            "ask once",
            "--source",
            "s-1",
        ],
        vec!["inbox", "draft", "2", "--input", change],
    ] {
        let out = fx.cmd(&args).current_dir(&dir).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
    for (args, golden) in [
        (
            vec!["inbox", "show", "2", "--json"],
            "output/inbox-show.json",
        ),
        (vec!["inbox", "show", "2"], "output/inbox-show.txt"),
        (vec!["inbox", "list", "--json"], "output/inbox-list.json"),
        (
            vec!["inbox", "list", "--format", "table"],
            "output/inbox-list.table.txt",
        ),
    ] {
        let out = fx.cmd(&args).current_dir(&dir).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
        goldens().assert(golden, &fixed_times(&text(&out.stdout)));
    }
}

#[test]
fn amend_item_refuses_a_canon_other_than_the_items() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let change = fx.elsewhere("change.json");
    json(
        &fx,
        &dir,
        &["gap", "--rule", "new", "--text", "for example"],
    );
    json(
        &fx,
        &dir,
        &["inbox", "draft", "1", "--input", change.to_str().unwrap()],
    );
    // The same standard at the same version, in a canon of another name.
    let other = fx.canon("work");
    std::fs::write(
        other.join("canon.toml"),
        "[canon]\nformat = 1\nname = \"work\"\npath = \"standards\"\n",
    )
    .unwrap();
    fx.git(&other, &["init", "-q"]);
    fx.git(&other, &["add", "-A"]);
    fx.git(&other, &["commit", "-q", "-m", "canon"]);
    let (code, value) = json(&fx, &other, &["amend", "--item", "1"]);
    assert_eq!(
        (code, &value["code"]),
        (1, &"item_other_canon".into()),
        "{value}"
    );
    let status = fx
        .command("git")
        .arg("-C")
        .arg(&other)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(status.stdout.is_empty(), "nothing was written");
}

#[test]
fn an_adopter_files_for_the_canon_its_lock_names_and_the_repo_defaults_to_its_name() {
    let fx = Fixture::new();
    let adopter = fx.elsewhere("orbit");
    std::fs::create_dir_all(adopter.join("docs/standards")).unwrap();
    std::fs::write(
        adopter.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();
    std::fs::write(
        adopter.join("docs/standards/canon.lock"),
        "format = 1\ntool = \"canon\"\n\n[canon]\nurl = \"https://example.invalid/canon\"\n\
         name = \"house\"\ncommit = \"0000000000000000000000000000000000000000\"\n",
    )
    .unwrap();
    fx.git(&adopter, &["init", "-q"]);
    let (code, item) = json(&fx, &adopter, &["gap", "--rule", "new", "--text", "x"]);
    assert_eq!(code, 0, "{item}");
    assert_eq!(
        (&item["canon"], &item["repo"]),
        (&"house".into(), &"orbit".into())
    );
    std::fs::write(adopter.join("docs/standards/canon.lock"), "format = [").unwrap();
    let (_, value) = json(&fx, &adopter, &["gap", "--rule", "new", "--text", "x"]);
    assert_eq!(value["code"], "lock_invalid");
}

#[test]
fn inbox_list_uses_a_format_two_lock_name_and_reports_unsupported_lock_formats() {
    let fx = Fixture::new();
    let adopter = fx.elsewhere("adopter");
    std::fs::create_dir_all(adopter.join("docs/standards")).unwrap();
    std::fs::write(
        adopter.join("canon.toml"),
        "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();
    let lock = adopter.join("docs/standards/canon.lock");
    let lock_text = |format| {
        format!(
            "format = {format}\ntool = \"canon\"\n\n[canon]\nurl = \"https://example.invalid/canon\"\n\
             name = \"house\"\ncommit = \"0000000000000000000000000000000000000000\"\n"
        )
    };
    std::fs::write(&lock, lock_text(2)).unwrap();

    let work = fx.elsewhere("work");
    std::fs::create_dir_all(&work).unwrap();
    let (code, filed) = json(
        &fx,
        &work,
        &["gap", "--canon", "house", "--rule", "new", "--text", "x"],
    );
    assert_eq!(code, 0, "{filed}");

    let adopter_arg = adopter.to_str().unwrap();
    let (code, listed) = json(&fx, &work, &["inbox", "list", adopter_arg]);
    assert_eq!(code, 0, "{listed}");
    assert_eq!(listed["canon"], "house", "{listed}");
    assert_eq!(listed["items"].as_array().unwrap().len(), 1, "{listed}");

    std::fs::write(&lock, lock_text(3)).unwrap();
    let (code, error) = json(&fx, &work, &["inbox", "list", adopter_arg]);
    assert_eq!(code, 1, "{error}");
    assert_eq!(error["code"], "format_unsupported", "{error}");
    let message = error["error"].as_str().unwrap();
    assert!(
        message.contains("format 3 is not supported") && message.contains("reads formats 1 and 2"),
        "{message}"
    );
}

/// `gap` and `inbox list` refuse a declaration that is not UTF-8 by the
/// declaration's own code, as `lint` does, and file or list nothing.
#[test]
fn a_non_utf8_declaration_is_refused_by_its_declaration_code() {
    let fx = Fixture::new();
    let adopter = fx.elsewhere("orbit");
    std::fs::create_dir_all(adopter.join("docs/standards")).unwrap();
    let config = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";
    let lock = adopter.join("docs/standards/canon.lock");
    std::fs::write(adopter.join("canon.toml"), config).unwrap();
    std::fs::write(&lock, b"format = 1\nname = \"\xff\"\n").unwrap();
    fx.git(&adopter, &["init", "-q"]);
    let refused = |args: &[&str], want: &str| {
        let (code, value) = json(&fx, &adopter, args);
        assert_eq!(code, 1, "{args:?}: {value}");
        assert_eq!(value["code"], want, "{args:?}: {value}");
    };
    refused(&["gap", "--rule", "new", "--text", "x"], "lock_invalid");
    refused(&["inbox", "list", "."], "lock_invalid");

    std::fs::write(adopter.join("canon.toml"), b"[adopt]\n# \xff\n").unwrap();
    refused(&["gap", "--rule", "new", "--text", "x"], "config_invalid");
    refused(&["inbox", "list", "."], "config_invalid");

    std::fs::remove_file(&lock).unwrap();
    std::fs::write(adopter.join("canon.toml"), config).unwrap();
    let (_, item) = json(
        &fx,
        &adopter,
        &["gap", "--canon", "house", "--rule", "new", "--text", "x"],
    );
    assert_eq!(item["id"], "1", "nothing was filed by the refusals: {item}");
}

#[test]
fn concurrent_gaps_each_get_their_own_id_in_an_owner_only_directory() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let children: Vec<_> = (0..4)
        .map(|index| {
            fx.cmd(&[
                "gap",
                "--rule",
                "new",
                "--text",
                &format!("gap {index}"),
                "--json",
            ])
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
        })
        .collect();
    let mut ids: Vec<String> = children
        .into_iter()
        .map(|child| {
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{}", text(&out.stderr));
            let item: Value = serde_json::from_slice(&out.stdout).unwrap();
            item["id"].as_str().unwrap().to_owned()
        })
        .collect();
    ids.sort();
    assert_eq!(ids, ["1", "2", "3", "4"]);
    let mode = std::fs::metadata(fx.root()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "the data directory is owner-only");
}

#[test]
fn status_reports_an_unreadable_inbox_by_its_code_and_still_exits_0() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    json(&fx, &dir, &["gap", "--rule", "new", "--text", "x"]);
    std::fs::set_permissions(fx.root(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, value) = json(&fx, &dir, &["status"]);
    std::fs::set_permissions(fx.root(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["inbox"]["error"], "store_permissions", "{value}");
    assert!(value["inbox"]["gap"].is_null());
    assert_eq!(value["lint"]["ok"], true, "the rest of the reading stands");
}

#[test]
fn a_corrections_quote_never_reaches_a_draft() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let change = fx.elsewhere("change.json");
    json(
        &fx,
        &dir,
        &[
            "gap",
            "--correction",
            "--rule",
            "STD-01@1 §R2",
            "--text",
            "say what remains",
            "--quote",
            "What  is LEFT",
            "--source",
            "s-1",
        ],
    );
    // The change's text holds the quote, case and spacing aside.
    let (code, value) = json(
        &fx,
        &dir,
        &["inbox", "draft", "1", "--input", change.to_str().unwrap()],
    );
    assert_eq!(
        (code, &value["code"]),
        (1, &"item_quote_in_draft".into()),
        "{value}"
    );
    let (_, item) = json(&fx, &dir, &["inbox", "show", "1"]);
    assert_eq!(
        (&item["state"], &item["draft"]),
        (&"open".into(), &Value::Null)
    );
    let (code, value) = json(&fx, &dir, &["amend", "--item", "1"]);
    assert_eq!(
        (code, &value["code"]),
        (1, &"item_not_drafted".into()),
        "{value}"
    );
}

#[test]
fn import_preserves_unambiguous_scribe_session_provenance() {
    for (cite, related, expected) in [
        (
            serde_json::Value::Null,
            serde_json::json!(["session:5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e5f"]),
            Some("session:5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e5f"),
        ),
        (
            serde_json::json!({"session": "direct"}),
            serde_json::json!(["session:other"]),
            Some("session:direct"),
        ),
        (serde_json::Value::Null, serde_json::json!([]), None),
        (
            serde_json::Value::Null,
            serde_json::json!(["session:first", "session:second"]),
            None,
        ),
        (
            serde_json::Value::Null,
            serde_json::json!(["session:", "entry:other"]),
            None,
        ),
    ] {
        let fx = Fixture::new();
        let dir = canon(&fx);
        let path = fx.fake_scribe(&serde_json::json!({
            "entries": [{"id": "standard-1", "content": "Annotate sizes with units.",
                "quote": "Put the unit after each size value.", "project": "global",
                "cite": cite, "related": related, "author": {"kind": "agent", "name": "inbox-qa"},
                "action": {"picked_up": false, "past_cancel_window": true}}], "truncated": false
        }));
        let output = fx
            .cmd(&["inbox", "import", "--from", "scribe", "--json"])
            .current_dir(&dir)
            .env("PATH", &path)
            .output_with_deadline()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        let imported: Value = serde_json::from_slice(&output.stdout).unwrap();
        let item = &imported["filed"][0]["item"];
        assert_eq!(item["at"].as_str(), expected, "{imported}");
        assert_eq!(item["quote"], "Put the unit after each size value.");
        let id = item["id"].as_str().unwrap().to_owned();
        let (code, shown) = json(&fx, &dir, &["inbox", "show", &id]);
        assert_eq!(code, 0, "{shown}");
        assert_eq!(shown["at"].as_str(), expected, "{shown}");
    }
}

#[test]
fn import_files_each_new_scribe_entry_once_through_the_binary() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let entry = |id: &str, picked: bool| {
        serde_json::json!({
            "id": id, "content": format!("the owner's words in {id}"),
            "said": "#scribe standard", "quote": null,
            "project": "global", "cite": {"session": "s-1"},
            "author": {"kind": "user"},
            "action": {"picked_up": picked, "past_cancel_window": true}
        })
    };
    let path = fx.fake_scribe(&serde_json::json!({
        "entries": [entry("standard-1", false), entry("standard-2", true)],
        "truncated": false
    }));
    let run = |args: &[&str]| {
        let mut args = args.to_vec();
        args.push("--json");
        let out = fx
            .cmd(&args)
            .current_dir(&dir)
            .env("PATH", &path)
            .output()
            .unwrap();
        let value: Value = serde_json::from_slice(if out.stdout.is_empty() {
            &out.stderr
        } else {
            &out.stdout
        })
        .unwrap();
        (out.status.code().unwrap(), value)
    };
    let first = fx
        .cmd(&["inbox", "import", "--from", "scribe", "--json"])
        .current_dir(&dir)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    goldens().assert(
        "output/inbox-import.json",
        &fixed_times(&text(&first.stdout)),
    );
    let first: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(first["canon"], "example");
    let item = &first["filed"][0]["item"];
    assert_eq!(
        (&item["kind"], &item["source"], &item["repo"], &item["at"]),
        (
            &"correction".into(),
            &"scribe:standard-1".into(),
            &Value::Null,
            &"session:s-1".into()
        ),
        "{first}"
    );
    assert_eq!(
        first["filed"].as_array().unwrap().len(),
        1,
        "a picked-up entry is not new"
    );

    // The fake does not record pickups: the entry is still new to it, and
    // the item is found by its source instead of filed again.
    let table = fx
        .cmd(&["inbox", "import", "--from", "scribe", "--format", "table"])
        .current_dir(&dir)
        .env("PATH", &path)
        .output()
        .unwrap();
    goldens().assert("output/inbox-import.table.txt", &text(&table.stdout));
    let (_, second) = run(&["inbox", "import", "--from", "scribe"]);
    assert_eq!(
        (&second["filed"], &second["already"][0]["id"]),
        (&serde_json::json!([]), &item["id"]),
        "{second}"
    );
    let (_, list) = run(&["inbox", "list"]);
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    let calls = std::fs::read_to_string(path_of(&path).join("calls")).unwrap();
    assert_eq!(
        calls
            .matches("entry pickup standard-1 --author canon --json")
            .count(),
        3,
        "{calls}"
    );

    // The quote guard covers an imported item: its draft may not carry
    // the owner's words.
    std::fs::write(
        fx.elsewhere("quoted.json"),
        concat!(
            r#"{"op":"editorial","standard":"STD-01","expect_version":1,"rule":"R2","#,
            r#""text":"A TODO SHOULD say, in one sentence, what is left.","#,
            r#""changelog":"As said: the owner's words in standard-1."}"#,
        ),
    )
    .unwrap();
    let quoted = fx.elsewhere("quoted.json");
    let id = item["id"].as_str().unwrap();
    let (code, refused) = run(&["inbox", "draft", id, "--input", quoted.to_str().unwrap()]);
    assert_eq!(
        (code, &refused["code"]),
        (1, &"item_quote_in_draft".into()),
        "{refused}"
    );

    // A clean draft of the same item lands, and no canon file holds the
    // imported quote afterwards.
    std::fs::write(
        fx.elsewhere("clean.json"),
        concat!(
            r#"{"op":"editorial","standard":"STD-01","expect_version":1,"rule":"R2","#,
            r#""text":"A TODO SHOULD say, in one sentence, what is left.","#,
            r#""changelog":"R2 clarified."}"#,
        ),
    )
    .unwrap();
    let clean = fx.elsewhere("clean.json");
    let (code, drafted) = run(&["inbox", "draft", id, "--input", clean.to_str().unwrap()]);
    assert_eq!(code, 0, "{drafted}");
    let (code, written) = run(&["amend", "--item", id]);
    assert_eq!(code, 0, "{written}");
    let quote = "the owner's words in standard-1";
    let mut pending = vec![dir.clone()];
    let mut read = 0;
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if let Ok(body) = std::fs::read_to_string(&path) {
                read += 1;
                assert!(
                    !body.to_lowercase().contains(quote),
                    "{} holds the quote",
                    path.display()
                );
            }
        }
    }
    assert!(read > 0, "the canon was read");
}

#[test]
fn cli_import_accepts_format_two_and_keeps_dedupe_and_pickup_behavior() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    format_two(&dir);
    let path = fx.fake_scribe(&serde_json::json!({
        "entries": [{
            "id": "standard-1",
            "content": "the owner's words",
            "said": "#scribe standard",
            "quote": null,
            "project": "global",
            "cite": {"session": "s-1"},
            "author": {"kind": "user"},
            "action": {"picked_up": false, "past_cancel_window": true}
        }],
        "truncated": false
    }));
    let run = || {
        let out = fx
            .cmd(&["inbox", "import", "--from", "scribe", "--json"])
            .current_dir(&dir)
            .env("PATH", &path)
            .output()
            .unwrap();
        let value: Value = serde_json::from_slice(if out.stdout.is_empty() {
            &out.stderr
        } else {
            &out.stdout
        })
        .unwrap();
        (out.status.code().unwrap(), value)
    };

    let (code, first) = run();
    assert_eq!(code, 0, "{first}");
    assert_eq!(first["canon"], "example");
    assert_eq!(first["filed"][0]["item"]["canon"], "example");
    let id = first["filed"][0]["item"]["id"].clone();

    let (code, second) = run();
    assert_eq!(code, 0, "{second}");
    assert!(second["filed"].as_array().unwrap().is_empty(), "{second}");
    assert_eq!(second["already"][0]["id"], id, "{second}");
    let calls = std::fs::read_to_string(path_of(&path).join("calls")).unwrap();
    assert_eq!(
        calls
            .matches("entry pickup standard-1 --author canon --json")
            .count(),
        2,
        "{calls}"
    );
}

#[test]
fn relay_import_files_and_picks_up_entries_for_a_format_two_canon() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    format_two(&dir);

    let relay = relay_spool(&fx);
    let relay_root = relay.to_str().unwrap();
    let run = || {
        json(
            &fx,
            &dir,
            &[
                "inbox",
                "import",
                "--from",
                "scribe",
                "--scribe-source",
                "relay",
                "--scribe-root",
                relay_root,
            ],
        )
    };

    let (code, first) = run();
    assert_eq!(code, 0, "{first}");
    assert_eq!(first["canon"], "example");
    assert_eq!(first["filed"].as_array().unwrap().len(), 1, "{first}");
    assert_eq!(first["filed"][0]["item"]["canon"], "example");
    let id = first["filed"][0]["item"]["id"].clone();

    // The relay pickup note hides the entry on the next import.
    let (code, second) = run();
    assert_eq!(code, 0, "{second}");
    assert!(second["filed"].as_array().unwrap().is_empty(), "{second}");

    // If a repeated entry arrives without its pickup note, the stored source
    // dedupes it and canon records another pickup.
    for note in std::fs::read_dir(relay.join("outbox")).unwrap() {
        std::fs::remove_file(note.unwrap().path()).unwrap();
    }
    let (code, third) = run();
    assert_eq!(code, 0, "{third}");
    assert!(third["filed"].as_array().unwrap().is_empty(), "{third}");
    assert_eq!(third["already"][0]["id"], id, "{third}");
    let (_, list) = json(&fx, &dir, &["inbox", "list"]);
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
}

/// A backend's bad row stops an import, whatever it claims, unless the item it
/// carries as closed is a valid gap under the row's own id with no source.
#[test]
fn an_import_passes_over_only_a_closed_gap_that_names_no_source() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let relay = relay_spool(&fx);
    let item = |changes: Value| {
        let mut item = serde_json::json!({
            "id": "tok-1", "canon": "example", "kind": "gap", "rule": "new",
            "repo": null, "at": null, "text": "t", "quote": null, "source": null,
            "state": "open", "outcome": null, "draft": null,
            "filed": "2026-01-05T00:00:00Z", "updated": "2026-01-05T00:00:00Z"
        });
        for (field, value) in changes.as_object().unwrap() {
            item[field] = value.clone();
        }
        item
    };
    let filed = item(serde_json::json!({
        "id": "tok-2", "kind": "correction", "quote": "q", "source": "scribe:standard-1"
    }));
    let list = fx.elsewhere("answers/list.json");
    let program = fx.elsewhere("answers/backend");
    support::write_executable(
        &program,
        format!("#!/bin/sh\ncat > /dev/null\ncat '{}'\n", list.display()),
    );
    configure_backend(&fx, &program, 30, &[]);
    let import = |closed: Option<Value>| {
        let mut bad = serde_json::json!({"id": "tok-1", "reason": "closed elsewhere"});
        if let Some(closed) = closed {
            bad["closed_item"] = closed;
        }
        let listing = serde_json::json!({"items": [filed.clone()], "bad": [bad]});
        std::fs::write(&list, listing.to_string()).unwrap();
        json(
            &fx,
            &dir,
            &[
                "inbox",
                "import",
                "--from=scribe",
                "--scribe-source=relay",
                "--scribe-root",
                relay.to_str().unwrap(),
            ],
        )
    };

    for blocked in [
        None,
        Some(Value::Null),
        Some(serde_json::json!({"kind": "gap"})),
        Some(item(serde_json::json!({"id": "tok-3"}))),
        Some(item(
            serde_json::json!({"kind": "miss", "rule": "STD-01@1 §R2"}),
        )),
        Some(item(
            serde_json::json!({"kind": "correction", "quote": "q", "source": "s"}),
        )),
        Some(item(serde_json::json!({"quote": "q", "source": "s"}))),
        Some(item(serde_json::json!({"source": "s"}))),
        Some(item(serde_json::json!({"origin": "scribe:standard-1"}))),
    ] {
        let (code, refused) = import(blocked.clone());
        assert_ne!(code, 0, "{blocked:?}: {refused}");
        assert_eq!(
            refused["code"], "inbox_import_blocked",
            "{blocked:?}: {refused}"
        );
        assert!(!relay.join("outbox").exists(), "{blocked:?}");
    }

    let (code, imported) = import(Some(item(serde_json::json!({}))));
    assert_eq!(code, 0, "{imported}");
    assert_eq!(imported["already"][0]["id"], "tok-2", "{imported}");
    assert_eq!(imported["bad"].as_array().unwrap().len(), 1, "{imported}");
    assert_eq!(imported["bad"][0]["id"], "tok-1");
    let reason = imported["bad"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("closed elsewhere"), "{reason}");

    // The listing never shows it as an item, closed or not.
    let (_, listed) = json(&fx, &dir, &["inbox", "list", "--all"]);
    assert_eq!(listed["items"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["bad"], imported["bad"], "{listed}");
}

/// An `add` the backend refuses skips that entry alone. Any other failed `add`
/// stops the import, which still names what it filed and the entry it stopped
/// at, and never calls an unknown outcome filed or skipped.
#[test]
fn an_import_isolates_a_refused_entry_and_reports_what_it_filed_before_a_failed_add() {
    let entry = |id: &str| {
        serde_json::json!({
            "id": id, "content": format!("the owner's words in {id}"),
            "said": "#scribe standard", "quote": null,
            "project": "global", "cite": {"session": "s-1"},
            "author": {"kind": "user"},
            "action": {"picked_up": false, "past_cancel_window": true}
        })
    };
    let entries = |values: &Value| -> Vec<String> {
        values
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value["entry"].as_str().unwrap().to_owned())
            .collect()
    };
    for (mode, filed, skipped, stopped) in [
        ("refuse", &["standard-1", "standard-3"][..], 1, None),
        ("exit", &["standard-1"], 0, Some("inbox_backend_failed")),
        (
            "garble",
            &["standard-1"],
            0,
            Some("inbox_backend_outcome_unknown"),
        ),
    ] {
        let fx = Fixture::new();
        let dir = canon(&fx);
        let path = fx.fake_scribe(&serde_json::json!({
            "entries": [entry("standard-1"), entry("standard-2"), entry("standard-3")],
            "truncated": false
        }));
        let program = fx.elsewhere("refusing/backend");
        support::write_executable(&program, REFUSING_BACKEND);
        configure_backend(&fx, &program, 30, &[]);
        std::fs::write(fx.elsewhere("refusing/second-add"), mode).unwrap();
        let run = |format: &[&str]| {
            fx.cmd(&["inbox", "import", "--from", "scribe"])
                .args(format)
                .current_dir(&dir)
                .env("PATH", &path)
                .output_with_deadline()
                .unwrap()
        };
        let exit = i32::from(stopped.is_some());

        let output = run(&["--json"]);
        let stderr = text(&output.stderr);
        assert_eq!(output.status.code(), Some(exit), "{mode}: {stderr}");
        let imported: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(entries(&imported["filed"]), filed, "{mode}: {imported}");
        assert_eq!(
            entries(&imported["skipped"]).len(),
            skipped,
            "{mode}: {imported}"
        );
        let calls = std::fs::read_to_string(path_of(&path).join("calls")).unwrap();
        assert!(!calls.contains("pickup standard-2"), "{mode}: {calls}");
        if let Some(code) = stopped {
            assert_eq!(imported["stopped"]["entry"], "standard-2", "{imported}");
            assert_eq!(imported["stopped"]["code"], code, "{imported}");
            let error: Value = serde_json::from_str(stderr.lines().last().unwrap()).unwrap();
            assert_eq!(error["code"], code, "{stderr}");
            let message = error["error"].as_str().unwrap();
            assert!(
                message.contains("stopped at scribe entry standard-2, after filing 1:"),
                "{message}"
            );
            assert!(!calls.contains("pickup standard-3"), "{mode}: {calls}");
        } else {
            assert_eq!(imported["stopped"], Value::Null, "{imported}");
            assert_eq!(imported["skipped"][0]["entry"], "standard-2");
            let reason = imported["skipped"][0]["reason"].as_str().unwrap();
            assert!(reason.contains("title refused (too_long)"), "{reason}");
        }

        // The text form of a later run: what is filed is found by its source,
        // and the same entry fails the same way.
        let table = run(&["--format", "table"]);
        let out = text(&table.stdout);
        assert_eq!(table.status.code(), Some(exit), "{mode}: {out}");
        let row = out
            .lines()
            .find(|line| line.starts_with("standard-2"))
            .unwrap_or_else(|| panic!("{mode}: {out}"));
        let result = if stopped.is_some() {
            "import stopped: inbox backend"
        } else {
            "skipped: inbox backend"
        };
        assert!(row.contains(result), "{mode}: {row}");
        assert!(out.contains("filed before"), "{mode}: {out}");
    }
}

/// A cli import whose scribe refuses every pickup warns on each run, retries
/// the pickup each time the entry is still active and unpicked up, and stops
/// retrying once scribe no longer lists it.
#[test]
fn a_refused_cli_pickup_is_warned_and_retried_while_the_entry_stays_active() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let path = fx.fake_scribe(&serde_json::json!({
        "entries": [{
            "id": "standard-1",
            "content": "the owner's words",
            "said": "#scribe standard",
            "quote": null,
            "project": "global",
            "cite": {"session": "s-1"},
            "author": {"kind": "user"},
            "action": {"picked_up": false, "past_cancel_window": true}
        }],
        "truncated": false
    }));
    refuse_pickups(&path);
    let run = || {
        fx.cmd(&["inbox", "import", "--from", "scribe", "--json"])
            .current_dir(&dir)
            .env("PATH", &path)
            .output()
            .unwrap()
    };

    let first = run();
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let first_err = text(&first.stderr);
    assert!(
        first_err.contains(UNNOTED) && first_err.contains("spool locked"),
        "{first_err}"
    );
    let first: Value = serde_json::from_slice(&first.stdout).unwrap();
    let id = first["filed"][0]["item"]["id"].clone();

    // Table output keeps the definite refusal diagnostic too.
    let tabled = fx
        .cmd(&["inbox", "import", "--from", "scribe", "--format", "table"])
        .current_dir(&dir)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(tabled.status.code(), Some(0), "{}", text(&tabled.stderr));
    let table_out = text(&tabled.stdout);
    assert!(
        table_out.contains("filed before; pickup not noted:") && table_out.contains("spool locked"),
        "{table_out}"
    );
    assert!(
        text(&tabled.stderr).contains(UNNOTED),
        "{}",
        text(&tabled.stderr)
    );

    // The entry is still active and unpicked up, so the next import retries
    // the pickup, is refused again, and files nothing twice.
    let second = run();
    assert_eq!(second.status.code(), Some(0), "{}", text(&second.stderr));
    assert!(
        text(&second.stderr).contains(UNNOTED),
        "{}",
        text(&second.stderr)
    );
    let second: Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(
        (&second["filed"], &second["already"][0]["id"]),
        (&serde_json::json!([]), &id),
        "{second}"
    );
    let calls = std::fs::read_to_string(path_of(&path).join("calls")).unwrap();
    assert_eq!(
        calls
            .matches("entry pickup standard-1 --author canon --json")
            .count(),
        3,
        "{calls}"
    );

    // Once scribe no longer lists the entry as active, no import retries it
    // and none warns about it.
    std::fs::write(
        path_of(&path).join("list.json"),
        r#"{"entries":[],"truncated":false}"#,
    )
    .unwrap();
    let third = run();
    assert_eq!(third.status.code(), Some(0), "{}", text(&third.stderr));
    assert!(
        !text(&third.stderr).contains("pickup not noted"),
        "{}",
        text(&third.stderr)
    );
    let calls = std::fs::read_to_string(path_of(&path).join("calls")).unwrap();
    assert_eq!(
        calls
            .matches("entry pickup standard-1 --author canon --json")
            .count(),
        3,
        "{calls}"
    );
}

/// A cli import whose scribe notes a pickup and loses its reply (malformed
/// JSON, exit 0) reports an unknown outcome across CLI warnings, table
/// output, logs and JSON, without claiming definite failure, and retries
/// without filing twice until scribe confirms.
#[test]
fn a_lost_cli_pickup_reply_reports_unknown_outcome_across_every_surface() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let list = serde_json::json!({
        "entries": [{
            "id": "standard-1",
            "content": "the owner's words",
            "said": "#scribe standard",
            "quote": null,
            "project": "global",
            "cite": {"session": "s-1"},
            "author": {"kind": "user"},
            "action": {"picked_up": false, "past_cancel_window": true}
        }],
        "truncated": false
    });
    let path = fx.fake_scribe(&list);
    let bin_dir = path_of(&path);
    let side_effect = bin_dir.join("pickup-side-effect");
    let flag = bin_dir.join("lose-reply");
    std::fs::write(&flag, "").unwrap();
    std::fs::write(
        bin_dir.join("scribe"),
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {calls:?}\ncase \"$1 $2\" in\n  \"entry list\") cat {list:?} ;;\n  \"entry pickup\")\n    echo noted > {side_effect:?}\n    if [ -e {flag:?} ]; then echo 'not JSON'; exit 0; fi\n    echo '{{}}' ;;\n  *) exit 2 ;;\nesac\n",
            calls = bin_dir.join("calls").display().to_string(),
            list = bin_dir.join("list.json").display().to_string(),
        ),
    )
    .unwrap();

    // First import: fresh entry filed, pickup recorded, reply malformed.
    // Exercise table output and warning logs through the real CLI binary.
    let first_table = fx
        .cmd(&["inbox", "import", "--from", "scribe", "--format", "table"])
        .current_dir(&dir)
        .env("PATH", &path)
        .env("CANON_LOG", "warn")
        .output()
        .unwrap();
    assert_eq!(
        first_table.status.code(),
        Some(0),
        "{}",
        text(&first_table.stderr)
    );
    assert!(side_effect.exists(), "pickup ran before losing its reply");
    let table_out = text(&first_table.stdout);
    let table_err = text(&first_table.stderr);
    assert!(
        table_out.contains("filed; outcome unknown") && table_out.contains("malformed JSON"),
        "{table_out}"
    );
    assert!(
        !table_out.to_lowercase().contains("not noted"),
        "table must not report definite failure: {table_out}"
    );
    assert!(
        table_err.contains("scribe entry standard-1: outcome unknown")
            && table_err.contains("malformed JSON")
            && table_err.contains("scribe pickup outcome unknown"),
        "{table_err}"
    );
    assert!(
        !table_err.to_lowercase().contains("not noted"),
        "stderr must not report definite failure: {table_err}"
    );

    // Second import (still listed as unpicked up): JSON and CLI warnings
    // report the retry on `already` as outcome unknown too.
    let second_json = fx
        .cmd(&["inbox", "import", "--from", "scribe", "--json"])
        .current_dir(&dir)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(
        second_json.status.code(),
        Some(0),
        "{}",
        text(&second_json.stderr)
    );
    let json_err = text(&second_json.stderr);
    assert!(
        json_err.contains("scribe entry standard-1: outcome unknown")
            && json_err.contains("malformed JSON"),
        "{json_err}"
    );
    assert!(
        !json_err.to_lowercase().contains("not noted"),
        "stderr must not report definite failure: {json_err}"
    );
    let payload: Value = serde_json::from_slice(&second_json.stdout).unwrap();
    assert!(payload["filed"].as_array().unwrap().is_empty(), "{payload}");
    let unnoted = payload["already"][0]["unnoted"].as_str().unwrap();
    assert!(
        unnoted.contains("outcome unknown") && unnoted.contains("malformed JSON"),
        "{unnoted}"
    );
    assert!(
        !unnoted.to_lowercase().contains("not noted"),
        "JSON must not report definite failure: {unnoted}"
    );

    // Table output for an `already` entry also reports unknown outcome.
    let third_table = fx
        .cmd(&["inbox", "import", "--from", "scribe", "--format", "table"])
        .current_dir(&dir)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(
        third_table.status.code(),
        Some(0),
        "{}",
        text(&third_table.stderr)
    );
    let third_out = text(&third_table.stdout);
    let third_err = text(&third_table.stderr);
    assert!(
        third_out.contains("filed before; outcome unknown")
            && !third_out.to_lowercase().contains("not noted"),
        "{third_out}"
    );
    assert!(
        third_err.contains("outcome unknown") && !third_err.to_lowercase().contains("not noted"),
        "{third_err}"
    );

    // Default piped/plain output also reports unknown outcome.
    let plain = fx
        .cmd(&["inbox", "import", "--from", "scribe"])
        .current_dir(&dir)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(plain.status.code(), Some(0), "{}", text(&plain.stderr));
    let plain_out = text(&plain.stdout);
    let plain_err = text(&plain.stderr);
    assert!(
        plain_out.contains("filed before; outcome unknown")
            && !plain_out.to_lowercase().contains("not noted"),
        "{plain_out}"
    );
    assert!(
        plain_err.contains("outcome unknown") && !plain_err.to_lowercase().contains("not noted"),
        "{plain_err}"
    );

    // Once scribe replies cleanly, the retry succeeds without filing twice.
    std::fs::remove_file(&flag).unwrap();
    let fourth = fx
        .cmd(&["inbox", "import", "--from", "scribe", "--json"])
        .current_dir(&dir)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(fourth.status.code(), Some(0), "{}", text(&fourth.stderr));
    let fourth_err = text(&fourth.stderr);
    assert!(
        !fourth_err.contains("outcome unknown") && !fourth_err.to_lowercase().contains("not noted"),
        "{fourth_err}"
    );
    let fourth_json: Value = serde_json::from_slice(&fourth.stdout).unwrap();
    assert!(
        fourth_json["already"][0]["unnoted"].is_null(),
        "{fourth_json}"
    );
    let (_, listed) = json(&fx, &dir, &["inbox", "list"]);
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
}

/// A relay list pulled long ago is refused as stale, naming its age, so a
/// caller can tell a relay whose host is off from a broken spool; nothing is
/// filed or queued. A malformed list keeps the unavailable code.
#[test]
fn a_relay_list_older_than_the_limit_is_refused_as_stale() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let relay = relay_spool(&fx);
    let relay_root = relay.to_str().unwrap();
    let list = relay.join("lists/standard.json");
    let fresh = std::fs::read_to_string(&list).unwrap();
    let import = || {
        json(
            &fx,
            &dir,
            &[
                "inbox",
                "import",
                "--from",
                "scribe",
                "--scribe-source",
                "relay",
                "--scribe-root",
                relay_root,
            ],
        )
    };

    std::fs::write(
        &list,
        fresh.replace("2099-01-01T00:00:00Z", "2020-01-01T00:00:00Z"),
    )
    .unwrap();
    let (code, refused) = import();
    assert_eq!(
        (code, &refused["code"]),
        (1, &"scribe_relay_stale".into()),
        "{refused}"
    );
    let message = refused["error"].as_str().unwrap();
    assert!(
        message.contains("lists/standard.json: the snapshot is ")
            && message.contains("d ")
            && message.ends_with(" old, past the 10m limit"),
        "{message}"
    );
    assert!(!relay.join("outbox").exists(), "no pickup was queued");
    let (code, listed) = json(&fx, &dir, &["inbox", "list"]);
    assert_eq!(code, 0, "{listed}");
    assert_eq!(listed["items"], serde_json::json!([]), "nothing was filed");

    std::fs::write(&list, "{").unwrap();
    let (code, refused) = import();
    assert_eq!(
        (code, &refused["code"]),
        (1, &"scribe_relay_unavailable".into()),
        "{refused}"
    );
}

/// Missing, stale, and malformed relay spools print each diagnostic segment
/// once on stderr rather than repeating the inner error chain.
#[test]
fn relay_errors_print_each_diagnostic_segment_once() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let missing = fx.elsewhere("missing-spool");
    let missing_root = missing.to_str().unwrap();

    for use_json in [false, true] {
        let mut args = vec![
            "inbox",
            "import",
            "--from",
            "scribe",
            "--scribe-source",
            "relay",
            "--scribe-root",
            missing_root,
        ];
        if use_json {
            args.push("--json");
        }
        let out = fx
            .cmd(&args)
            .current_dir(&dir)
            .output_with_deadline()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let stderr = text(&out.stderr);
        let msg = if use_json {
            let value: Value = serde_json::from_str(&stderr).unwrap();
            assert_eq!(value["code"], "scribe_relay_unavailable", "{value}");
            value["error"].as_str().unwrap().to_owned()
        } else {
            stderr
        };
        assert_eq!(msg.matches("scribe relay:").count(), 1, "{msg}");
        assert_eq!(
            msg.matches(&format!("spool {missing_root}:")).count(),
            1,
            "{msg}"
        );
        assert_eq!(msg.matches("relay.json: no such file").count(), 1, "{msg}");
    }

    let relay = relay_spool(&fx);
    let relay_root = relay.to_str().unwrap();
    let list = relay.join("lists/standard.json");
    let fresh = std::fs::read_to_string(&list).unwrap();
    std::fs::write(
        &list,
        fresh.replace("2099-01-01T00:00:00Z", "2020-01-01T00:00:00Z"),
    )
    .unwrap();
    for use_json in [false, true] {
        let mut args = vec![
            "inbox",
            "import",
            "--from",
            "scribe",
            "--scribe-source",
            "relay",
            "--scribe-root",
            relay_root,
        ];
        if use_json {
            args.push("--json");
        }
        let out = fx
            .cmd(&args)
            .current_dir(&dir)
            .output_with_deadline()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        let stderr = text(&out.stderr);
        let msg = if use_json {
            let value: Value = serde_json::from_str(&stderr).unwrap();
            assert_eq!(value["code"], "scribe_relay_stale", "{value}");
            value["error"].as_str().unwrap().to_owned()
        } else {
            stderr
        };
        assert_eq!(msg.matches("scribe relay:").count(), 1, "{msg}");
        assert_eq!(
            msg.matches("lists/standard.json: the snapshot is ").count(),
            1,
            "{msg}"
        );
    }

    std::fs::write(&list, "{").unwrap();
    let out = fx
        .cmd(&[
            "inbox",
            "import",
            "--from",
            "scribe",
            "--scribe-source",
            "relay",
            "--scribe-root",
            relay_root,
        ])
        .current_dir(&dir)
        .output_with_deadline()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    assert_eq!(stderr.matches("scribe relay:").count(), 1, "{stderr}");
    assert_eq!(
        stderr.matches("lists/standard.json:").count(),
        1,
        "{stderr}"
    );
}

/// A relay list with a missing entry status stays malformed even when it is
/// old enough to be stale; nothing is filed or queued.
#[test]
fn an_old_relay_list_missing_entry_status_is_unavailable() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let relay = relay_spool(&fx);
    let relay_root = relay.to_str().unwrap();
    let list = relay.join("lists/standard.json");
    let mut snapshot: Value = serde_json::from_slice(&std::fs::read(&list).unwrap()).unwrap();
    snapshot["pulled_at"] = "2020-01-01T00:00:00Z".into();
    snapshot["answer"]["entries"][0]
        .as_object_mut()
        .unwrap()
        .remove("status");
    std::fs::write(&list, snapshot.to_string()).unwrap();

    let (code, refused) = json(
        &fx,
        &dir,
        &[
            "inbox",
            "import",
            "--from",
            "scribe",
            "--scribe-source",
            "relay",
            "--scribe-root",
            relay_root,
        ],
    );
    assert_eq!(
        (code, &refused["code"]),
        (1, &"scribe_relay_unavailable".into()),
        "{refused}"
    );
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("an entry has no status"),
        "{refused}"
    );
    assert!(!relay.join("outbox").exists(), "no pickup was queued");
    let (code, listed) = json(&fx, &dir, &["inbox", "list"]);
    assert_eq!(code, 0, "{listed}");
    assert_eq!(listed["items"], serde_json::json!([]), "nothing was filed");
}

/// A relay import whose outbox cannot take a pickup note warns on each run,
/// queues the note once the outbox takes it, and warns no more.
#[test]
fn a_relay_pickup_that_cannot_be_queued_is_warned_and_retried_by_each_import() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let relay = relay_spool(&fx);
    let outbox = relay.join("outbox");
    std::fs::create_dir_all(&outbox).unwrap();
    // The outbox is still listed, but no note can be written into it.
    std::fs::set_permissions(&outbox, std::fs::Permissions::from_mode(0o500)).unwrap();
    if !directory_mode_binds(&outbox) {
        return;
    }
    let relay_root = relay.to_str().unwrap();
    let run = || {
        fx.cmd(&[
            "inbox",
            "import",
            "--from",
            "scribe",
            "--json",
            "--scribe-source",
            "relay",
            "--scribe-root",
            relay_root,
        ])
        .current_dir(&dir)
        .output()
        .unwrap()
    };

    let first = run();
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    assert!(
        text(&first.stderr).contains(UNNOTED),
        "{}",
        text(&first.stderr)
    );
    let first: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(first["filed"].as_array().unwrap().len(), 1, "{first}");
    let id = first["filed"][0]["item"]["id"].clone();

    let second = run();
    assert_eq!(second.status.code(), Some(0), "{}", text(&second.stderr));
    assert!(
        text(&second.stderr).contains(UNNOTED),
        "{}",
        text(&second.stderr)
    );
    let second: Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(
        (&second["filed"], &second["already"][0]["id"]),
        (&serde_json::json!([]), &id),
        "{second}"
    );
    assert_eq!(
        std::fs::read_dir(&outbox).unwrap().count(),
        0,
        "no note was queued"
    );

    // Once the outbox takes the note, the next import queues it and warns no
    // more.
    std::fs::set_permissions(&outbox, std::fs::Permissions::from_mode(0o700)).unwrap();
    let third = run();
    assert_eq!(third.status.code(), Some(0), "{}", text(&third.stderr));
    assert!(
        !text(&third.stderr).contains("pickup not noted"),
        "{}",
        text(&third.stderr)
    );
    assert_eq!(std::fs::read_dir(&outbox).unwrap().count(), 1);
}

/// Whether mode 0500 on `dir` stops this caller from creating a file in it.
/// A caller that bypasses directory write permission (root, or one holding
/// CAP_DAC_OVERRIDE) writes anyway, so a test needing a refusal skips
/// visibly, naming the capability (STD-04 R8). CI runs as an ordinary user,
/// where a skip is a failure.
fn directory_mode_binds(dir: &Path) -> bool {
    let probe = dir.join("probe");
    if std::fs::write(&probe, "").is_err() {
        return true;
    }
    std::fs::remove_file(&probe).unwrap();
    let reason = concat!(
        "skipped: directory mode 0500 does not stop this caller's writes ",
        "(needs a caller without CAP_DAC_OVERRIDE)",
    );
    assert!(std::env::var_os("CI").is_none(), "{reason}");
    // Bypass libtest's per-test output capture so the successful early return
    // remains visible even without `-- --nocapture`.
    writeln!(std::io::stderr().lock(), "{reason}").unwrap();
    false
}

/// A relay spool holding one fresh list with one active standard entry that
/// no pickup has reached yet.
fn relay_spool(fx: &Fixture) -> PathBuf {
    let relay = fx.elsewhere("relay");
    std::fs::create_dir_all(relay.join("lists")).unwrap();
    std::fs::write(relay.join("relay.json"), r#"{"format":1}"#).unwrap();
    std::fs::write(
        relay.join("lists/standard.json"),
        serde_json::json!({
            "format": 1,
            "tag": "standard",
            "pulled_at": "2099-01-01T00:00:00Z",
            "answer": {
                "entries": [{
                    "id": "standard-1",
                    "status": "active",
                    "content": "the owner's words",
                    "project": "global",
                    "cite": {"session": "s-1"},
                    "author": {"kind": "user"},
                    "action": {"picked_up": false, "past_cancel_window": true}
                }],
                "truncated": false
            }
        })
        .to_string(),
    )
    .unwrap();
    relay
}

/// Rewrite the fake scribe at `path` so every pickup is refused, as a scribe
/// that cannot note one answers.
fn refuse_pickups(path: &std::ffi::OsStr) {
    let dir = path_of(path);
    std::fs::write(
        dir.join("scribe"),
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {calls:?}\ncase \"$1 $2\" in\n  \"entry list\") cat {list:?} ;;\n  \"entry pickup\") echo 'spool locked' >&2; exit 1 ;;\n  *) exit 2 ;;\nesac\n",
            calls = dir.join("calls").display().to_string(),
            list = dir.join("list.json").display().to_string(),
        ),
    )
    .unwrap();
}

/// The fake scribe's directory: the first entry of the PATH it returned.
fn path_of(path: &std::ffi::OsStr) -> PathBuf {
    PathBuf::from(path.to_str().unwrap().split(':').next().unwrap())
}

/// With no `--repo`, the filing directory's name is inferred only when git
/// accepts it as a checkout's root: an empty or invalid `.git` entry and a
/// plain directory leave `repo` unset, as does a `.git` whose `core.worktree`
/// redirects git's toplevel elsewhere, an ordinary or linked checkout root
/// names itself, and an explicit `--repo` wins.
#[test]
fn the_repo_is_inferred_only_for_a_real_checkout_root() {
    let fx = Fixture::new();
    let file = |dir: &PathBuf, extra: &[&str]| {
        let mut args = vec!["gap", "--canon", "example", "--rule", "new", "--text", "x"];
        args.extend_from_slice(extra);
        let (code, item) = json(&fx, dir, &args);
        assert_eq!(code, 0, "{item}");
        item["repo"].clone()
    };
    let marker = fx.elsewhere("marker-only");
    std::fs::create_dir_all(marker.join(".git")).unwrap();
    assert_eq!(file(&marker, &[]), Value::Null, "an empty .git directory");
    let invalid = fx.elsewhere("invalid-file");
    std::fs::create_dir_all(&invalid).unwrap();
    std::fs::write(invalid.join(".git"), "not a gitdir\n").unwrap();
    assert_eq!(file(&invalid, &[]), Value::Null, "an invalid .git file");
    let plain = fx.elsewhere("plain");
    std::fs::create_dir_all(&plain).unwrap();
    assert_eq!(file(&plain, &[]), Value::Null, "a plain directory");
    let redirected = fx.elsewhere("redirected");
    let target = fx.elsewhere("redirect-target");
    std::fs::create_dir_all(&redirected).unwrap();
    std::fs::create_dir_all(&target).unwrap();
    fx.git(&redirected, &["init", "-q"]);
    fx.git(
        &redirected,
        &["config", "core.worktree", target.to_str().unwrap()],
    );
    assert_eq!(
        file(&redirected, &[]),
        Value::Null,
        "a core.worktree that redirects the toplevel"
    );
    let main = fx.elsewhere("ordinary");
    std::fs::create_dir_all(&main).unwrap();
    fx.git(&main, &["init", "-q"]);
    assert_eq!(file(&main, &[]), Value::from("ordinary"), "a checkout root");
    fx.git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let linked = fx.elsewhere("linked");
    fx.git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
        ],
    );
    assert_eq!(file(&linked, &[]), Value::from("linked"), "a linked root");
    assert_eq!(
        file(&marker, &["--repo", "named"]),
        Value::from("named"),
        "an explicit repo wins"
    );
}

/// The inference reads the checkout's physical path as git printed it: a
/// parent whose name is not UTF-8 does not hide a UTF-8 checkout, a checkout
/// whose name ends in a carriage return is still its own root (the inbox
/// then normalizes the label), and a `core.worktree` that redirects to a
/// sibling named only by a trailing newline is not the filing directory.
#[test]
fn the_repo_is_inferred_from_the_physical_checkout_path() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;
    let fx = Fixture::new();
    let file = |dir: &PathBuf| {
        let args = ["gap", "--canon", "example", "--rule", "new", "--text", "x"];
        let (code, item) = json(&fx, dir, &args);
        assert_eq!(code, 0, "{item}");
        item["repo"].clone()
    };
    let init = |dir: &PathBuf| {
        std::fs::create_dir_all(dir).unwrap();
        fx.git(dir, &["init", "-q"]);
    };
    let base = fx.elsewhere("native");
    // APFS refuses a name that is not UTF-8 (EILSEQ), so macOS cannot hold
    // such a parent.
    if !cfg!(target_os = "macos") {
        let odd = base.join(OsStr::from_bytes(b"parent-\xff"));
        let under = odd.join("checkout");
        init(&under);
        assert_eq!(
            file(&under),
            Value::from("checkout"),
            "a checkout below a parent that is not UTF-8"
        );
    }
    let carriage = base.join(OsStr::from_bytes(b"carriage\r"));
    init(&carriage);
    assert_eq!(
        file(&carriage),
        Value::from("carriage"),
        "a checkout whose name ends in a carriage return"
    );
    let filing = base.join("checkout");
    let sibling = base.join(OsStr::from_bytes(b"checkout\n"));
    init(&filing);
    std::fs::create_dir_all(&sibling).unwrap();
    fx.git(
        &filing,
        &["config", "core.worktree", sibling.to_str().unwrap_or("")],
    );
    assert_eq!(
        file(&filing),
        Value::Null,
        "a core.worktree that redirects to a sibling named by a trailing newline"
    );
}

/// Write `[inbox]` config in the fixture's private data directory pointing at
/// `program` with `timeout` seconds and allowed `env_vars`.
fn configure_backend(fx: &Fixture, program: &Path, timeout: u64, env_vars: &[&str]) {
    let data = fx.root();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = data.join("config.toml");
    let env_list: Vec<String> = env_vars.iter().map(|name| format!("{name:?}")).collect();
    std::fs::write(
        &config,
        format!(
            "[inbox]\ncommand = [{:?}]\ntimeout = {timeout}\nenv = [{}]\n",
            program.display().to_string(),
            env_list.join(", "),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// Run `canon <args> --json` in `dir` with `extra_env` under the test child deadline.
fn run_json_with_env(
    fx: &Fixture,
    dir: &Path,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> (i32, Value) {
    let mut full_args = args.to_vec();
    full_args.push("--json");
    let mut command = fx.cmd(&full_args);
    command.current_dir(dir);
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let out = command.output_with_deadline().unwrap();
    let code = out.status.code().unwrap();
    let stream = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    let value = serde_json::from_slice(stream)
        .unwrap_or_else(|_| panic!("{full_args:?}: {}", text(&out.stderr)));
    (code, value)
}

/// Extract the saved diagnostic path reported after `"saved to "` in `message`.
fn extract_saved_path(message: &str) -> PathBuf {
    let after = message
        .split_once("saved to ")
        .unwrap_or_else(|| panic!("expected saved diagnostic path in: {message}"))
        .1;
    let end = after
        .find([';', ']'])
        .unwrap_or_else(|| panic!("expected closing delimiter in: {message}"));
    PathBuf::from(&after[..end])
}

/// Assert that `path` sits physically inside `<root>/diagnostics`, with `0700`
/// directory permissions and `0600` file permissions.
fn assert_private_contained_diagnostic(fx: &Fixture, path: &Path) {
    let diag_dir = fx.root().join("diagnostics");
    let dir_real = std::fs::canonicalize(&diag_dir).unwrap();
    let file_real = std::fs::canonicalize(path).unwrap();
    assert_eq!(
        file_real.parent(),
        Some(dir_real.as_path()),
        "diagnostic must be contained in {}",
        dir_real.display()
    );
    let dir_mode = std::fs::metadata(&diag_dir).unwrap().permissions().mode() & 0o777;
    let file_mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700, "diagnostics directory must be 0700");
    assert_eq!(file_mode, 0o600, "diagnostic file must be 0600");
}

#[test]
fn inbox_backend_diagnostics_mark_and_retain_truncated_output_and_preserve_outcomes() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let state_dir = fx.elsewhere("diag-backend");
    std::fs::create_dir_all(&state_dir).unwrap();
    let program = state_dir.join("backend");
    support::write_executable(
        &program,
        r#"#!/bin/sh
mode=$(cat "$BACKEND_DIR/mode")
cat > "$BACKEND_DIR/last-req"
case "$mode" in
  ok)
    printf '{"items":[]}\n'
    exit 0
    ;;
  short)
    printf 'single short line %s credential\n' "${GITHUB_TOKEN:-none}" >&2
    exit 7
    ;;
  full-line)
    awk 'BEGIN { for (idx = 0; idx < 256; idx++) printf "x"; printf "\n" }' >&2
    exit 7
    ;;
  multiline)
    printf 'first %s credential Bearer authentication\nsecond %s Authorization: Bearer tok123456789\n' "${GITHUB_TOKEN:-none}" "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB" >&2
    exit 7
    ;;
  long-line)
    awk 'BEGIN { for (idx = 0; idx < 400; idx++) printf "x"; printf "\n" }' >&2
    exit 7
    ;;
  overflow)
    printf 'first-within-cap\n' >&2
    awk 'BEGIN {
      for (idx = 0; idx < 1100; idx++) printf "line-%04d-0123456789abcdefghijklmnopqrstuvwxyzABCDEF\n", idx;
      printf "later-line-within-cap\n";
      for (idx = 0; idx < 500; idx++) printf "overflow-%04d-0123456789abcdefghijklmnopqrstuvwxyzAB\n", idx;
      printf "beyond-64kib-cap\n";
    }' >&2
    exit 7
    ;;
  invalid-utf8)
    printf 'bad \377\376 first\nsecond \200 tail\n' >&2
    exit 7
    ;;
  signal-multiline)
    printf 'persisted\n' > "$BACKEND_DIR/add-persisted"
    printf 'sig-first\nsig-second\n' >&2
    kill -TERM "$$"
    ;;
  malformed)
    printf 'not json\n'
    exit 0
    ;;
  oversized-stdout)
    awk 'BEGIN {
      chunk = "";
      for (idx = 0; idx < 1024; idx++) chunk = chunk "a";
      for (idx = 0; idx < 17000; idx++) printf "%s", chunk;
    }'
    exit 0
    ;;
  sleep)
    sleep 5
    ;;
esac
"#,
    );
    configure_backend(&fx, &program, 1, &["BACKEND_DIR", "GITHUB_TOKEN"]);
    let env_dir = state_dir.to_str().unwrap();
    let backend_secret = "hunter2-backend-live-secret";
    let backend_key = "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";
    let backend_env = [
        ("BACKEND_DIR", env_dir),
        ("GITHUB_TOKEN", backend_secret),
        ("OPENAI_API_KEY", "credential"),
    ];
    let set_mode = |mode: &str| std::fs::write(state_dir.join("mode"), mode).unwrap();
    // A writing command, which saves what it shortens, its backend read
    // included.
    let change = fx.elsewhere("change.json");
    let draft = ["inbox", "draft", "1", "--input", change.to_str().unwrap()];

    // 1. Success stays successful and writes no diagnostic file.
    set_mode("ok");
    let (code, ok_out) = run_json_with_env(&fx, &dir, &["inbox", "list"], &backend_env);
    assert_eq!(code, 0, "{ok_out}");
    assert!(!fx.root().join("diagnostics").exists());

    // 2. Complete short single line needs no marker, writes no file, and redacts secrets.
    set_mode("short");
    let (code, short_err) = run_json_with_env(&fx, &dir, &["inbox", "list"], &backend_env);
    assert_eq!(code, 1);
    assert_eq!(short_err["code"], "inbox_backend_failed");
    let short_msg = short_err["error"].as_str().unwrap();
    assert!(
        short_msg.ends_with("status 7: single short line *** credential"),
        "{short_msg}"
    );
    assert!(!short_msg.contains(backend_secret), "{short_msg}");
    assert!(
        !short_msg.contains("shortened") && !short_msg.contains("saved to"),
        "{short_msg}"
    );
    assert!(!fx.root().join("diagnostics").exists());

    // 2b. A line of exactly the preview limit is complete: intact and unsaved.
    set_mode("full-line");
    let (code, full_err) = run_json_with_env(&fx, &dir, &["inbox", "list"], &backend_env);
    assert_eq!(code, 1);
    let full_msg = full_err["error"].as_str().unwrap();
    assert!(
        full_msg.ends_with(&format!("status 7: {}", "x".repeat(256))),
        "{full_msg}"
    );
    assert!(!fx.root().join("diagnostics").exists());

    // 3. Multiline nonzero failure (F2026-12-043) marks shortening, redacts, and saves.
    set_mode("multiline");
    let (code, multi_err) = run_json_with_env(&fx, &dir, &draft, &backend_env);
    assert_eq!(code, 1);
    assert_eq!(multi_err["code"], "inbox_backend_failed");
    let multi_msg = multi_err["error"].as_str().unwrap();
    assert!(
        multi_msg.contains("status 7: first *** credential Bearer authentication ["),
        "{multi_msg}"
    );
    assert!(
        multi_msg.contains("stderr shortened for display"),
        "{multi_msg}"
    );
    assert!(!multi_msg.contains("exceeded 64 KiB"), "{multi_msg}");
    assert!(!multi_msg.contains("second"), "{multi_msg}");
    assert!(!multi_msg.contains(backend_secret), "{multi_msg}");
    assert!(!multi_msg.contains(backend_key), "{multi_msg}");
    let multi_path = extract_saved_path(multi_msg);
    assert_private_contained_diagnostic(&fx, &multi_path);
    let multi_saved = std::fs::read_to_string(&multi_path).unwrap();
    assert!(
        multi_saved.contains("capture_overflow: false"),
        "{multi_saved}"
    );
    assert!(!multi_saved.contains(backend_secret), "{multi_saved}");
    assert!(!multi_saved.contains(backend_key), "{multi_saved}");
    assert!(!multi_saved.contains("tok123456789"), "{multi_saved}");
    assert!(
        multi_saved.contains(
            "first *** credential Bearer authentication\nsecond *** Authorization: Bearer ***\n"
        ),
        "{multi_saved}"
    );

    // 3b. A file canon did not write, named like a diagnostic, is kept, and the
    // retention problem is reported beside the saved path and the child's own
    // failure (STD-03 R29).
    let note = fx
        .root()
        .join("diagnostics")
        .join("20200101T000000-000000000Z-scribe-123-0000.log");
    std::fs::write(&note, b"operator note").unwrap();
    std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (code, kept_err) = run_json_with_env(&fx, &dir, &draft, &backend_env);
    assert_eq!(code, 1);
    assert_eq!(kept_err["code"], "inbox_backend_failed");
    let kept_msg = kept_err["error"].as_str().unwrap();
    assert!(kept_msg.contains("status 7: first"), "{kept_msg}");
    assert!(
        kept_msg.contains(
            "; retention: 1 file(s) with a diagnostic name that canon did not record were kept"
        ),
        "{kept_msg}"
    );
    assert_private_contained_diagnostic(&fx, &extract_saved_path(kept_msg));
    assert_eq!(std::fs::read(&note).unwrap(), b"operator note");
    std::fs::remove_file(&note).unwrap();

    // 4. Explicit nonzero rejection on `add` with multiline stderr remains inbox_backend_failed.
    let (code, add_reject) = run_json_with_env(
        &fx,
        &dir,
        &["gap", "--rule", "new", "--text", "explicit reject"],
        &[("BACKEND_DIR", env_dir)],
    );
    assert_eq!(code, 1);
    assert_eq!(add_reject["code"], "inbox_backend_failed");
    assert!(
        add_reject["error"]
            .as_str()
            .unwrap()
            .contains("stderr shortened for display"),
        "{add_reject}"
    );

    // 5. Single long line within 64 KiB is shortened and saved whole.
    set_mode("long-line");
    let (code, long_err) = run_json_with_env(&fx, &dir, &draft, &[("BACKEND_DIR", env_dir)]);
    assert_eq!(code, 1);
    let long_msg = long_err["error"].as_str().unwrap();
    // The preview limit counts the ellipsis.
    assert!(
        long_msg.contains(&format!(
            "status 7: {}… [stderr shortened for display;",
            "x".repeat(255)
        )),
        "{long_msg}"
    );
    let long_path = extract_saved_path(long_msg);
    let long_saved = std::fs::read_to_string(&long_path).unwrap();
    assert!(long_saved.contains(&"x".repeat(400)), "{long_saved}");

    // 6. Cap overflow (> 64 KiB) drains concurrently, distinguishes capture overflow,
    //    never implies bytes beyond the cap were saved, and retains later lines within the cap.
    set_mode("overflow");
    let (code, over_err) = run_json_with_env(&fx, &dir, &draft, &[("BACKEND_DIR", env_dir)]);
    assert_eq!(code, 1);
    assert_eq!(over_err["code"], "inbox_backend_failed");
    let over_msg = over_err["error"].as_str().unwrap();
    assert!(
        over_msg.contains("stderr exceeded 64 KiB capture cap and was shortened for display"),
        "{over_msg}"
    );
    assert!(
        over_msg.contains("captured 64 KiB prefix saved to "),
        "{over_msg}"
    );
    assert!(
        over_msg.contains("bytes beyond cap were discarded"),
        "{over_msg}"
    );
    assert!(!over_msg.contains("full captured stderr"), "{over_msg}");
    let over_path = extract_saved_path(over_msg);
    assert_private_contained_diagnostic(&fx, &over_path);
    let over_saved = std::fs::read_to_string(&over_path).unwrap();
    assert!(
        over_saved.contains("capture_overflow: true"),
        "{over_saved}"
    );
    assert!(over_saved.contains("first-within-cap"), "{over_saved}");
    assert!(over_saved.contains("later-line-within-cap"), "{over_saved}");
    assert!(
        !over_saved.contains("beyond-64kib-cap"),
        "must not exceed 64 KiB cap"
    );

    // 7. Invalid UTF-8 bytes in stderr decode lossily into both error and durable file.
    set_mode("invalid-utf8");
    let (code, utf8_err) = run_json_with_env(&fx, &dir, &draft, &[("BACKEND_DIR", env_dir)]);
    assert_eq!(code, 1);
    let utf8_msg = utf8_err["error"].as_str().unwrap();
    assert!(
        utf8_msg.contains("bad \u{FFFD}\u{FFFD} first"),
        "{utf8_msg}"
    );
    let utf8_path = extract_saved_path(utf8_msg);
    let utf8_saved = std::fs::read_to_string(&utf8_path).unwrap();
    assert!(
        utf8_saved.contains("bad \u{FFFD}\u{FFFD} first\nsecond \u{FFFD} tail\n"),
        "{utf8_saved}"
    );

    // 8. Signal following a persisted add stays outcome unknown and saves truncated stderr.
    set_mode("signal-multiline");
    let (code, sig_err) = run_json_with_env(
        &fx,
        &dir,
        &["gap", "--rule", "new", "--text", "signaled after write"],
        &[("BACKEND_DIR", env_dir)],
    );
    assert_eq!(code, 1);
    assert_eq!(sig_err["code"], "inbox_backend_outcome_unknown");
    let sig_msg = sig_err["error"].as_str().unwrap();
    assert!(
        sig_msg.contains("exited with a signal: sig-first ["),
        "{sig_msg}"
    );
    assert!(
        sig_msg.contains("run `canon inbox list` before filing it again"),
        "{sig_msg}"
    );
    assert_eq!(
        std::fs::read_to_string(state_dir.join("add-persisted")).unwrap(),
        "persisted\n"
    );
    let sig_path = extract_saved_path(sig_msg);
    assert_private_contained_diagnostic(&fx, &sig_path);
    let sig_saved = std::fs::read_to_string(&sig_path).unwrap();
    assert!(sig_saved.contains("sig-first\nsig-second\n"), "{sig_saved}");

    // 9. Malformed JSON and oversized stdout (> 16 MiB) still fail.
    set_mode("malformed");
    let (code, mal_err) =
        run_json_with_env(&fx, &dir, &["inbox", "list"], &[("BACKEND_DIR", env_dir)]);
    assert_eq!(code, 1);
    assert_eq!(mal_err["code"], "inbox_backend_failed");
    assert!(
        mal_err["error"]
            .as_str()
            .unwrap()
            .contains("malformed JSON"),
        "{mal_err}"
    );

    set_mode("oversized-stdout");
    let (code, big_err) =
        run_json_with_env(&fx, &dir, &["inbox", "list"], &[("BACKEND_DIR", env_dir)]);
    assert_eq!(code, 1);
    assert_eq!(big_err["code"], "inbox_backend_failed");
    assert!(
        big_err["error"]
            .as_str()
            .unwrap()
            .contains("answered more than 16777216 bytes"),
        "{big_err}"
    );

    // 10. Deadlines are retained for both reads (timeout) and adds (outcome unknown).
    set_mode("sleep");
    let (code, slow_list) =
        run_json_with_env(&fx, &dir, &["inbox", "list"], &[("BACKEND_DIR", env_dir)]);
    assert_eq!(code, 1);
    assert_eq!(slow_list["code"], "inbox_backend_timeout");
    let (code, slow_add) = run_json_with_env(
        &fx,
        &dir,
        &["gap", "--rule", "new", "--text", "slow add"],
        &[("BACKEND_DIR", env_dir)],
    );
    assert_eq!(code, 1);
    assert_eq!(slow_add["code"], "inbox_backend_outcome_unknown");
}

#[test]
fn scribe_diagnostics_mark_retain_redact_and_preserve_pickup_outcomes() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let scribe_dir = fx.elsewhere("diag-scribe");
    std::fs::create_dir_all(&scribe_dir).unwrap();
    let program = scribe_dir.join("scribe");
    let secret = "hunter2-scribe-live-token";
    let key = "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";
    support::write_executable(
        &program,
        format!(
            r#"#!/bin/sh
case "$1" in --root=*) SCRIBE_ROOT="${{1#--root=}}"; shift ;; esac
mode=$(cat "$SCRIBE_ROOT/mode")
case "$1 $2" in
  "entry list")
    case "$mode" in
      ok|pickup-signal-multiline)
        cat "$SCRIBE_ROOT/list.json"
        exit 0
        ;;
      short)
        printf 'short scribe failure\n' >&2
        exit 2
        ;;
      multiline-secret)
        printf 'scribe first {secret} credential Bearer authentication\nscribe second {key} Authorization: Bearer bearer99999\n' >&2
        exit 2
        ;;
      overflow)
        printf 'scribe-overflow-head\n' >&2
        awk 'BEGIN {{
          for (idx = 0; idx < 1100; idx++) printf "scribe-%04d-0123456789abcdefghijklmnopqrstuvwxyzABCD\n", idx;
          printf "scribe-later-in-cap\n";
          for (idx = 0; idx < 500; idx++) printf "scribe-over-%04d-0123456789abcdefghijklmnopqrstuvwxyz\n", idx;
          printf "scribe-beyond-cap\n";
        }}' >&2
        exit 2
        ;;
      invalid-utf8)
        printf 'scribe \377 line1\nscribe \200 line2\n' >&2
        exit 2
        ;;
      malformed)
        printf 'not json\n'
        exit 0
        ;;
      oversized-stdout)
        awk 'BEGIN {{
          chunk = "";
          for (idx = 0; idx < 1024; idx++) chunk = chunk "a";
          for (idx = 0; idx < 17000; idx++) printf "%s", chunk;
        }}'
        exit 0
        ;;
    esac
    ;;
  "entry pickup")
    if [ "$mode" = "pickup-signal-multiline" ]; then
      printf 'noted\n' > "$SCRIBE_ROOT/pickup-persisted"
      printf 'pickup-first {secret}\npickup-second {key}\n' >&2
      kill -TERM "$$"
    fi
    printf '{{"entry":"ok"}}\n'
    exit 0
    ;;
esac
"#
        ),
    );
    let listing = serde_json::json!({
        "entries": [{
            "id": "standard-1",
            "tag": "standard",
            "status": "active",
            "project": "canon",
            "content": "keep diagnostics bounded",
            "said": "#scribe standard",
            "quote": null,
            "cite": {"session": "s-1", "line": 1},
            "author": {"kind": "user", "name": "owner"},
            "action": {"picked_up": false, "pickups": [], "past_cancel_window": true},
            "window": null
        }],
        "total": 1,
        "truncated": false
    });
    std::fs::write(scribe_dir.join("list.json"), listing.to_string()).unwrap();

    let program_arg = program.to_str().unwrap();
    let root_arg = scribe_dir.to_str().unwrap();
    let set_mode = |mode: &str| std::fs::write(scribe_dir.join("mode"), mode).unwrap();
    let run_import = |extra_env: &[(&str, &str)]| {
        run_json_with_env(
            &fx,
            &dir,
            &[
                "inbox",
                "import",
                "--from",
                "scribe",
                "--scribe-program",
                program_arg,
                "--scribe-root",
                root_arg,
            ],
            extra_env,
        )
    };
    let secret_env = [
        ("SCRIBE_ROOT", root_arg),
        ("GITHUB_TOKEN", secret),
        ("OPENAI_API_KEY", "credential"),
    ];

    // 1. Complete short single line needs no marker and writes no durable file.
    set_mode("short");
    let (code, short_err) = run_import(&secret_env);
    assert_eq!(code, 1);
    assert_eq!(short_err["code"], "scribe_failed");
    let short_msg = short_err["error"].as_str().unwrap();
    assert!(
        short_msg.ends_with("status 2: short scribe failure"),
        "{short_msg}"
    );
    assert!(!short_msg.contains("saved to"), "{short_msg}");
    assert!(!fx.root().join("diagnostics").exists());

    // 2. Multiline failure masks secrets in both public and durable text, keeping ordinary words.
    set_mode("multiline-secret");
    let (code, multi_err) = run_import(&secret_env);
    assert_eq!(code, 1);
    assert_eq!(multi_err["code"], "scribe_failed");
    let multi_msg = multi_err["error"].as_str().unwrap();
    assert!(
        multi_msg.contains("stderr shortened for display"),
        "{multi_msg}"
    );
    assert!(
        !multi_msg.contains(secret) && !multi_msg.contains(key),
        "{multi_msg}"
    );
    assert!(multi_msg.contains("credential"), "{multi_msg}");
    assert!(multi_msg.contains("Bearer authentication"), "{multi_msg}");
    let multi_path = extract_saved_path(multi_msg);
    assert_private_contained_diagnostic(&fx, &multi_path);
    let multi_saved = std::fs::read_to_string(&multi_path).unwrap();
    assert!(
        !multi_saved.contains(secret) && !multi_saved.contains(key),
        "{multi_saved}"
    );
    assert!(!multi_saved.contains("bearer99999"), "{multi_saved}");
    assert!(
        multi_saved.contains("scribe second *** Authorization: Bearer ***"),
        "{multi_saved}"
    );
    assert!(multi_saved.contains("credential"), "{multi_saved}");
    assert!(
        multi_saved.contains("Bearer authentication"),
        "{multi_saved}"
    );

    // 3. Cap overflow (> 64 KiB) distinguishes capture overflow and saves 64 KiB prefix.
    set_mode("overflow");
    let (code, over_err) = run_import(&secret_env);
    assert_eq!(code, 1);
    assert_eq!(over_err["code"], "scribe_failed");
    let over_msg = over_err["error"].as_str().unwrap();
    assert!(
        over_msg.contains("stderr exceeded 64 KiB capture cap"),
        "{over_msg}"
    );
    assert!(
        over_msg.contains("bytes beyond cap were discarded"),
        "{over_msg}"
    );
    assert!(!over_msg.contains("full captured stderr"), "{over_msg}");
    let over_path = extract_saved_path(over_msg);
    let over_saved = std::fs::read_to_string(&over_path).unwrap();
    assert!(over_saved.contains("scribe-later-in-cap"), "{over_saved}");
    assert!(!over_saved.contains("scribe-beyond-cap"), "{over_saved}");

    // 4. Invalid UTF-8 in Scribe stderr decodes cleanly.
    set_mode("invalid-utf8");
    let (code, utf8_err) = run_import(&secret_env);
    assert_eq!(code, 1);
    let utf8_msg = utf8_err["error"].as_str().unwrap();
    assert!(utf8_msg.contains("scribe \u{FFFD} line1"), "{utf8_msg}");
    let utf8_path = extract_saved_path(utf8_msg);
    let utf8_saved = std::fs::read_to_string(&utf8_path).unwrap();
    assert!(
        utf8_saved.contains("scribe \u{FFFD} line1\nscribe \u{FFFD} line2\n"),
        "{utf8_saved}"
    );

    // 5. Malformed and oversized Scribe stdout still fail.
    set_mode("malformed");
    let (code, mal_err) = run_import(&secret_env);
    assert_eq!(code, 1);
    assert_eq!(mal_err["code"], "scribe_failed");
    assert!(
        mal_err["error"]
            .as_str()
            .unwrap()
            .contains("malformed JSON"),
        "{mal_err}"
    );

    set_mode("oversized-stdout");
    let (code, big_err) = run_import(&secret_env);
    assert_eq!(code, 1);
    assert_eq!(big_err["code"], "scribe_failed");
    assert!(
        big_err["error"]
            .as_str()
            .unwrap()
            .contains("answered more than 16777216 bytes"),
        "{big_err}"
    );

    // 6. Signaled pickup after side effect stays outcome unknown, redacts and saves stderr.
    set_mode("pickup-signal-multiline");
    let (code, imported) = run_import(&secret_env);
    assert_eq!(code, 0, "{imported}");
    let unnoted = imported["filed"][0]["unnoted"].as_str().unwrap();
    assert!(unnoted.contains("outcome unknown"), "{unnoted}");
    assert!(
        unnoted.contains("exited with a signal: pickup-first *** ["),
        "{unnoted}"
    );
    assert!(
        !unnoted.contains(secret) && !unnoted.contains(key),
        "{unnoted}"
    );
    let pickup_path = extract_saved_path(unnoted);
    assert_private_contained_diagnostic(&fx, &pickup_path);
    let pickup_saved = std::fs::read_to_string(&pickup_path).unwrap();
    assert!(
        pickup_saved.contains("pickup-first ***\npickup-second ***\n"),
        "{pickup_saved}"
    );
    assert_eq!(
        std::fs::read_to_string(scribe_dir.join("pickup-persisted")).unwrap(),
        "noted\n"
    );

    // 7. Clean Scribe import still succeeds.
    set_mode("ok");
    let (code, ok_import) = run_import(&secret_env);
    assert_eq!(code, 0, "{ok_import}");
    assert_eq!(ok_import["already"][0]["unnoted"], Value::Null);
}

/// Every entry beneath `dir`, by path: its mode, and a file's bytes.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (u32, Option<Vec<u8>>)> {
    let mut found = BTreeMap::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(path) = left.pop() {
        let meta = std::fs::symlink_metadata(&path).unwrap();
        let bytes = if meta.is_dir() {
            left.extend(
                std::fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            None
        } else {
            Some(std::fs::read(&path).unwrap())
        };
        found.insert(path, (meta.permissions().mode(), bytes));
    }
    found
}

/// Give the data directory and its `config.toml` these modes.
fn data_modes(fx: &Fixture, dir: u32, config: u32) {
    let root = fx.root();
    std::fs::set_permissions(
        root.join("config.toml"),
        std::fs::Permissions::from_mode(config),
    )
    .unwrap();
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(dir)).unwrap();
}

#[test]
fn reading_commands_save_no_diagnostic_and_change_nothing_in_the_data_directory() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let backend = fx.elsewhere("read-backend");
    support::write_executable(
        &backend,
        "#!/bin/sh\ncat >/dev/null\ncat \"$0.stderr\" >&2\nexit 7\n",
    );
    configure_backend(&fx, &backend, 30, &[]);
    let before = snapshot(&fx.root());

    let cases = [
        (
            "multiple lines",
            "first ghp_0123456789abcdefghijklmnopqrstuvwxyzAB\nsecond\n".to_owned(),
            "first ***".to_owned(),
            "stderr shortened for display",
        ),
        (
            "a long line",
            "x".repeat(400),
            format!("{}…", "x".repeat(255)),
            "stderr shortened for display",
        ),
        (
            "over the capture cap",
            "y\n".repeat(40_000),
            "y".to_owned(),
            "stderr exceeded 64 KiB capture cap and was shortened for display",
        ),
    ];
    for (case, stderr, preview, label) in cases {
        std::fs::write(fx.elsewhere("read-backend.stderr"), stderr).unwrap();
        let want = format!(
            ": {preview} [{label}; the rest was not saved because this command only reads]"
        );
        let results = [(0o700, 0o600), (0o500, 0o400)].map(|(dir_mode, config_mode)| {
            data_modes(&fx, dir_mode, config_mode);
            let commands = [&["inbox", "list"][..], &["inbox", "show", "1"]];
            let errors = commands.map(|args| {
                let (code, value) = run_json_with_env(&fx, &dir, args, &[]);
                assert_eq!(code, 1, "{case} {args:?}: {value}");
                assert_eq!(value["code"], "inbox_backend_failed", "{case} {args:?}");
                let message = value["error"].as_str().unwrap();
                assert!(message.ends_with(&want), "{case} {args:?}: {message}");
                value
            });
            let (code, status) = run_json_with_env(&fx, &dir, &["status"], &[]);
            assert_eq!(code, 0, "{case}: {status}");
            assert_eq!(status["inbox"]["error"], "inbox_backend_failed", "{case}");
            data_modes(&fx, 0o700, 0o600);
            assert_eq!(snapshot(&fx.root()), before, "{case}, mode {dir_mode:o}");
            (errors, status)
        });
        assert_eq!(results[0], results[1], "{case}: read-only changes a result");
    }
}

#[test]
fn unsafe_diagnostic_destinations_refuse_writes_without_hiding_the_original_failure() {
    let fx = Fixture::new();
    let dir = canon(&fx);
    let backend = fx.elsewhere("unsafe-dest-backend");
    support::write_executable(
        &backend,
        "#!/bin/sh\ncat >/dev/null\nprintf 'orig-first\norig-second\n' >&2\nexit 7\n",
    );
    configure_backend(&fx, &backend, 30, &[]);
    let gap = ["gap", "--rule", "new", "--text", "unsaved"];

    let diag_dir = fx.root().join("diagnostics");
    let outside = fx.elsewhere("outside-target");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o700)).unwrap();

    // 1. Symlink at <root>/diagnostics is refused; outside stays empty and original error stands.
    std::os::unix::fs::symlink(&outside, &diag_dir).unwrap();
    let (code, sym_err) = run_json_with_env(&fx, &dir, &gap, &[]);
    assert_eq!(code, 1);
    assert_eq!(sym_err["code"], "inbox_backend_failed");
    let sym_msg = sym_err["error"].as_str().unwrap();
    assert!(sym_msg.contains("status 7: orig-first ["), "{sym_msg}");
    assert!(
        sym_msg.contains("stderr shortened for display"),
        "{sym_msg}"
    );
    assert!(
        sym_msg.contains("failed to save captured stderr"),
        "{sym_msg}"
    );
    assert!(
        !sym_msg.contains("saved to"),
        "must not claim a saved copy: {sym_msg}"
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    std::fs::remove_file(&diag_dir).unwrap();

    // 2. Group/world-readable <root>/diagnostics (0755) is refused without writing into it.
    std::fs::create_dir(&diag_dir).unwrap();
    std::fs::set_permissions(&diag_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, perm_err) = run_json_with_env(&fx, &dir, &gap, &[]);
    assert_eq!(code, 1);
    assert_eq!(perm_err["code"], "inbox_backend_failed");
    let perm_msg = perm_err["error"].as_str().unwrap();
    assert!(perm_msg.contains("status 7: orig-first ["), "{perm_msg}");
    assert!(
        perm_msg.contains("failed to save captured stderr"),
        "{perm_msg}"
    );
    assert!(!perm_msg.contains("saved to"), "{perm_msg}");
    assert_eq!(std::fs::read_dir(&diag_dir).unwrap().count(), 0);
    std::fs::remove_dir(&diag_dir).unwrap();

    // 3. Regular file occupying <root>/diagnostics refuses Scribe diagnostic persistence cleanly.
    std::fs::write(&diag_dir, b"occupied").unwrap();
    std::fs::set_permissions(&diag_dir, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (code, scribe_err) = run_json_with_env(
        &fx,
        &dir,
        &[
            "inbox",
            "import",
            "--from",
            "scribe",
            "--scribe-program",
            backend.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 1);
    assert_eq!(scribe_err["code"], "scribe_failed");
    let scribe_msg = scribe_err["error"].as_str().unwrap();
    assert!(
        scribe_msg.contains("status 7: orig-first ["),
        "{scribe_msg}"
    );
    assert!(
        scribe_msg.contains("failed to save captured stderr"),
        "{scribe_msg}"
    );
    assert!(!scribe_msg.contains("saved to"), "{scribe_msg}");
    assert_eq!(std::fs::read(&diag_dir).unwrap(), b"occupied");
}
