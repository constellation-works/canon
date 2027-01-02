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

use cw_mcp::testing::PROTOCOL_VERSION;
use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::Write;
use std::process::Stdio;

use support::mcp::{CLIENT, Session};
use support::{ChildGuard, Fixture};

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
            // A command with subcommands is a tool too when it runs on
            // its own.
            // `setup` and `completions` are the commands that are no tool,
            // recorded in 4_decisions, "The MCP surface"; tool_parity names them.
            path != "canon"
                && path != "canon mcp"
                && path != "canon setup"
                && path != "canon completions"
                && (cmd.get_subcommands().next().is_none()
                    || cmd.is_args_conflicts_with_subcommands_set())
        })
        .map(|(path, cmd)| {
            let name = path.trim_start_matches("canon ").replace(' ', "_");
            let arguments = cmd
                .get_arguments()
                .filter(|arg| !arg.is_global_set())
                .map(|arg| arg.get_id().to_string())
                .filter(|id| id != "help" && id != "version")
                // The exceptions are recorded in 4_decisions, "The MCP surface".
                // A tool has no standard input and reads no file of the
                // client's: amend's and inbox draft's tools take the change
                // itself where the command line names a file holding it.
                // The import tool always runs the server's scribe on its own store.
                .filter(|id| {
                    !(name == "inbox_import"
                        && matches!(
                            id.as_str(),
                            "scribe_program" | "scribe_root" | "scribe_source"
                        ))
                })
                .map(|id| {
                    if (name == "amend" || name == "inbox_draft") && id == "input" {
                        "change".to_owned()
                    } else {
                        id
                    }
                })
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
fn the_usage_table_lists_every_tool_and_its_access() {
    // STD-04: the documented list is checked, not trusted.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let tools = session.tools();
    session.close();
    let listed: Vec<String> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| {
            let name = tool["name"].as_str().unwrap();
            let access = if tool["annotations"]["readOnlyHint"] == json!(true) {
                "reads"
            } else {
                "writes"
            };
            let command = format!("canon {}", name.replace('_', " "));
            format!("| `{name}` | `{command}` | {access} |")
        })
        .collect();
    let usage = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/reference/mcp.md"
    ))
    .unwrap();
    let table: Vec<String> = usage
        .lines()
        .skip_while(|line| !line.starts_with("<!-- tools:"))
        .skip(3)
        .take_while(|line| !line.starts_with("<!-- end tools"))
        .map(str::to_owned)
        .collect();
    assert_eq!(table, listed, "docs/reference/mcp.md's tools table");
}

#[test]
fn no_property_description_names_a_flag_the_tool_does_not_take() {
    // STD-01 R36: an MCP client sees no flag. A description may name a `--flag`
    // only when the tool takes that flag as a parameter (`--by-rule` is
    // `by_rule`). `amend`'s `item` once named `--input`, which the tool skips,
    // so its schema pointed clients at a parameter the tool does not have.
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    let tools = session.tools();
    session.close();
    for tool in tools.as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let properties = tool["inputSchema"]["properties"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for (property, schema) in &properties {
            let description = schema["description"].as_str().unwrap_or_default();
            for flag in named_flags(description) {
                assert!(
                    properties.contains_key(flag.replace('-', "_").as_str()),
                    "{name}'s `{property}` names --{flag}, which the tool does not take: \
                     {description}"
                );
            }
        }
    }
}

/// The `--flag` names written in `text`, without their dashes.
fn named_flags(text: &str) -> Vec<String> {
    text.split("--")
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(|character| character.is_ascii_lowercase() || *character == '-')
                .collect::<String>()
        })
        .filter(|flag| !flag.is_empty())
        .collect()
}

