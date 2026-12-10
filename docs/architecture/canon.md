---
type: architecture
summary: "The canon binary crate as it is: the command line, each command's view, and the MCP server."
created_date: 2026-11-25
updated_date: 2026-12-10
---

# canon

The binary crate. The [shared rules](../../ARCHITECTURE.md#module-rules) and [dependency table](../../ARCHITECTURE.md#crates)
apply to this component; its module tree is [below](#canon-binary).
Why it is shaped this way is in the feature design docs listed on the
[feature board](../design/FEATURES.md).
For the template's own example, start with
[2_design.md](../design/_archived/scaffold/2_design.md).

## What it owns

- The one read of the arguments, in `main`.
- The command tree: every command's arguments, help and examples, declared
  once with clap.
- The mapping from parsed arguments to an app's `Command`, and from its
  `Outcome` to a payload.
- Each command's human view (a table or a detail text) and its JSON.
- The remedy printed for an error, and the surface's own failures.
- The MCP server: one tool per command, with protocol output handled by
  `cw-mcp`.
- CLI payloads and error output go through the kit's `cw-cli` sink.
  `cw-cli` initializes logging separately, outside the sink.

## Main modules

- [main.rs](../../crates/canon/src/main.rs): reads the arguments, has
  the core capture the environment, calls `run`.
- [build.rs](../../crates/canon/build.rs): names the source commit in the
  version the command line and the MCP server report (`0.1.0 (a3f8e3f)`,
  `-dirty` for a modified tree, the version alone without git metadata).
- [lib.rs](../../crates/canon/src/lib.rs): `run`, the wiring from the
  arguments to the rendered result.
- [cli.rs](../../crates/canon/src/cli.rs): the root command, the global
  flags and the grouped root help.
- [command/](../../crates/canon/src/command/): one module per noun, its
  arguments and its handlers.
- [mcp/](../../crates/canon/src/mcp/): the tool list and the server.
- [output/](../../crates/canon/src/output/): the payloads and each
  command's view.
- [error.rs](../../crates/canon/src/error.rs): the remedies and the
  surface's own error codes.

## Dependencies

`canon-core`, and the kit's `cw-cli` (the terminal, the sink, error
rendering, logging and help) and `cw-mcp` (the MCP server). It names no
store, database or file primitive; the full list of what it may and may not
depend on is the table in [ARCHITECTURE.md](../../ARCHITECTURE.md#crates).

## Entry points

- The `canon` executable: `main`, then `canon::run`.
- `canon mcp`: the MCP server on stdin and stdout.
- For tests, the library exports `run`, `every_command` (the command tree)
  and `mcp_server` (the server over a runtime).

## `canon` (binary)

```
main.rs              Captures the environment and arguments and runs the CLI; imports the CLI and core crates.
lib.rs               Wires parsing, output, runtime and dispatch; imports cli, command, error, mcp and output.
cli.rs               Declares the root command and global flags; imports command and error.
command/             Maps command arguments to apps and payloads; imports error and output.
  <noun>.rs          arguments -> app::<app>::Command; exec; Outcome -> payload; render, then settle
mcp/                 Serves commands as MCP tools; imports cli, command, error and output.
  mod.rs             tools(): each command's Args as the input, its summary as the description, its handler as the call; server, serve
output/              Renders payloads and command views through the kit; imports error.
  mod.rs             module wiring and re-exports only
  common/            output machinery two or more commands share
    terminal.rs      the terminal decision and the sink built from it
    payload.rs       the payloads every mode renders
    render.rs        finish, emit and audit warnings through the sink
    error.rs         error and usage-error rendering
  adopt.rs amend.rs check.rs fetch.rs foresight.rs init.rs lint.rs migrate.rs reindex.rs setup.rs status.rs sync.rs   each command's payload and its table or text
  resolve.rs         the resolve payload and its text view
  audit.rs           the audit payload: the counts per rule and the bounded findings; its table
  certify.rs         the certify payload: each row written and the rows dropped; its table
  due.rs             the due payload: each standard's totals and rule set, the batch's files and what each owes; its text view
  inbox.rs           an inbox item and its detail text; a listing, its bad rows and its table (gap and inbox share them)
  upkeep.rs          the upkeep payloads: a pass's candidates, a kept rule, a closed pass; their text views
  health.rs          the health payload: each reading, available with its values or unavailable with its reason; its text view
error.rs             Defines surface failures and remedies; imports no sibling modules.
```

A command handler maps the parsed arguments to the app's `Command`, calls
`canon_core::app::<app>::exec` with the runtime and the `Origin`, turns
the `Outcome` into an output payload, has it rendered, and then settles the
audit record, handing back any `AuditWarning`. It opens no store, resolves
no path, reads no environment variable and decides nothing about a record.
`main` reads the arguments and has the core capture the environment once
(`canon_core::capture_env()`, over the kit's `Env::capture()`), the only
read of the process environment; no read of it lives in this crate
(STD-02 R7). The presentation variables
(`CANON_FORMAT`, `CANON_LOG`, `NO_COLOR`, `CLICOLOR_FORCE`, `TERM`,
`COLUMNS`) are interpreted by `cw-cli` alone: `lib.rs` probes the streams
once and the kit's `Terminal::decide` makes the one decision about colour,
width and mode from that probe and the captured `Env`. The template keeps no
terminal detection, colour decision, sink, table layout or logging setup of
its own. Errors reach stderr and the exit code only through the kit's
`Sink::report`, which returns the `Exit` the error's kind calls for; the
template supplies only the remedy (`error.rs`).

The MCP surface is a second mapping onto the same commands, not a second
set. A tool's input is its command's clap `Args` struct, which also derives
`Deserialize` and `JsonSchema`, so the parser, `--help` and the tool's
schema come from one declaration (STD-01 R25); its description is the
command's summary. The tool's function wraps the input in the CLI's
`Command` and calls the same handler as the command line, so both reach the
core through `app::<app>::exec` and the kit's `cw_app::exec`; a tool holds
no rule, store call or file access. Its result is the value `--json` prints
(`Payload::json`), and a failure is the command's own error and code, which
`cw-mcp` answers as a tool error. The server runs against the runtime `run`
started from the captured `Env`, reads no environment of its own, and never
writes to stdout outside the protocol. Each call's `Origin` is the `mcp`
surface and the client's name, so the audit log tells the surfaces apart.
To add a tool for a new command, give its `Args` the same derives and add
one line to `tools()` in `mcp/mod.rs`; a test fails while a command has no
tool or a tool's parameters differ from its command's arguments.
