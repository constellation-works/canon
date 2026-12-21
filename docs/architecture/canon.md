---
type: architecture
summary: "The canon binary crate as it is: the command line, each command's view, and the MCP server."
reader: "Someone adding or changing a CLI command, output view, error remedy or MCP tool in the canon crate"
question: "What does the canon binary crate own, how are its modules laid out, and how do CLI and MCP dispatch work?"
created_date: 2026-11-25
updated_date: 2026-12-21
---

# canon

The `canon` binary crate owns the CLI command tree, payload rendering, error remedies, and MCP server, delegating all domain rules and persistence to `canon-core`.

The [shared rules](../../ARCHITECTURE.md#module-rules) and [dependency table](../../ARCHITECTURE.md#crates) apply here, and the crate's module tree is [below](#canon-binary). For design intent, see the [feature board](../design/FEATURES.md) or the scaffold [design](../design/_archived/scaffold/2_design.md).

## What it owns

- The single read of process arguments, in `main`.
- The command tree: every command's arguments, help, and examples, declared once with clap.
- The mapping from parsed arguments to an app's `Command`, and from its `Outcome` to a payload.
- Each command's human view (a table or detail text) and its JSON representation.
- Surface-owned failures and the user-facing remedy printed for an error code.
- The MCP server: 23 tools (every command except `setup`, `completions` and `mcp`), with stdio protocol handled by `cw-mcp`.
- CLI payload and error output through `cw-cli`'s sink, with `cw-cli` initializing logging separately outside the sink.

## Main modules

| Module | Role |
|---|---|
| [main.rs](../../crates/canon/src/main.rs) | Captures the environment via `canon-core`, reads process arguments once, and calls `run` |
| [build.rs](../../crates/canon/build.rs) | Embeds the source commit in `CANON_VERSION` (for example, `0.1.0 (<short commit>)`, with `-dirty` for a modified tree, or the version alone without git metadata) |
| [lib.rs](../../crates/canon/src/lib.rs) | `run`, wiring argument parsing, terminal decision, logging, runtime startup, dispatch, and rendering |
| [cli.rs](../../crates/canon/src/cli.rs) | Root command, global flags (`--root`, `--format`, `--json`), conflict checks, and grouped root help |
| [command/](../../crates/canon/src/command/) | One module per noun for arguments and handlers, plus `change.rs` for shared change input and output |
| [mcp/](../../crates/canon/src/mcp/) | Tool registry (`tools()`), command-to-tool bridge, and stdio MCP server |
| [output/](../../crates/canon/src/output/) | Payloads, shared terminal/render/error helpers, and each command's human and JSON views |
| [error.rs](../../crates/canon/src/error.rs) | Surface-own error codes (`SurfaceError`) and code-keyed remedies (`HINTS` and `COMMAND_HINTS`) |

## Dependencies

`canon` depends on `canon-core` plus the kit's `cw-cli` (terminal probe and decision, output sink, error rendering, logging, grouped help, and shell completions) and `cw-mcp` (MCP server). It names no store, database, or file primitive; see [ARCHITECTURE.md](../../ARCHITECTURE.md#crates) for the full allowed and banned lists.

## Entry points

- **CLI executable (`canon`):** `main`, then `canon::run`.
- **MCP server (`canon mcp`):** `mcp::serve`, speaking MCP on stdin and stdout.
- **Library exports (for tests):** `run`, `every_command` (the clap command tree), `mcp_server` (the server over a `Runtime`), and `env_table` (the Markdown environment-variable table checked against `docs/reference/settings.md`).

## `canon` (binary)

```
main.rs              Captures the environment and arguments and runs the CLI; imports the CLI and core crates.
lib.rs               Wires parsing, output, runtime and dispatch; imports cli, command, error, mcp and output.
cli.rs               Declares the root command and global flags; imports command and error.
command/             Maps command arguments to apps and payloads; imports error and output.
  <noun>.rs          arguments -> app::<app>::Command; exec; Outcome -> payload; render, then settle
  change.rs          shared change-input reader (file, stdin `-`, or tool JSON) and written-change payload for amend and inbox
mcp/                 Serves commands as MCP tools; imports cli, command, error and output.
  mod.rs             tools(): each exposed command's Args as the input, its summary as the description, its handler as the call; server, serve
output/              Renders payloads and command views through the kit; imports error.
  mod.rs             module wiring and re-exports only
  common/            output machinery two or more commands share
    terminal.rs      the terminal decision and the sink built from it
    payload.rs       the payloads every mode renders
    render.rs        finish, emit and audit warnings through the sink
    error.rs         error and usage-error rendering
  completion.rs      `canon completions`: the kit's shell script, written verbatim to stdout
  adopt.rs amend.rs fetch.rs foresight.rs init.rs lint.rs setup.rs status.rs sync.rs   each command's payload and its table or text
  check.rs           the check payload and its text view, and with --by-rule the counts per rule and bounded findings table
  resolve.rs         the resolve payload and its text view
  certify.rs         the certify payload: each row written and the rows dropped; its table
  baseline.rs        the baseline payload: each entry the file holds and each one removed; its table
  due.rs             the due payload: each standard's totals and rule set, the batch's files and what each owes; its text view
  inbox.rs           an inbox item and its detail text; a listing, its bad rows and its table (gap and inbox share them)
  upkeep.rs          the upkeep payloads: a pass's candidates, a kept rule, a closed pass; their text views
  health.rs          the health payload: each reading, available with its values or unavailable with its reason; its text view
error.rs             Defines surface failures and remedies; imports no sibling modules.
```

### Command dispatch and terminal output

A command handler maps parsed arguments to an app's `Command`, calls `canon_core::app::<app>::exec` with the runtime and `Origin`, converts the `Outcome` into a payload, renders it, and settles the audit record (returning any `AuditWarning`). It opens no store, resolves no path, reads no environment variable, and enforces no domain rule.

`completions` has no handler in `command/` and no app: after the global flag check, `run` calls `output/completion.rs` and returns before logging or the runtime starts, so it needs no data directory.

`main` asks `canon-core` to capture the process environment once (`canon_core::capture_env()`, over `cw_app::Env::capture()`), then reads process arguments once; no environment read lives in this crate (STD-02 R7). `lib.rs` probes streams once and lets `cw-cli`'s `Terminal::decide` interpret `CANON_FORMAT`, `NO_COLOR`, `CLICOLOR_FORCE`, `TERM`, and `COLUMNS` to pick colour, width, and output mode; `cw-cli`'s logging setup reads `CANON_LOG`.

`canon` keeps no terminal detection, colour logic, sink, table layout, or logging setup of its own. Errors reach stderr and their exit codes only through `cw-cli`'s `Sink::report`, which returns the `Exit` for the error's `Kind`; `error.rs` supplies only the remedy text and surface-own error codes.

### MCP surface

The MCP surface is a second mapping onto the same commands, not a separate set; `setup`, `completions` and `mcp` have no tool. Each tool's input is its command's clap `Args` struct deriving `Deserialize` and `JsonSchema`, so the CLI parser, `--help`, and the tool's JSON schema share one declaration (STD-01 R25); its description is the command's clap summary.

Each tool wraps its input in `Command` and calls `command::run`, reaching `app::<app>::exec` and `cw_app::exec` with no rules, store calls, or file access of its own. It serializes `Payload` (the same value `--json` prints), attaches audit warnings under `warnings`, and reports command errors through `cw-mcp`.

The server runs against the `Runtime` that `run` started from the captured `Env`, reads no environment itself, and never writes outside `cw-mcp`'s stdio protocol. Each call sets `Origin` to the `mcp` surface and the client's name so the audit log distinguishes CLI and MCP invocations.

### Adding a command or MCP tool

To expose a new command as an MCP tool, give its `Args` struct the same `Deserialize` and `JsonSchema` derives and add one entry to `tools()` in `mcp/mod.rs`.

The parity test (`crates/canon/tests/tool_parity.rs`) fails if any command lacks a tool or if tool parameters diverge from CLI arguments. Two commands are intentionally excluded (`NOT_TOOLS`): `setup`, because it writes files loaded by an agent's own harness (STD-05), and `completions`, because it prints a script for the owner's shell, which no MCP client runs.
