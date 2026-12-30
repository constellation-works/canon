//! End-to-end tests of the built binary through what every kind of this CLI
//! has: root help, streams, exit codes, output modes, the data directory and
//! the documented examples, driven through `lint` (read-only) and `init`
//! (audited) (STD-01
//! R7–R34, STD-02 R20, STD-05 R7–R9).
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
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use std::collections::BTreeSet;

use support::CommandDeadline;
use support::Fixture;

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("one JSON document")
}

/// A canon the lint passes, as a command-line argument.
fn clean(fx: &Fixture) -> String {
    fx.canon("canon").to_str().unwrap().to_owned()
}

/// A canon the lint reports errors in, as a command-line argument.
fn broken(fx: &Fixture) -> String {
    let dir = fx.canon("broken");
    std::fs::remove_file(dir.join("standards/STD-01-todo-comments/why.md")).unwrap();
    dir.to_str().unwrap().to_owned()
}

#[test]
fn version_is_one_line_naming_the_semver_and_the_build_commit() {
    let fx = Fixture::new();
    let out = fx.ok(&["--version"]);
    assert!(out.stderr.is_empty());
    let printed = support::text(&out.stdout);
    let line = printed
        .strip_suffix('\n')
        .expect("one newline-terminated line");
    assert!(!line.contains('\n'), "{printed}");
    let rest = line
        .strip_prefix("canon ")
        .expect("the program's name first");
    assert_eq!(rest, env!("CANON_VERSION"), "{printed}");
    let (version, commit) = match rest.split_once(' ') {
        Some((version, commit)) => (version, Some(commit)),
        None => (rest, None),
    };
    assert_eq!(version, env!("CARGO_PKG_VERSION"), "{printed}");
    // A checkout names its commit; a build without git metadata does not.
    if let Some(commit) = commit {
        let hash = commit
            .strip_prefix('(')
            .and_then(|inner| inner.strip_suffix(')'))
            .expect("the commit in parentheses");
        let hash = hash.strip_suffix("-dirty").unwrap_or(hash);
        assert!(
            hash.len() >= 7 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{printed}"
        );
    }
    assert_eq!(out.stdout, fx.ok(&["-V"]).stdout);
}

#[test]
fn piped_root_help_groups_commands_and_ignores_terminal_settings() {
    let fx = Fixture::new();
    let wide = fx.ok(&["--help"]);
    let narrow = fx
        .cmd(&["--help"])
        .env("COLUMNS", "12")
        .env("TERM", "xterm-256color")
        .output_with_deadline()
        .unwrap();
    assert!(narrow.status.success());
    assert_eq!(wide.stdout, narrow.stdout);
    assert_eq!(wide.stdout, fx.ok(&["help"]).stdout);
    assert!(wide.stderr.is_empty() && narrow.stderr.is_empty());
    let rendered = support::text(&wide.stdout);
    assert!(rendered.contains("Setup:\n  init "), "{rendered}");
    assert!(rendered.contains("Author:\n  lint "), "{rendered}");
    assert!(
        rendered.contains("  completions  Print shell completions"),
        "{rendered}"
    );
    assert!(rendered.contains(" Print this message"), "{rendered}");
}

/// A help page's headings in order, each with its `(name, description)` rows,
/// read from a piped page, where every row is one line.
fn help_groups(page: &str) -> Vec<(&str, Vec<(&str, &str)>)> {
    let mut groups: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
    let after_usage = page
        .lines()
        .skip_while(|line| !line.starts_with("Usage:"))
        .skip(1);
    for line in after_usage.take_while(|line| *line != "Options:") {
        if let Some(row) = line.strip_prefix("  ") {
            let (name, about) = row.split_once("  ").expect("a command and its description");
            let (_, rows) = groups.last_mut().expect("a heading above the command");
            rows.push((name, about.trim_start()));
        } else if let Some(heading) = line.strip_suffix(':') {
            groups.push((heading, Vec::new()));
        }
    }
    groups
}