#[test]
fn a_call_the_server_cannot_route_runs_nothing() {
    let fx = Fixture::new();
    let mut session = Session::start(&fx);
    for (tool, arguments) in [
        ("lint", json!({"root": "/elsewhere"})),
        ("status", json!({"report": "/elsewhere"})),
    ] {
        let reply = session.call(tool, &arguments);
        assert_eq!(reply["error"]["code"], -32602, "{tool}: {reply}");
    }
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
    // The server names the build as `canon --version` does.
    let printed = support::text(&fx.ok(&["--version"]).stdout);
    assert_eq!(
        printed.trim_end().strip_prefix("canon "),
        reply["result"]["serverInfo"]["version"].as_str(),
        "{reply}"
    );
    drop(stdin);
    let out = child.finish();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
}

/// A successful tool result's structured content.
fn structured(result: &Value) -> Value {
    assert_eq!(result["isError"], json!(false), "{result}");
    result["structuredContent"].clone()
}

#[test]
fn lint_reports_match_the_command_line() {
    // STD-01 R6, R10: the tool returns what `--json` prints; only the command
    // line exits 1 on a lint error.
    let fx = Fixture::new();
    let dir = fx.canon("canon");
    let dir_arg = dir.to_str().unwrap();
    let mut session = Session::start(&fx);
    let result = session.call("lint", &json!({"dir": dir_arg}));
    let cli = fx.run(&["lint", dir_arg, "--json"]);
    assert_eq!(cli.status.code(), Some(0));
    let printed: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(structured(&result), printed);
    assert_eq!(printed["ok"], json!(true));
    session.close();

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
fn init_is_audited_as_mcp() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("by-tool");
    let mut session = Session::start(&fx);
    structured(&session.call(
        "init",
        &json!({"name": "my-rules", "dir": dir.to_str().unwrap()}),
    ));
    session.close();
    // The audit line names the surface and the client (read back).
    let audit = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();
    let line: Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(line["surface"], "mcp", "{line}");
    assert_eq!(line["self_reported_actor"], CLIENT, "{line}");
}

#[test]
fn a_failing_call_is_a_tool_error_with_the_command_lines_code() {
    // STD-01 R19: the same code the command line reports.
    let fx = Fixture::new();
    let missing = fx.elsewhere("no-canon");
    let missing = missing.to_str().unwrap();
    let mut session = Session::start(&fx);
    let reply = session.call("lint", &json!({"dir": missing}));
    assert_eq!(reply["isError"], json!(true), "{reply}");
    let cli = fx.run(&["lint", missing, "--json"]);
    let cli: Value = serde_json::from_slice(&cli.stderr).unwrap();
    assert_eq!(cli["code"], reply["structuredContent"]["code"]);
    assert_eq!(cli["code"], "canon_not_found");
    session.close();
}

#[test]
fn adopt_rejects_an_empty_id_list_without_writing() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(&dir).unwrap();
    let before = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";
    std::fs::write(dir.join("canon.toml"), before).unwrap();
    let mut session = Session::start(&fx);

    let result = session.call("adopt", &json!({"ids": [], "dir": dir.to_str().unwrap()}));

    assert_eq!(result["isError"], json!(true), "{result}");
    assert_eq!(
        result["structuredContent"]["code"], "adopt_ids_empty",
        "{result}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("canon.toml")).unwrap(),
        before
    );
    session.close();
}

#[test]
fn adopt_rejects_remove_with_canon_url_without_writing() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(&dir).unwrap();
    let before = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";
    std::fs::write(dir.join("canon.toml"), before).unwrap();
    let mut session = Session::start(&fx);

    let result = session.call(
        "adopt",
        &json!({
            "ids": ["STD-01"],
            "remove": true,
            "canon_url": "https://example.invalid/other",
            "dir": dir.to_str().unwrap()
        }),
    );

    assert_eq!(result["isError"], json!(true), "{result}");
    assert_eq!(
        result["structuredContent"]["code"], "adopt_remove_canon_url_conflict",
        "{result}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("canon.toml")).unwrap(),
        before
    );
    session.close();
}

