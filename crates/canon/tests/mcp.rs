//! The MCP surface (`canon mcp`), driven in-process through the kit's
//! harness over the public `canon::mcp_server`, and once through the
//! built binary.
//!
//! With a second surface, STD-01's derivation rules apply as tests: every
//! command is a tool and each tool's parameters are its command's arguments
//! (R25, R36), a tool returns what `--json` prints (R6, R10), `tools/list`
//! is a golden with the update switch (R24), and a mutating call is audited
//! under the surface that made it.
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
    reason = "a test runs the built binary and reads the audit log back"
)]

mod support;

use canon_core::Env;
use cw_mcp::testing::{Harness, PROTOCOL_VERSION};
use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::Write;
use std::process::Stdio;
use support::{ChildGuard, Fixture};

/// The client name each session's handshake sends.
const CLIENT: &str = "test-client";

/// A session against the fixture's data directory, after the handshake.
struct Session {
    harness: Harness,
    next_id: u64,
}

impl Session {
    fn start(fx: &Fixture) -> Self {
        let home = fx.home();
        let env = Env::from_vars([("HOME", home.as_os_str())]);
        let runtime = canon_core::start(&env, Some(&fx.root())).unwrap();
        let mut harness = Harness::start(canon::mcp_server(runtime).unwrap()).unwrap();
        harness.initialize(CLIENT).unwrap();
        Self {
            harness,
            next_id: 2,
        }
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let reply = self
            .harness
            .request(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    /// `tools/call`: the result, or the JSON-RPC error.
    fn call(&mut self, name: &str, arguments: &Value) -> Value {
        let reply = self.request("tools/call", &json!({"name": name, "arguments": arguments}));
        reply.get("result").cloned().unwrap_or(reply)
    }

    /// `tools/call`, as the line the server wrote.
    fn call_line(&mut self, name: &str, arguments: &Value) -> String {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments},
        });
        self.harness.send(&message.to_string()).unwrap();
        self.harness.receive_line().unwrap()
    }

    fn tools(&mut self) -> Value {
        self.request("tools/list", &json!({}))["result"]["tools"].clone()
    }

    fn close(self) {
        self.harness.close().unwrap().unwrap();
    }
}

#[test]
fn status_returns_what_json_prints() {
    // STD-01 R6, R10.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let result = session.call("status", &json!({}));
    assert_eq!(structured(&result), cli_json(&fx, &["status"]));
    session.close();
}

#[test]
fn every_command_is_a_tool_whose_parameters_are_its_arguments() {
    // STD-01 R25, R36: the tool list is derived from the command tree.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let tools = session.tools();
    session.close();
    let advertised: BTreeSet<(String, BTreeSet<String>)> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| {
            let properties = tool["inputSchema"]["properties"]
                .as_object()
                .map(|properties| properties.keys().cloned().collect())
                .unwrap_or_default();
            (tool["name"].as_str().unwrap().to_owned(), properties)
        })
        .collect();
    let declared: BTreeSet<(String, BTreeSet<String>)> = canon::every_command()
        .into_iter()
        .filter(|(path, cmd)| {
            path != "canon" && path != "canon mcp" && cmd.get_subcommands().next().is_none()
        })
        .map(|(path, cmd)| {
            let name = path.trim_start_matches("canon ").replace(' ', "_");
            let arguments = cmd
                .get_arguments()
                .filter(|arg| !arg.is_global_set())
                .map(|arg| arg.get_id().to_string())
                .filter(|id| id != "help" && id != "version")
                .collect();
            (name, arguments)
        })
        .collect();
    assert_eq!(advertised, declared);
}

#[test]
fn tools_list_matches_its_golden() {
    // STD-01 R24: `make goldens UPDATE=1` rewrites it.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let tools = session.tools();
    session.close();
    let goldens = Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    let rendered = format!("{}\n", serde_json::to_string_pretty(&tools).unwrap());
    if let Err(err) = goldens.check("mcp/tools-list.json", &rendered) {
        panic!("{err}\n\nIf the change is intended: make goldens UPDATE=1, then review the diff.");
    }
}

#[test]
fn a_call_the_server_cannot_route_runs_nothing() {
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let reply = session.call("status", &json!({"root": "/elsewhere"}));
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    session.close();
}

#[test]
fn the_binary_serves_until_its_input_closes() {
    let fx = Fixture::new();
    let mut child = ChildGuard::new(
        fx.cmd(&["mcp"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": CLIENT, "version": "0"},
        },
    });
    let mut stdin = child.child().stdin.take().unwrap();
    writeln!(stdin, "{initialize}").unwrap();
    let line = child.read_line();
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["result"]["serverInfo"]["name"], "canon", "{reply}");
    drop(stdin);
    let out = child.finish();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
}