/// R41 counts visible commands other than generated help. Only the root
/// Integration group may have one command in Canon.
fn valid_layout(path: &str, count: usize, groups: &[(&str, usize)]) -> bool {
    if count <= 10 {
        return groups == [("Commands", count)];
    }
    groups.iter().map(|(_, size)| size).sum::<usize>() == count
        && groups.iter().all(|&(heading, size)| {
            heading != "Commands"
                && ((2..=10).contains(&size)
                    || (path == "canon" && heading == "Integration" && size == 1))
        })
}

#[test]
fn help_layout_checks_the_flat_boundary_and_group_limits() {
    assert!(valid_layout("canon", 10, &[("Commands", 10)]));
    assert!(!valid_layout("canon", 10, &[("Setup", 5), ("Vendor", 5)]));
    assert!(!valid_layout("canon", 11, &[("Commands", 11)]));
    assert!(valid_layout(
        "canon",
        11,
        &[("Setup", 10), ("Integration", 1)]
    ));
    assert!(!valid_layout(
        "canon",
        12,
        &[("Setup", 11), ("Integration", 1)]
    ));
    assert!(!valid_layout("canon", 11, &[("Setup", 1), ("Author", 10)]));
    assert!(!valid_layout(
        "canon inbox",
        11,
        &[("Read", 10), ("Finish", 1)]
    ));
}

#[test]
fn help_lists_every_visible_command_once_in_working_order() {
    let fx = Fixture::new();
    for (path, command) in canon::every_command() {
        let visible: BTreeSet<&str> = command
            .get_subcommands()
            .filter(|sub| !sub.is_hide_set())
            .map(clap::Command::get_name)
            .filter(|name| *name != "help")
            .collect();
        if visible.is_empty() {
            continue;
        }
        let mut args: Vec<&str> = path.split(' ').skip(1).collect();
        args.push("--help");
        let page = support::text(&fx.ok(&args).stdout);
        let mut listed = BTreeSet::new();
        let mut sizes = Vec::new();
        let mut actual = Vec::new();
        for (heading, rows) in help_groups(&page) {
            let mut size = 0;
            for (name, _) in rows {
                if name != "help" {
                    assert!(listed.insert(name), "duplicate {name} on {path}");
                    size += 1;
                }
                actual.push((heading, name));
            }
            sizes.push((heading, size));
        }
        assert_eq!(listed, visible, "{path}");
        assert!(
            valid_layout(&path, visible.len(), &sizes),
            "{path}: {sizes:?}"
        );
        // R42 main table and R41 inbox stages: read, create, change, finish.
        let expected: &[(&str, &[&str])] = match path.as_str() {
            "canon" => &[
                ("Setup", &["init", "setup", "completions", "help"]),
                ("Author", &["lint", "status", "amend"]),
                ("Vendor", &["adopt", "fetch", "sync", "check"]),
                ("Review", &["baseline", "resolve", "gap", "inbox"]),
                ("Integration", &["mcp"]),
            ],
            "canon inbox" => &[(
                "Commands",
                &["list", "show", "import", "draft", "resolve", "help"],
            )],
            _ => panic!("classify the new command page {path} under STD-01 R41"),
        };
        let order: Vec<_> = expected
            .iter()
            .flat_map(|&(heading, names)| names.iter().map(move |&name| (heading, name)))
            .collect();
        assert_eq!(actual, order, "{path}");
    }
}

#[test]
fn the_setup_group_comes_first_with_the_shared_descriptions() {
    // STD-01 R42. `setup` is canon's own command, so its words are canon's.
    let fx = Fixture::new();
    let page = support::text(&fx.ok(&["--help"]).stdout);
    assert_eq!(
        help_groups(&page).first(),
        Some(&(
            "Setup",
            vec![
                (
                    "init",
                    "Set up Canon: canon.toml and the template for standards"
                ),
                (
                    "setup",
                    "Install the canon skill for an agent harness, or remove it"
                ),
                ("completions", "Print shell completions"),
                (
                    "help",
                    "Print this message or the help of the given subcommand(s)"
                ),
            ]
        ))
    );
}