#[test]
fn valid_adopt_call_keeps_its_result_shape() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(&dir).unwrap();
    let canon = fx.canon("canon");
    support::copy_dir(
        &canon.join("standards/STD-01-todo-comments"),
        &canon.join("standards/STD-03-copy"),
    );
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    fx.serve("https://example.invalid/canon", &canon);
    std::fs::write(
        dir.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();
    let mut session = Session::start(&fx);

    let result = structured(&session.call(
        "adopt",
        &json!({"ids": ["STD-03"], "dir": dir.to_str().unwrap()}),
    ));

    assert_eq!(
        result,
        json!({
            "root": dir.to_str().unwrap(),
            "change": "add",
            "ids": ["STD-03"],
            "standards": ["STD-01", "STD-03"],
            "checked": true,
            "fetched_from": "https://example.invalid/canon"
        })
    );
    session.close();
}

#[test]
fn adopt_rejects_a_list_that_also_changes_the_declaration() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::start(&fx);

    for extra in [json!({"ids": ["STD-01"]}), json!({"remove": true})] {
        let mut input = extra;
        input["list"] = json!(true);
        input["dir"] = json!(dir.to_str().unwrap());
        let result = session.call("adopt", &input);

        assert_eq!(result["isError"], json!(true), "{result}");
        assert_eq!(result["structuredContent"]["code"], "usage_error");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    session.close();
}

#[test]
fn init_refuses_when_its_audit_line_cannot_be_started() {
    // The kit's write-ahead audit: a mutating command whose started line
    // cannot be appended runs nothing and fails closed (STD-02 R31).
    let fx = Fixture::new();
    std::fs::create_dir_all(fx.root().join("audit.jsonl")).unwrap();
    let dir = fx.elsewhere("refused");
    let mut session = Session::start(&fx);
    let reply = session.call(
        "init",
        &json!({"name": "my-rules", "dir": dir.to_str().unwrap()}),
    );
    session.close();
    assert_eq!(reply["isError"], json!(true), "{reply}");
    assert_eq!(reply["structuredContent"]["code"], "audit_start_failed");
    // A refusal, never an internal failure.
    assert_eq!(reply["structuredContent"]["kind"], "refused", "{reply}");
    assert!(!dir.join("canon.toml").exists());
}