#[test]
fn note_list_and_show_return_what_json_prints() {
    // STD-01 R6, R10: the list is the envelope, an object, so it is not
    // wrapped.
    let fx = Fixture::new();
    fx.seed();
    let mut session = Session::start(&fx);
    let listed = session.call("note_list", &json!({}));
    assert_eq!(structured(&listed), cli_json(&fx, &["note", "list"]));
    assert!(
        structured(&listed)["notes"][2].get("body").is_none(),
        "compact default omits body: {listed}"
    );
    let with_body = session.call("note_list", &json!({"include_body": true}));
    assert_eq!(
        structured(&with_body),
        cli_json(&fx, &["note", "list", "--include-body"])
    );
    assert_eq!(
        structured(&with_body)["notes"][2]["body"],
        "An article\nwith two lines"
    );
    let filtered = session.call("note_list", &json!({"tag": "work", "limit": 1}));
    assert_eq!(
        structured(&filtered),
        cli_json(&fx, &["note", "list", "--tag", "work", "--limit", "1"])
    );
    let all = session.call("note_list", &json!({"all": true}));
    assert_eq!(structured(&all), cli_json(&fx, &["note", "list", "--all"]));
    let shown = session.call("note_show", &json!({"id": 3}));
    assert_eq!(structured(&shown), cli_json(&fx, &["note", "show", "3"]));
    session.close();
}

#[test]
fn note_list_bounds_default_and_rejects_limit_with_all() {
    let fx = Fixture::new();
    let total = canon_core::app::note::DEFAULT_LIMIT + 5;
    support::write_store(&fx.root(), total);
    let mut session = Session::start(&fx);

    let default_list = structured(&session.call("note_list", &json!({})));
    assert_eq!(
        default_list["notes"].as_array().map(Vec::len),
        Some(canon_core::app::note::DEFAULT_LIMIT)
    );
    assert_eq!(default_list["total"], total);
    assert_eq!(default_list["truncated"], true);

    let all_list = structured(&session.call("note_list", &json!({"all": true})));
    assert_eq!(all_list["notes"].as_array().map(Vec::len), Some(total));
    assert_eq!(all_list["truncated"], false);

    let conflict = session.call("note_list", &json!({"limit": 5, "all": true}));
    assert_eq!(conflict["isError"], json!(true), "{conflict}");
    assert_eq!(conflict["structuredContent"]["code"], "usage_error");
    session.close();
}

#[test]
fn reading_tools_change_no_file_and_a_write_follows_in_the_same_session() {
    // STD-01 R31 through the tools: one server process reads, then writes.
    let fx = Fixture::new();
    fx.seed();
    let before = support::state_of(&fx.root());
    let mut session = Session::start(&fx);
    for (tool, arguments) in [
        ("status", json!({})),
        ("note_list", json!({})),
        ("note_show", json!({"id": 1})),
    ] {
        structured(&session.call(tool, &arguments));
        assert_eq!(
            support::state_of(&fx.root()),
            before,
            "{tool} changed the data directory"
        );
    }
    // SQLite maps the index once per process, so a read that left its
    // mapping read-only would make this write fail.
    let added = session.call("note_add", &json!({"title": "After the reads"}));
    assert_eq!(structured(&added)["id"], 4);
    assert_eq!(
        structured(&session.call("note_list", &json!({})))["total"],
        4
    );
    session.close();
}

#[test]
fn a_reading_tool_refuses_a_store_without_its_wal_or_shm_and_a_write_repairs_it() {
    let fx = Fixture::new();
    fx.seed();
    support::drop_sidecars(&fx.root());
    let before = support::state_of(&fx.root());
    let mut session = Session::start(&fx);
    for (tool, arguments) in [
        ("status", json!({})),
        ("note_list", json!({})),
        ("note_show", json!({"id": 1})),
    ] {
        let refused = session.call(tool, &arguments);
        assert_eq!(refused["isError"], json!(true), "{tool}: {refused}");
        assert_eq!(
            refused["structuredContent"]["code"],
            "store_wal_unavailable"
        );
        assert_eq!(refused["structuredContent"]["kind"], "refused");
        assert_eq!(support::state_of(&fx.root()), before, "{tool} wrote");
    }
    structured(&session.call("note_add", &json!({"title": "Repairs the store"})));
    assert_eq!(
        structured(&session.call("note_list", &json!({})))["total"],
        4
    );
    session.close();
}