#[test]
fn the_template_commands_are_gone() {
    // The scaffold's example `note` and its store are not canon's
    // commands; canon's own `status` replaced the scaffold's.
    let fx = Fixture::new();
    let help = support::text(&fx.ok(&["--help"]).stdout);
    for gone in ["note", "Notes:", "Store:"] {
        assert!(
            !help.lines().any(|line| line.trim_start().starts_with(gone)),
            "{gone} in help: {help}"
        );
    }
    for args in [&["note"][..], &["note", "list"][..]] {
        let out = fx.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");
    }
}

#[test]
fn global_flags_parse_before_and_after_the_subcommand() {
    // STD-01 R4: --root and --format are accepted on either side of the
    // subcommand, and each takes effect wherever it is written.
    let fx = Fixture::new();
    let canon = clean(&fx);
    let root = fx.elsewhere("data");
    let root_arg = root.to_str().unwrap();
    let before = json(
        &fx.ok(&["--format", "json", "--root", root_arg, "lint", &canon])
            .stdout,
    );
    let after = json(
        &fx.ok(&["lint", &canon, "--root", root_arg, "--format", "json"])
            .stdout,
    );
    assert_eq!(before, after);
    assert_eq!(before["ok"], serde_json::Value::Bool(true), "{before}");
}

#[test]
fn the_format_environment_variable_applies_and_a_bad_value_falls_back() {
    // STD-01 R8.
    let fx = Fixture::new();
    let canon = broken(&fx);
    let mut cmd = fx.cmd(&["lint", &canon]);
    cmd.env("CANON_FORMAT", "json");
    assert!(support::text(&cmd.output_with_deadline().unwrap().stdout).starts_with('{'));

    let mut cmd = fx.cmd(&["lint", &canon]);
    cmd.env("CANON_FORMAT", "yaml");
    let out = cmd.output_with_deadline().unwrap();
    assert_eq!(out.status.code(), Some(1), "the lint found errors");
    assert_eq!(
        out.stdout,
        fx.run(&["lint", &canon]).stdout,
        "falls back to the piped form"
    );

    let mut cmd = fx.cmd(&["lint", &canon, "--format", "table"]);
    cmd.env("CANON_FORMAT", "json");
    assert!(
        support::text(&cmd.output_with_deadline().unwrap().stdout).starts_with("STANDARD"),
        "the flag wins"
    );
}

#[test]
fn usage_errors_exit_two() {
    // STD-01 R20: bad flag, unknown subcommand, conflicting formats.
    let fx = Fixture::new();
    for args in [
        &["lint", "--bogus"][..],
        &["frobnicate"][..],
        &["--json", "lint", "--format", "table"][..],
        &[][..],
    ] {
        let out = fx.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");
    }
}

