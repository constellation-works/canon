---
type: architecture
summary: How one canon invocation flows end to end through the three crates, with a page per crate.
reader: "Someone tracing a canon CLI or MCP invocation from entry to output"
question: "How does one canon command flow through the three crates, and where is each crate documented?"
created_date: 2026-11-25
updated_date: 2026-12-31
---

# Architecture overview

Every canon command except `completions` enters through `canon`, builds a runtime and runs an app in `canon-core`, then renders output back in `canon`; when an app needs persistent records, it accesses them through `canon-store`. Each crate has its own page below.

This folder describes the code as it is now. The enforced layering rules and dependency table live in the root [ARCHITECTURE.md](../../ARCHITECTURE.md); the [development rules](../development.md) restate which kit crate each crate may use.

For why the code is shaped this way, see the feature design docs on the [feature board](../design/FEATURES.md). For the template's original worked example, start with its [design](../design/_archived/scaffold/2_design.md).

## Components

| Crate | Page | Owns |
|---|---|---|
| `canon` | [canon.md](canon.md) | The binary, the CLI command tree, payload rendering, and the MCP server |
| `canon-core` | [canon-core.md](canon-core.md) | The 12 domain apps, pure canon format and lint, repository/subprocess adapters, and composition |
| `canon-store` | [canon-store.md](canon-store.md) | The data directory, SQLite database, schema migrations, private repositories, and record shapes |

## Data flow

One CLI invocation runs through seven stages, from process arguments to bytes on stdout:

1. **Entry.** `main` in [canon](canon.md) asks [canon-core](canon-core.md) to capture the process environment once (`capture_env`), reads the arguments once, and hands both to `canon::run`.
2. **Parse and decide.** `run` probes the streams, parses arguments with clap, lets `cw-cli` decide output mode, colour, and width from the probe and captured environment, opens the output sink, checks global flag conflicts, and starts logging. `completions` ends here: `run` checks the global flags and writes the script, with no logging, runtime or audit record.
3. **Compose.** `canon_core::start` resolves the data directory from `--root` and the environment, prepares a `Store` handle in [canon-store](canon-store.md) without doing I/O yet, and builds the `Runtime` (store, `PATH`, mirror and check settings, captured environment, clock, and audit log).
4. **Execute.** The command handler maps parsed arguments to its app's `Command` and calls `app::<app>::exec`, forwarding to the kit's chokepoint, `cw_app::exec`. The chokepoint writes the audit start line for a mutating command, runs the app's flow, and returns the outcome with its pending audit record.
5. **Store work.** `inbox` uses either `canon-store` or a configured command backend; `setup` records installation receipts in `canon-store`. Store-backed flows read through `Store::read` (or `read_before_write`), decide with pure rules, and commit in one `Store::write` transaction using private record repositories, except `setup`: it commits its decision in one `Store::write` before file writes (`Decision::start` → `setup().decide`), then publishes the receipt rows and retires the decision in a second `Store::write` after file writes (`Decision::apply` → `setup().replace`).
6. **Repository work.** Repository-focused flows read and write working trees, git objects, and scripts; they use `Store` for named locks or host config. `status` also reads inbox data through the inbox app.
7. **Render and settle.** The handler turns the outcome into a payload, renders it through the sink (a table, tab-separated lines, a text view, or JSON), and then settles the audit record (printing any `AuditWarning`). Failures go to stderr through the kit's error report, with the exit code their kind calls for.

### MCP server invocations

`canon mcp` enters the same path at step 3: `start` builds the `Runtime`, and `cw-mcp` serves tools on stdin and stdout. Each tool's input is its command's clap `Args`, and every call runs the same handler and `exec`, returning what `--json` prints (with any audit-outcome write warning carried in `audit_warnings`, leaving any payload `warnings` field untouched).

All commands except `setup` (excluded so an agent cannot edit its own harness configuration, STD-05), `completions` (CLI-only: it prints a script for the owner's shell) and `mcp` itself are exposed as MCP tools.