#[test]
fn note_add_returns_the_note_json_prints_and_is_audited_as_mcp() {
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let added = session.call(
        "note_add",
        &json!({"title": "From a tool", "tags": ["agent"], "priority": "high"}),
    );
    let note = structured(&added);
    session.close();
    let id = note["id"].to_string();
    assert_eq!(note, cli_json(&fx, &["note", "show", &id]));
    // The audit line names the surface and the client (read back).
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["surface"], "mcp", "{line}");
    assert_eq!(line["self_reported_actor"], CLIENT, "{line}");
    assert_eq!(line["target"], id.as_str(), "{line}");
}

#[test]
fn a_failing_call_is_a_tool_error_with_the_templates_code() {
    // STD-01 R19: the same code the command line reports.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let missing = session.call("note_show", &json!({"id": 9}));
    assert_eq!(missing["isError"], json!(true), "{missing}");
    assert_eq!(missing["structuredContent"]["code"], "note_not_found");
    assert_eq!(missing["structuredContent"]["kind"], "not_found");
    let cli = fx.run(&["note", "show", "9", "--json"]);
    let cli: Value = serde_json::from_slice(&cli.stderr).unwrap();
    assert_eq!(cli["code"], missing["structuredContent"]["code"]);
    let bad_tag = session.call("note_add", &json!({"title": "x", "tags": ["Not A Tag"]}));
    assert_eq!(bad_tag["error"]["code"], -32602, "{bad_tag}");
    session.close();
}

#[test]
fn a_tool_reads_each_text_field_through_its_types_rules() {
    // STD-01 R25: a call is checked by the rules the command line uses.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    for (tool, arguments) in [
        ("note_add", json!({"title": "a\nb"})),
        ("note_add", json!({"title": "x", "body": " "})),
        ("note_add", json!({"title": "x", "tags": ["ok", "Bad"]})),
        ("note_add", json!({"title": 7})),
        ("note_show", json!({"id": 0})),
        ("note_show", json!({"id": i64::MAX.unsigned_abs() + 1})),
    ] {
        let refused = session.call(tool, &arguments);
        assert_eq!(refused["error"]["code"], -32602, "{arguments}: {refused}");
    }
    assert!(!fx.root().join("store.db").exists(), "a refused call wrote");
    let added = session.call(
        "note_add",
        &json!({"title": "  spaced ", "body": null, "tags": ["b", "a", "b"]}),
    );
    let note = structured(&added);
    assert_eq!(note["title"], "spaced", "{added}");
    assert_eq!(note["body"], Value::Null);
    assert_eq!(note["tags"], json!(["a", "b"]));
    session.close();
}

#[test]
fn note_show_schema_advertises_accepted_id_range() {
    // STD-01 R36: the advertised range matches NoteId (1..=i64::MAX).
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let tools = session.tools();
    session.close();
    let show = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "note_show")
        .expect("note_show tool");
    let id = &show["inputSchema"]["properties"]["id"];
    assert_eq!(id["type"], "integer", "{id}");
    assert_eq!(id["minimum"], 1, "{id}");
    assert_eq!(id["maximum"], i64::MAX, "{id}");
}

#[test]
fn note_add_refuses_when_its_audit_line_cannot_be_started() {
    // The kit's write-ahead audit: a mutating command whose started line
    // cannot be appended runs nothing and fails closed (STD-02 R31).
    let fx = Fixture::new();
    fx.ok(&["note", "add", "seed"]);
    let audit = fx.root().join("audit.jsonl");
    std::fs::remove_file(&audit).unwrap();
    std::fs::create_dir(&audit).unwrap();
    let mut session = Session::start(&fx);
    let added = session.call("note_add", &json!({"title": "Audit fails"}));
    session.close();
    assert_eq!(added["isError"], json!(true), "{added}");
    assert_eq!(
        added["structuredContent"]["code"], "audit_start_failed",
        "{added}"
    );
    // A refusal, never an internal failure.
    assert_eq!(added["structuredContent"]["kind"], "refused", "{added}");
    let listed = cli_json(&fx, &["note", "list"]);
    assert_eq!(listed["total"], 1, "{listed}");
}

#[test]
fn note_show_reports_skipped_records_in_tool_result() {
    // STD-02 R32: skipped rows appear in note_show's warnings as in note_list.
    let fx = Fixture::new();
    support::execute(
        &fx.root(),
        "INSERT INTO note (id, title, body, tags, priority, created_at) VALUES
            (1, 'Good', NULL, '[]', 'normal', '2026-01-02T03:04:05Z'),
            (2, 'Bad', NULL, '[]', 'urgent', '2026-01-02T03:04:05Z');",
    );
    let mut session = Session::start(&fx);
    let listed = structured(&session.call("note_list", &json!({})));
    let shown = structured(&session.call("note_show", &json!({"id": 1})));
    session.close();
    assert_eq!(shown["id"], 1, "{shown}");
    assert_eq!(shown["warnings"], listed["warnings"], "{shown}");
    assert_eq!(shown["warnings"][0]["record"], "note 2", "{shown}");
}