#[test]
fn a_text_usage_error_keeps_clap_lines_separate() {
    let fx = Fixture::new();
    let out = fx.run(&["bogus"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());

    let stderr = support::text(&out.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines[0], "error: unrecognized subcommand 'bogus'");
    let usage = lines
        .iter()
        .position(|line| line.starts_with("Usage: canon"))
        .expect("clap usage line");
    let tip = lines
        .iter()
        .position(|line| *line == "For more information, try '--help'.")
        .expect("clap help tip");
    assert!(usage < tip, "usage should precede the help tip: {stderr:?}");
    assert!(!stderr.contains("\\n"), "escaped line break: {stderr:?}");
}

#[test]
fn a_missing_subcommand_prints_multiline_help_to_stderr() {
    let fx = Fixture::new();
    for (args, expected_first, expected_usage) in [
        (
            &[][..],
            "error: 'canon' requires a subcommand; run 'canon --help' for available commands",
            "Usage: canon [OPTIONS] <COMMAND>",
        ),
        (
            &["inbox"][..],
            "error: 'canon inbox' requires a subcommand; run 'canon inbox --help' for available commands",
            "Usage: canon inbox [OPTIONS] <COMMAND>",
        ),
    ] {
        let out = fx.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");

        let stderr = support::text(&out.stderr);
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(lines[0], expected_first, "{args:?}: {stderr:?}");
        let usage = lines
            .iter()
            .position(|line| *line == expected_usage)
            .unwrap_or_else(|| panic!("{args:?}: missing usage line in {stderr:?}"));
        assert!(usage > 0, "{args:?}: usage should follow error line");
        assert!(!stderr.contains("\\n"), "{args:?}: {stderr:?}");
    }
}

#[test]
fn a_usage_error_in_json_mode_is_a_json_object() {
    let fx = Fixture::new();
    let out = fx.run(&["--json", "lint", "--bogus"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err = json(&out.stderr);
    assert_eq!(err["code"], "usage_error");

    for (args, format_env, expected_command) in [
        (&["--json"][..], None, "'canon'"),
        (&["--json", "inbox"][..], None, "'canon inbox'"),
        (&["inbox", "--json"][..], None, "'canon inbox'"),
        (&[][..], Some("json"), "'canon'"),
        (&["inbox"][..], Some("json"), "'canon inbox'"),
    ] {
        let mut cmd = fx.cmd(args);
        if let Some(format) = format_env {
            cmd.env("CANON_FORMAT", format);
        }
        let out = cmd.output_with_deadline().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?} env={format_env:?}");
        assert!(
            out.stdout.is_empty(),
            "{args:?} env={format_env:?} wrote to stdout"
        );
        let err = json(&out.stderr);
        assert_eq!(err["code"], "usage_error", "{args:?} env={format_env:?}");
        let message = err["error"].as_str().expect("error string");
        assert!(
            message.contains(expected_command) && message.contains("subcommand"),
            "{args:?} env={format_env:?}: {err}"
        );
    }
}

#[test]
fn a_usage_error_the_surface_raises_itself_exits_two() {
    // Not clap's: the --json/--format conflict clap cannot see across
    // subcommand levels is the surface's own check, reported through the
    // kit's sink like any failure.
    let fx = Fixture::new();
    let canon = clean(&fx);
    let out = fx.run(&["--json", "lint", &canon, "--format", "table"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err = json(&out.stderr);
    assert_eq!(err["code"], "usage_error");
    assert_eq!(
        err["error"],
        "--json cannot be used with a --format other than json"
    );
    let out = fx.run(&["lint", &canon, "--json", "--format", "auto"]);
    assert_eq!(out.status.code(), Some(2), "auto is not json either");
    let redundant = fx.ok(&["--json", "lint", &canon, "--format", "json"]);
    assert_eq!(json(&redundant.stdout)["ok"], serde_json::Value::Bool(true));
}

#[test]
fn completions_reject_conflicting_format_flags_on_either_side_of_the_subcommand() {
    // The completions branch runs before the runtime, but the global
    // --json/--format check still applies to it, wherever the flags sit.
    let fx = Fixture::new();
    for args in [
        &["--json", "completions", "bash", "--format", "table"][..],
        &["--json", "--format", "table", "completions", "bash"][..],
        &["--format", "table", "completions", "bash", "--json"][..],
        &["completions", "bash", "--json", "--format", "table"][..],
        &["completions", "--json", "bash", "--format", "auto"][..],
    ] {
        let out = fx.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");
        let err = json(&out.stderr);
        assert_eq!(err["code"], "usage_error", "{args:?}");
        assert_eq!(
            err["error"], "--json cannot be used with a --format other than json",
            "{args:?}"
        );
    }
}

#[test]
fn valid_completions_write_the_script_verbatim() {
    // A non-conflicting format flag does not wrap or alter the script.
    let fx = Fixture::new();
    let plain = fx.ok(&["completions", "bash"]);
    assert!(support::text(&plain.stdout).contains("_canon()"));
    assert!(plain.stderr.is_empty());
    for args in [
        &["--json", "completions", "bash"][..],
        &["--format", "table", "completions", "bash"][..],
        &["--json", "--format", "json", "completions", "bash"][..],
        &["completions", "bash", "--json", "--format", "json"][..],
    ] {
        let out = fx.ok(args);
        assert_eq!(out.stdout, plain.stdout, "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn a_usage_error_is_reported_in_the_format_its_command_line_asked_for() {
    // STD-01 R19: the command line does not parse, so the format is read
    // from its raw words: the last --format wins, an unknown name is auto,
    // and nothing after `--` counts.
    let fx = Fixture::new();
    for (args, in_json) in [
        (&["lint", "--bogus", "--json"][..], true),
        (&["--format=json", "bogus"][..], true),
        (
            &["--format", "table", "--format", "json", "bogus"][..],
            true,
        ),
        (
            &["--format", "json", "--format", "table", "bogus"][..],
            false,
        ),
        (&["--format", "nonsense", "lint", "--bogus"][..], false),
        (&["bogus", "--", "--json"][..], false),
        (&["--format", "--", "--json"][..], false),
        (&["--format", "--json"][..], true),
        (&["--format", "--format", "json", "bogus"][..], true),
        (&["--format", "-x", "--json"][..], true),
    ] {
        let out = fx.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let parsed = serde_json::from_slice::<serde_json::Value>(&out.stderr).ok();
        assert_eq!(
            parsed.is_some(),
            in_json,
            "{args:?}: {}",
            support::text(&out.stderr)
        );
    }
}

#[test]
fn the_data_directory_defaults_under_home_and_is_never_guessed() {
    // The audit log of a mutating command is the data directory's first file.
    let fx = Fixture::new();
    let mut cmd = fx.cmd(&["init", "my-rules", "a", "--json"]);
    cmd.env_remove("CANON_ROOT");
    let out = cmd.output_with_deadline().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    assert!(fx.home().join(".canon/audit.jsonl").is_file());

    let mut cmd = fx.cmd(&["init", "my-rules", "b"]);
    cmd.env_remove("CANON_ROOT").env_remove("HOME");
    let out = cmd.output_with_deadline().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(
        support::text(&out.stderr).contains("--root"),
        "says how to fix it"
    );
}

#[test]
fn an_empty_variable_counts_as_unset() {
    let fx = Fixture::new();
    let mut cmd = fx.cmd(&["init", "my-rules", "a", "--json"]);
    cmd.env("CANON_ROOT", "");
    let out = cmd.output_with_deadline().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", support::text(&out.stderr));
    assert!(fx.home().join(".canon/audit.jsonl").is_file());

    let mut cmd = fx.cmd(&["init", "my-rules", "b", "--json"]);
    cmd.env("CANON_ROOT", "").env("HOME", "");
    let out = cmd.output_with_deadline().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json(&out.stderr)["code"], "no_data_dir");
}

#[test]
fn the_root_flag_beats_the_environment_and_nothing_else_is_touched() {
    // STD-01 R28: a scoped invocation reads only inside its scope.
    let fx = Fixture::new();
    let other = fx.elsewhere("other");
    let other_arg = other.to_str().unwrap();
    let canon = fx.elsewhere("started");
    fx.ok(&[
        "--root",
        other_arg,
        "init",
        "my-rules",
        canon.to_str().unwrap(),
    ]);
    assert!(other.join("audit.jsonl").is_file());
    assert!(!fx.root().exists(), "CANON_ROOT was used");
    let home: Vec<_> = std::fs::read_dir(fx.home()).unwrap().collect();
    assert!(home.is_empty(), "HOME was touched: {home:?}");
}

#[cfg(unix)]
#[test]
fn a_data_directory_open_to_others_is_refused_with_its_code() {
    // STD-05 R9, STD-01 R19: the audit log refuses it before init writes.
    use std::os::unix::fs::PermissionsExt;
    let fx = Fixture::new();
    let root = fx.root();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777)).unwrap();
    let canon = fx.elsewhere("refused");
    let out = fx.run(&["init", "my-rules", canon.to_str().unwrap(), "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(json(&out.stderr)["code"], "audit_start_failed");
    assert!(!canon.join("canon.toml").exists());
}

#[test]
fn logs_go_to_stderr_and_leave_stdout_as_pure_payload() {
    // STD-01 R12, STD-02 R15.
    let fx = Fixture::new();
    let canon = clean(&fx);
    let mut cmd = fx.cmd(&["lint", &canon, "--json"]);
    cmd.env("CANON_LOG", "debug");
    let out = cmd.output_with_deadline().unwrap();
    let _: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is only JSON");
    assert!(!out.stderr.is_empty(), "debug logs should appear on stderr");
}

/// Split one documented shell command line into words: whitespace outside
/// quotes separates, `'…'` and `"…"` group. Enough for documentation.
#[test]
fn every_command_and_flag_has_help_text_and_every_flag_its_default() {
    // STD-01 R22.
    let fx = Fixture::new();
    for (path, cmd) in canon::every_command() {
        if path != "canon" {
            assert!(cmd.get_about().is_some(), "`{path}` has no help text");
        }
        // The page as it ships: the parser picks its layout when it runs.
        let mut args: Vec<&str> = path.split(' ').skip(1).collect();
        args.push("--help");
        let out = fx.ok(&args);
        let page = support::text(&out.stdout);
        for line in page.lines().filter(|line| is_option_line(line)) {
            let width = line.chars().count();
            assert!(
                width <= 100,
                "`{path}` option line is {width} columns: {line:?}"
            );
        }
        for arg in cmd.get_arguments() {
            let builtin = matches!(arg.get_id().as_str(), "help" | "version");
            assert!(
                builtin || arg.get_help().is_some(),
                "`{path}` argument `{}` has no help text",
                arg.get_id()
            );
            if !builtin && !arg.is_positional() {
                let help = arg.get_help().unwrap().to_string();
                assert!(
                    help.contains("[default:"),
                    "`{path}` flag `--{}` help states no default: {help:?}",
                    arg.get_long().unwrap_or(arg.get_id().as_str())
                );
                // The text shares the flag's line: clap moves every option's
                // text below its flag when one argument needs the long layout.
                let flag = format!("--{}", arg.get_long().unwrap_or_default());
                assert!(
                    page.lines().any(|line| is_option_line(line)
                        && line.split_whitespace().any(|word| word == flag)
                        && line.contains("[default:")),
                    "`{path}` flag `{flag}` and its help are not on one line:\n{page}"
                );
                // A list the parser does not print is in the words.
                if arg.is_hide_possible_values_set() {
                    for value in arg.get_possible_values() {
                        assert!(
                            help.contains(value.get_name()),
                            "`{path}` flag `{flag}` hides the value `{}`",
                            value.get_name()
                        );
                    }
                }
            }
        }
    }
}

/// Whether a line of `--help` declares an option: indented, then `-x, --long`
/// or `--long`.
fn is_option_line(line: &str) -> bool {
    line.starts_with("  ") && line.trim_start().starts_with('-')
}

/// The first word in `text` shaped like a tracker id: `ABC-123` or
/// `F2026-09-042`. A standard id, `STD-nn`, is canon's own subject, as a
/// command's argument or a citation, not a tracker id.
fn tracker_id(text: &str) -> Option<String> {
    text.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
        .find(|word| {
            let Some((prefix, rest)) = word.split_once('-') else {
                return false;
            };
            let prefix_ok = prefix.len() >= 2 && prefix.chars().all(|ch| ch.is_ascii_uppercase());
            let dated = prefix.len() == 5
                && prefix.starts_with('F')
                && prefix[1..].chars().all(|ch| ch.is_ascii_digit());
            let digits = |text: &str| {
                !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit() || ch == '-')
            };
            (prefix_ok || dated) && prefix != "STD" && digits(rest)
        })
        .map(str::to_owned)
}

#[test]
fn help_names_no_tracker_id() {
    // STD-01 R23: placeholders like <id>, never real task or friction numbers.
    assert!(tracker_id("see ABC-123").is_some(), "detector must work");
    assert!(
        tracker_id("see F2026-09-042").is_some(),
        "detector must work"
    );
    for (path, mut cmd) in canon::every_command() {
        let help = cmd.render_long_help().to_string();
        assert_eq!(
            tracker_id(&help),
            None,
            "`{path} --help` mentions a tracker id"
        );
    }
}

fn shell_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut in_word, mut quote) = (Vec::new(), String::new(), false, None);
    for ch in line.chars() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => word.push(ch),
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                in_word = true;
            }
            None if ch.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            None => {
                word.push(ch);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
}

/// Execute the CLI portion of each example in help and the docs.
#[test]
fn documented_examples_run_through_the_binary() {
    let fx = Fixture::new();
    // The lint examples read a canon: the fixture's, committed, as the
    // working directory, and a copy beside it at `../my-canon`.
    let work = fx.canon("work");
    // The adopt examples add standards the canon must offer: copies of its
    // first one.
    let first = work.join("standards/STD-01-todo-comments");
    for id in ["STD-03", "STD-04", "STD-05"] {
        let copy = work.join(format!("standards/{id}-todo-comments"));
        support::copy_dir(&first, &copy);
        let rules = std::fs::read_to_string(copy.join("STD-01.md")).unwrap();
        std::fs::remove_file(copy.join("STD-01.md")).unwrap();
        std::fs::write(copy.join(format!("{id}.md")), rules.replace("STD-01", id)).unwrap();
    }
    let mine = fx.canon("my-canon");
    // The amend examples read their change from the working directory and
    // write to a committed canon: an editorial change to it, which any
    // number of runs repeat, and a new rule for `../my-canon`, which a
    // second run joins to the uncommitted version.
    std::fs::write(
        work.join("change.json"),
        concat!(
            r#"{"op":"editorial","standard":"STD-01","expect_version":1,"rule":"R2","#,
            r#""text":"A TODO SHOULD say, in one sentence, what is left.","#,
            r#""changelog":"reworded R2."}"#,
        ),
    )
    .unwrap();
    std::fs::write(
        work.join("add-rule.json"),
        concat!(
            r#"{"op":"add","standard":"STD-01","expect_version":1,"cluster":"Form","#,
            r#""text":"A TODO MUST NOT outlive its item.","why":"A stale TODO points nowhere.","#,
            r#""check":"review-only","kind":"review","origin":"direction","#,
            r#""changelog":"adds a rule."}"#,
        ),
    )
    .unwrap();
    fx.git(&mine, &["init", "-q"]);
    fx.git(&mine, &["add", "-A"]);
    fx.git(&mine, &["commit", "-q", "-m", "canon"]);
    fx.git(&work, &["init", "-q"]);
    fx.git(&work, &["add", "-A"]);
    fx.git(&work, &["commit", "-q", "-m", "canon"]);
    // The amend --item example writes inbox item 1's draft, so the item is
    // filed and drafted first; the inbox examples' ids follow it.
    for args in [
        &["gap", "--rule", "new", "--text", "seed"][..],
        &["inbox", "draft", "1", "--input", "change.json"][..],
    ] {
        let out = fx
            .cmd(args)
            .current_dir(&work)
            .output_with_deadline()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // The fetch example clones the URL the adopt example declares: the
    // operator's git configuration, which a fetch reads, points it here.
    std::fs::write(
        fx.home().join(".gitconfig"),
        format!(
            "[url \"{}\"]\n\tinsteadOf = https://example.invalid/canon\n",
            work.display()
        ),
    )
    .unwrap();
    // The import examples read a scribe: a fake one, first on PATH, with
    // no new entry.
    let scribe_path = fx.fake_scribe(&serde_json::json!({"entries": [], "truncated": false}));
    // The setup examples install for the harnesses whose directories exist.
    for harness in ["", ".claude", ".codex"] {
        let dir = fx.home().join(harness);
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let mut sources = Vec::new();
    for (path, _) in canon::every_command() {
        let mut args: Vec<_> = path.split_whitespace().skip(1).collect();
        args.push("--help");
        let help = support::text(&fx.ok(&args).stdout);
        if let Some((_, examples)) = help.split_once("Examples:") {
            sources.push((path, examples.to_owned(), true));
        }
    }
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for name in ["README.md", "docs/usage.md"] {
        let path = repo_root.join(name);
        sources.push((
            name.to_owned(),
            std::fs::read_to_string(path).unwrap(),
            true,
        ));
    }
    let reference_dir = repo_root.join("docs/reference");
    let mut reference_pages: Vec<String> = std::fs::read_dir(&reference_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    // Run pages whose examples prepare the fixture (adopt, fetch, sync) before
    // pages that read that state (check, resolve, inbox), with any
    // newly added page after them in sorted order.
    const REFERENCE_ORDER: &[&str] = &[
        "README.md",
        "install.md",
        "start.md",
        "lint.md",
        "status.md",
        "amend.md",
        "adopt.md",
        "check.md",
        "resolve.md",
        "inbox.md",
        "plugins.md",
        "mcp.md",
        "settings.md",
    ];
    reference_pages.sort_by(|left, right| {
        let rank = |name: &str| {
            REFERENCE_ORDER
                .iter()
                .position(|known| *known == name)
                .unwrap_or(REFERENCE_ORDER.len())
        };
        rank(left).cmp(&rank(right)).then_with(|| left.cmp(right))
    });
    assert!(
        !reference_pages.is_empty(),
        "docs/reference contained no pages"
    );
    for file_name in reference_pages {
        let label = format!("docs/reference/{file_name}");
        let content = std::fs::read_to_string(reference_dir.join(&file_name)).unwrap();
        sources.push((label, content, false));
    }

    let mut reference_checked = 0;
    for (source, text, require_examples) in sources {
        let mut checked = 0;
        for line in text.lines() {
            let Some(command) = line.trim_start().strip_prefix("canon ") else {
                continue;
            };
            let command = command.split(" | ").next().unwrap_or(command);
            let command = command.split("  #").next().unwrap_or(command);
            let words = shell_words(&command.replace("<id>", "1"));
            let args: Vec<_> = words.iter().map(String::as_str).collect();
            let output = fx
                .cmd(&args)
                .current_dir(&work)
                .env("PATH", &scribe_path)
                .output_with_deadline()
                .unwrap();
            assert!(
                output.status.success(),
                "{source}: `{}` failed: {}",
                line.trim(),
                String::from_utf8_lossy(&output.stderr)
            );
            checked += 1;
        }
        if require_examples {
            assert!(checked > 0, "{source} contained no runnable examples");
        } else {
            reference_checked += checked;
        }
    }
    assert!(
        reference_checked > 0,
        "docs/reference contained no runnable examples"
    );
}

#[cfg(unix)]
#[test]
fn a_stalled_child_is_killed_at_the_fixture_deadline() {
    let fixture = Fixture::new();
    let child = fixture.command("/bin/sleep").arg("10").spawn().unwrap();
    let start = std::time::Instant::now();
    let result = std::panic::catch_unwind(|| {
        support::ChildGuard::new(child).finish_with_timeout(std::time::Duration::from_millis(100))
    });
    assert!(result.is_err());
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
}