#[cfg(unix)]
#[test]
fn check_tool_returns_declaration_problems_matching_the_command_line() {
    let fx = Fixture::new();
    let canon = fx.elsewhere("canon-two");
    support::copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../canon-core/tests/fixture/canon-two"),
        &canon,
    );
    fx.git(&canon, &["init", "-q"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v2"]);
    fx.serve("https://example.invalid/canon", &canon);

    let dir = fx.elsewhere("adopter-two");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        "\
[adopt]
format = 2
canon = \"https://example.invalid/canon\"
standards = [\"STD-02\"]
profile = [\"rust\"]

[[adopt.deviation]]
rule = \"STD-02@1 §R1\"
decision = \"docs/decisions/missing.md\"
kind = \"waiver\"
",
    )
    .unwrap();
    let canon_arg = canon.to_str().unwrap();
    let dir_arg = dir.to_str().unwrap();
    let synced = fx.run(&["sync", "--dir", dir_arg, "--canon", canon_arg]);
    assert_eq!(
        synced.status.code(),
        Some(0),
        "{}",
        support::text(&synced.stderr)
    );

    let cli = fx.run(&["check", "--dir", dir_arg, "--canon", canon_arg, "--json"]);
    assert_eq!(cli.status.code(), Some(0), "{}", support::text(&cli.stderr));
    let printed: Value = serde_json::from_slice(&cli.stdout).unwrap();

    let mut session = Session::start(&fx);
    let result = session.call("check", &json!({"dir": dir_arg, "canon": canon_arg}));
    session.close();

    assert_eq!(structured(&result), printed);
    assert_eq!(
        printed["declaration"][0]["code"],
        json!("deviation_decision_missing")
    );
}

#[cfg(unix)]
#[test]
fn amend_keeps_typed_warnings_separate_from_audit_warnings() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("canon-budget");
    let standards = dir.join("docs/standards");
    std::fs::create_dir_all(&standards).unwrap();
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    support::copy_dir(&manifest.join("tests/fixture/amend/standards"), &standards);
    support::copy_dir(
        &manifest.join("../canon-core/tests/fixture/canon/standards/_template"),
        &standards.join("_template"),
    );
    let std_dir = std::fs::read_dir(&standards)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("STD-08-")
        })
        .unwrap();
    let main = std::fs::read_to_string(std_dir.join("STD-08.md")).unwrap();
    let head_version: u32 = main
        .lines()
        .find_map(|line| line.strip_prefix("version:"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let mut inside_rules = false;
    let mut cluster = None;
    let mut live = 0usize;
    for line in main.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            inside_rules = heading.trim() == "Rules";
        } else if let Some(heading) = line.strip_prefix("### ").filter(|_| inside_rules) {
            if cluster.is_none() {
                cluster = Some(heading.trim().to_owned());
            }
        } else if inside_rules && line.starts_with("- **R") {
            live += 1;
        }
    }
    let config = std::fs::read_to_string(manifest.join("tests/fixture/amend/canon.toml")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("{config}\n[canon.budget]\n\"STD-08\" = {{ rules = {live} }}\n"),
    )
    .unwrap();
    fx.git(&dir, &["init", "-q"]);
    fx.git(&dir, &["add", "-A"]);
    fx.git(&dir, &["commit", "-qm", "canon with budget"]);

    let orig_path = fx
        .command("true")
        .get_envs()
        .find_map(|(name, value)| (name == "PATH").then(|| value.unwrap().to_os_string()))
        .unwrap();
    let real_git = std::env::split_paths(&orig_path)
        .map(|entry| entry.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("git on fixture PATH");
    let bin = fx.elsewhere("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let audit = fx.root().join("audit.jsonl");
    let audit_bak = fx.root().join("audit.jsonl.bak");
    let wrapper = format!(
        "#!/bin/sh\nif [ -f '{}' ]; then\n  mv '{}' '{}' && mkdir '{}'\nfi\nexec '{}' \"$@\"\n",
        audit.display(),
        audit.display(),
        audit_bak.display(),
        audit.display(),
        real_git.display(),
    );
    support::write_executable(&bin.join("git"), wrapper);
    let mut wrapped_path = std::ffi::OsString::from(&bin);
    wrapped_path.push(":");
    wrapped_path.push(&orig_path);

    let mut change = json!({
        "op": "add",
        "standard": "STD-08",
        "expect_version": head_version,
        "text": "One past the budget MUST still be written.",
        "why": "Seen twice in review.",
        "check": "review-only",
        "kind": "review",
        "origin": "incident",
        "changelog": "adds a rule past budget.",
    });
    if let Some(cluster) = cluster {
        change["cluster"] = json!(cluster);
    }

    let mut session = Session::like_the_binary(&fx, Some(&wrapped_path));
    let reply = session.call(
        "amend",
        &json!({"dir": dir.to_str().unwrap(), "change": change}),
    );
    session.close();

    let payload = structured(&reply);
    assert_eq!(
        payload["warnings"],
        json!([{"code": "over_budget", "live": live + 1, "line": live}]),
        "{payload}"
    );
    let audit_warnings = payload["audit_warnings"]
        .as_array()
        .expect("audit_warnings array");
    assert_eq!(audit_warnings.len(), 1, "{payload}");
    let text = audit_warnings[0].as_str().expect("audit warning string");
    assert!(text.contains("audit outcome"), "{text}");
    assert!(
        audit.is_dir(),
        "wrapper swapped audit.jsonl with a directory"
    );
    let started = std::fs::read_to_string(&audit_bak).unwrap();
    assert!(
        started.contains("\"phase\":\"started\"") && started.contains("\"command\":\"amend\""),
        "{started}"
    );
}