/// What the binary prints with `--json` for `args`.
fn cli_json(fx: &Fixture, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    serde_json::from_slice(&fx.ok(&args).stdout).unwrap()
}

/// A successful tool result's structured content.
fn structured(result: &Value) -> Value {
    assert_eq!(result["isError"], json!(false), "{result}");
    result["structuredContent"].clone()
}

#[test]
fn lint_returns_a_failing_report_as_its_result_not_a_tool_error() {
    // STD-01 R6, R10: the tool returns what `--json` prints; only the command
    // line exits 1 on a lint error.
    let fx = Fixture::new();
    let dir = fx.canon("canon");
    std::fs::remove_file(dir.join("standards/STD-01-todo-comments/why.md")).unwrap();
    let dir_arg = dir.to_str().unwrap();
    let mut session = Session::start(&fx);
    let result = session.call("lint", &json!({"dir": dir_arg}));
    assert_ne!(result["isError"], json!(true), "{result}");
    let cli = fx.run(&["lint", dir_arg, "--json"]);
    assert_eq!(cli.status.code(), Some(1));
    let printed: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(structured(&result), printed);
    assert_eq!(structured(&result)["ok"], json!(false));
    session.close();
}

#[test]
fn init_through_the_tool_writes_what_the_command_line_writes() {
    // STD-01 R6, R10: the tool returns what `--json` prints.
    let fx = Fixture::new();
    let by_tool = fx.elsewhere("by-tool");
    let by_cli = fx.elsewhere("by-cli");
    let mut session = Session::start(&fx);
    let result = session.call(
        "init",
        &json!({"name": "my-rules", "dir": by_tool.to_str().unwrap()}),
    );
    let tool = structured(&result);
    session.close();
    let cli = fx.run(&["init", "my-rules", by_cli.to_str().unwrap(), "--json"]);
    assert_eq!(cli.status.code(), Some(0), "{}", support::text(&cli.stderr));
    let printed: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(tool["files"], printed["files"]);
    assert_eq!(tool["path"], printed["path"]);
    assert!(by_tool.join("canon.toml").is_file());
    assert!(by_tool.join("docs/standards/_template/STD-nn.md").is_file());
}

#[test]
fn migrate_through_the_tool_writes_what_the_command_line_writes() {
    // STD-01 R6, R10: the tool returns what `--json` prints.
    let fx = Fixture::new();
    let by_tool = fx.legacy("by-tool");
    let by_cli = fx.legacy("by-cli");
    let mut session = Session::start(&fx);
    let result = session.call(
        "migrate",
        &json!({"name": "example", "dir": by_tool.to_str().unwrap()}),
    );
    let tool = structured(&result);
    session.close();
    let cli = fx.run(&["migrate", "example", by_cli.to_str().unwrap(), "--json"]);
    assert_eq!(cli.status.code(), Some(0), "{}", support::text(&cli.stderr));
    let printed: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(tool["standards"], printed["standards"]);
    assert_eq!(tool["files"], printed["files"]);
    assert_eq!(
        std::fs::read(by_tool.join("docs/standards/STD-01-todo-comments/rules.toml")).unwrap(),
        std::fs::read(by_cli.join("docs/standards/STD-01-todo-comments/rules.toml")).unwrap()
    );
}

#[test]
fn a_tool_result_escapes_del_and_c1_controls_on_the_wire() {
    // The frame once carried DEL and C1 raw; the decoded value is unchanged.
    let fx = Fixture::new();
    let body: String = std::iter::once('x')
        .chain((0x7f..=0x9f).filter_map(char::from_u32))
        .collect();
    let mut session = Session::start(&fx);
    structured(&session.call("note_add", &json!({"title": "Controls", "body": body})));
    for (tool, arguments) in [
        ("note_show", json!({"id": 1})),
        ("note_list", json!({"include_body": true})),
    ] {
        let line = session.call_line(tool, &arguments);
        let raw = line
            .chars()
            .find(|&ch| ch == '\u{7f}' || ('\u{80}'..='\u{9f}').contains(&ch));
        assert_eq!(raw, None, "{tool} wrote a raw control: {line:?}");
        let reply: Value = serde_json::from_str(&line).unwrap();
        let result = structured(&reply["result"]);
        let stored = if tool == "note_show" {
            &result["body"]
        } else {
            &result["notes"][0]["body"]
        };
        assert_eq!(stored, body.as_str(), "{tool}: {result}");
    }
    session.close();
}
