---
type: guide
summary: "The code and test rules a change to canon follows beyond the adopted standards: layers, the kit, lints, boundaries, commands and MCP tools, auditing, output, environment, errors, contracts, store writes and tests."
reader: "A contributor or coding agent changing Rust code or tests under crates/"
question: "Which architecture, lint, surface, store, and test rules must a change under crates/ follow?"
created_date: 2026-11-29
updated_date: 2027-01-01
---

# Development rules

Changes under `crates/` keep canon's three-crate layering (`canon -> canon-core -> canon-store`) over `cw-kit`, pass workspace lints and boundary checks, route commands and Model Context Protocol (MCP) tools through one chokepoint, persist through `Store`, and test behavior in isolated temp roots.

Read this page before changing anything under `crates/`. The [agent guide](../AGENTS.md) holds the repository's standing rules and gates. For the layer map see [`ARCHITECTURE.md`](../ARCHITECTURE.md); for design and decisions see [`docs/design/0-canon/`](design/0-canon/); new features follow the [design conventions](design/CONVENTIONS.md).

## Contents

- [Code](#code)
- [Crates and the cw-kit](#crates-and-the-cw-kit)
- [Commands, MCP tools, and output](#commands-mcp-tools-and-output)
- [Errors, contracts, and the store](#errors-contracts-and-the-store)
- [Tests](#tests)
- [Citing code in docs](#citing-code-in-docs)

## Code

### Workspace lints

Lints come from `[workspace.lints]` in `Cargo.toml` and `clippy.toml`. CI runs Clippy with `-D warnings`.

| Rule | Standard |
| --- | --- |
| No `unwrap` or `expect` in production code | STD-02 R13 |
| No `print!` or `eprint!` (use `tracing`) and no `dbg!` | STD-02 R15 |
| No lock guard held across `.await` | STD-03 R1 |
| No wildcard arm on an enum match | STD-02 R27 |
| No narrowing `as` casts (truncation, sign loss, or wrap) | STD-02 R28 |
| Use `#[expect(..., reason = "...")]` over `#[allow]`; no `deny(warnings)` in source | STD-02 R35 |
| At most one `bool` parameter and at most seven parameters per function | STD-02 R36, R51 |
| Explicit `Rc`/`Arc` clones, no `Rc<String>`, and no read-only by-value parameter | STD-02 R38 |
| No one-letter binding, no glob import, and no undocumented public item | STD-12 R14, R15, R18 |
| Ordered top-level items and struct literal fields in declaration order | STD-12 R20, R23 |

### Boundaries and general source rules

Boundaries have one enforcement mechanism each ([`ARCHITECTURE.md`](../ARCHITECTURE.md#module-rules)):

- **Crate and module edges:** `scripts/check-dependency-direction.sh` checks crate edges from Cargo's package graph (`cargo metadata`) and module rules via grep and cycle checks.
- **File, environment, and process bans:** Clippy denies `disallowed_methods` and `disallowed_types` configured in `clippy.toml`.
- **Boundary exemptions:** Use a module-level `#![expect(..., reason = "...")]`, never `allow`, for `clippy::disallowed_methods` or `clippy::disallowed_types` only when that module directly uses a method or type on the corresponding ban list. Using `cw_testkit::TempRoot` or its child-process helpers alone does not require a boundary exemption at either level.
- **Exemptions in the Git tests:** The tests in `crates/canon-core/src/git/tests/` are the exception. They put item-level `#[expect(..., reason = "...")]` on the individual helpers and tests that call banned methods or use banned types, rather than a module-level expectation for the whole test module.
- **Not a boundary exemption:** The crate roots' test-only allowances for `clippy::unwrap_used` and `clippy::expect_used` are separate, and described in [`ARCHITECTURE.md`](../ARCHITECTURE.md#exemptions-and-test-only-dependencies).
- **Visibility and dependencies:** Default to `pub(crate)`, and pull workspace dependencies via `.workspace = true` (STD-02 R8, R9).
- **Test placement:** Unit tests live in a sibling `tests/` directory mirroring source file names and declared in its `mod.rs`; the crate-root `tests/` directory is integration only (STD-02 R19, R20).
- **Public text:** Never put internal task, friction, or record ids in help, examples, or messages; use placeholders such as `<id>` (STD-01 R23).

## Crates and the cw-kit

The workspace has three crates — `canon -> canon-core -> canon-store` — built over the `cw-kit` crates from `constellation-works/satellites`, each pinned to an exact crates.io version in the root `Cargo.toml`.

| Kit crate | Allowed in | Role |
| --- | --- | --- |
| `cw-base` | `canon-store`, `canon-core` | The one error type and clock (`canon-core` re-exports what a surface needs) |
| `cw-fs` | `canon-store`; `canon-core` in `worktree/` only | Data-directory file access; for `worktree/`, the rename that never replaces anything |
| `cw-sqlite` | `canon-store` only | SQLite database (`rusqlite` is reached only through its re-export) |
| `cw-app` | `canon-core` only | Chokepoint, captured environment, and audit log (`canon-core` re-exports surface types) |
| `cw-git` | `canon-core` only | Bounded `git` execution and commit/tree/blob reads |
| `cw-supervise` | `canon-core` only | Bounded child-process runner (named only in `script/`) |
| `cw-cli` | `canon` only | Terminal decision, output sink, error rendering, exit code, logging, and grouped help |
| `cw-mcp` | `canon` only | Stdio MCP server over typed tools |
| `cw-testkit` | Dev-dependency only | Private temp roots, isolated child runner, and goldens |

### Invocation and layer responsibilities

- **Entry (`main`):** Reads arguments once and captures the environment once through `canon_core::capture_env()` (`Env::capture()` in `crates/canon-core/src/environment.rs`; STD-02 R7 keeps every environment read out of `canon`). Clippy refuses every other read of the process.
- **Command handlers:** Map parsed arguments to the app's `Command`, call `app::<app>::exec` (one line forwarding to `cw_app::exec`), convert `Outcome` to a payload, render it, and settle the audit record; nothing else.
- **Core (`canon-core`):** Holds the apps ([`crates/canon-core/src/app/`](../crates/canon-core/src/app/)), each implementing `cw_app::App`, plus `composition.rs`, which builds the runtime from the captured `Env`. A store-backed flow loads from one store read, decides with the app's pure `rule`, and commits in one store write.
- **The one flow with two store writes:** `setup` changes provider files outside the store. A fresh setup or removal first commits its decision, then changes the files, then publishes the receipt and retires the decision in a second write (`crates/canon-core/src/app/setup/recovery.rs`, `Decision::start` and `Decision::apply`). A replay after an interruption finds the decision already stored and makes only the second.
- **Working-tree I/O:** Only `canon-core`'s `worktree/` module (STD-02 R47) reads or writes a repository's working tree, and only it may name `cw_fs` there. No other production module calls `std::fs`, except `canon-store`'s `prune.rs`, which removes an old diagnostic without losing a concurrent edit.
- **Store (`canon-store`):** `driver/sqlite/` configures the database (file and lock wait in `mod.rs`; `schema/` holds one module per table and the ordered step list) and returns `cw_sqlite::Db`. Each repository (one per record) holds SQL and row mapping; `contract/` holds record shapes; none holds an app's rule.
- **Record access:** `canon-core` reaches stored records only through `snapshot.<record>()` and `tx.<record>()`.

## Commands, MCP tools, and output

### Commands and MCP parity

A noun's flags and handlers live in one module under [`crates/canon/src/command/`](../crates/canon/src/command/). A large noun becomes a directory there with one file per verb.

Every command except the exemptions below and `mcp` itself is also an MCP tool in `crates/canon/src/mcp/`:

- **Shared declaration:** A command's clap `Args` struct derives `Deserialize` and `JsonSchema` as the tool's input, and one line in `tools()` maps it to the CLI's `Command` so the tool calls the same handler.
- **Commands with subcommands:** Each subcommand is one tool.
- **Parity and boundaries:** Add the MCP tool in the same change as a new command (a parity test fails otherwise). A tool never holds a rule, store call, or file access, and nothing in `mcp/` writes to stdout outside the stdio protocol.
- **Exemptions:** `setup` (it writes files loaded by an agent harness, so a tool would let an agent edit its own configuration, STD-05) and `completions` (it prints a script for the owner's shell, which no MCP client runs) are exempted. `NOT_TOOLS` in `crates/canon/tests/tool_parity.rs` names them; any new exemption needs a decision in [The MCP surface](design/0-canon/4_decisions.md#the-mcp-surface).

### Auditing

- **Exhaustive declaration:** Every mutating command is audited by declaring it in the app's `Command::audit` (the match is exhaustive, so every new command must decide).
- **Read-only commands:** Return `None` from `Command::audit` and never write (STD-01 R31).
- **Log contents and ownership:** Audit lines carry ids and error codes, never argument values or messages. The log and its line format belong to `cw_app::AuditLog`; canon writes no audit file of its own.

### Output and terminal ownership

On the command line, only `crates/canon/src/output/` touches stdout, stderr, TTY state, or color/format environment variables (STD-02 R15), and only through `cw-cli`.

- `lib.rs` probes streams once, `Terminal::decide` decides mode and color, and every byte of a command's output goes through `cw_cli::Sink`.
- `canon mcp` is the other path: `cw-mcp` speaks the protocol on stdin and stdout, and no tool result passes through the sink. A failure of the server itself is still reported through it.
- `tracing` diagnostics go to stderr on both paths, through the subscriber `lib.rs` initializes with `cw-cli` logging before either starts.
- `output/` holds payloads and each command's view (`cw_cli::Table` or detail text), never its own terminal check, color decision, table layout, or logging setup.
- stdout carries payload only (STD-01 R12).

### Environment variables

Every environment variable is declared once as a `canon_core::EnvVar`: either in `cw_app::env` (listed in `KIT_VARS`), or in the module that reads it (such as `canon_core::app::setup::VARS` in `crates/canon-core/src/app/setup/provider.rs`) and passed to `canon_core::env::table` inside `env_table()` in `crates/canon/src/lib.rs`.

Read each variable only through its declaration; no other source file spells its name as a string. `docs/reference/settings.md`'s variables table is generated from the declarations: after adding one, run `make goldens UPDATE=1`, or `make ci` fails (STD-01 R25).

## Errors, contracts, and the store

### Errors

- **Typed translation:** Each unit keeps a typed `thiserror` enum and translates it into `cw_base::Error` in one `From` impl beside the enum, stating its `Kind` and stable code (STD-02 R10 to R12).
- **No call-site conversion:** `exec` returns that one error type; nothing converts an error at a call site.
- **Rendering:** Errors reach stderr and the exit code through `cw_cli::Sink::report` (STD-01 R19, R20), which returns the `Exit` for the error's `Kind`. The surface maps no kind to a numeric code.
- **Remedies:** The surface supplies the remedy for ordinary errors (`crates/canon/src/error.rs#hint`, keyed on code and command). `usage_error` has no entry there, so a parse failure's remedy comes from its own rendering, not from `hint`.

#### Parse failures

`finish_parse_error` in `crates/canon/src/output/common/error.rs#finish_parse_error` branches on whether clap's rendering starts with `error: `. Both branches leave stdout empty and exit 2.

**Help-only (no `error:` prefix).** Only `canon` (`crates/canon/src/cli.rs#Cli`) and `canon inbox` (`crates/canon/src/command/inbox.rs#InboxArgs`) set `arg_required_else_help`. clap renders full help with no `error:` prefix (`DisplayHelpOnMissingArgumentOrSubcommand`) only when that command gets no arguments of its own: `canon`, `canon inbox`, `canon --json inbox` (the flag belongs to the root), `CANON_FORMAT=json canon inbox`.

- `help_only_usage_message` in `crates/canon/src/output/common/error.rs#help_only_usage_message` synthesizes the message from help's `Usage:` line (`'<command>' requires a subcommand; run '<command> --help' for available commands`), so the remedy sits inside `error` itself.
- In JSON mode the single `usage_error` object has that message as `error` and `hint: null`.
- In text mode `Sink::report` writes the `error:` line and the full help follows through `Sink::notice_lines`.

**Normal (`error:` prefix).** Every other parse failure: a missing required argument such as `canon inbox show` without `<ID>`, a missing subcommand once a flag is given to that command (`canon inbox --json`, `canon --json`, `canon --root .`), an unknown flag or subcommand.

- In text mode `Sink::report` writes clap's first line and the remaining named-argument, usage and tip lines (never full help) follow through `Sink::notice_lines`.
- In JSON mode `json_usage` in `crates/canon/src/output/common/error.rs#json_usage` joins the lines naming the missing argument or subcommands to `error` and puts the remaining usage and tip lines in `hint`.

### Contracts and schema migrations

`--json` field names and the store's persisted shape are contracts (STD-01 R10, STD-02 R16): add fields, never rename or retype them.

A schema change adds a named step to its table's module under [`crates/canon-store/src/driver/sqlite/schema/`](../crates/canon-store/src/driver/sqlite/schema/) and appends it to `MIGRATIONS` in `schema/mod.rs`, never renumbering a shipped step. Only `schema/` holds a statement that changes the schema (STD-03 R23).

### Store reads and writes

- **Writes:** Go through `Store::write`, one `IMMEDIATE` transaction via `cw_sqlite::Db::write` (the audit log is `cw-app`'s, appended under its own lock) (STD-03 R5, R6). Never rewrite a durable file in place.
- **Reads:** Observations go through `Store::read`, one strict read-only `cw_sqlite` reader taking no lock and creating or changing no file (pre-write checks in mutating flows may use `Store::read_before_write`).
- **Permissions:** Store state is owner-only and checked on every read and write.

## Tests

- **Behavior first:** Prefer integration tests or goldens first (STD-04 R23). Every test must exercise behavior (STD-02 R21); never write text-matching tests (`include_str!` plus `contains()` over source or copy).
- **Unit-test reason:** A unit-test file under `crates/*/src/**/tests/` (not `mod.rs`) that a change adds or modifies carries, in its leading `//!` doc, a line `//! STD-04 R23: <reason the boundary cannot prove this>` of at least six words. [How the reason is checked](#the-unit-test-reason-check) is below.
- **Regression tests:** Every fix includes a regression test through the real entry point (the built binary or public API), seen failing before the fix (STD-04 R1, R2).
- **Isolated temp roots:** Tests never touch real host state. Use `cw_testkit::TempRoot` for private roots, and run every child through `TempRoot::command` (environment cleared to `HOME`, `PATH`, `CANON_ROOT`, and `GIT_CEILING_DIRECTORIES`, with only named variables added, including the script-specific integration tests under `crates/canon/tests/`; STD-03 R20).
- **Goldens and testkit scope:** Compare goldens through `cw_testkit::Goldens` ([test support](../crates/canon/tests/support/mod.rs)). Keep `cw-testkit` as a dev-dependency only.
- **Executable fixtures:** Publish them with `support::write_executable`; its isolated copy process creates the executable inode without a writable descriptor in the multithreaded test process. Launch errors fail the test at once, with no retry.
- **Script subprocesses:** A gate script under `scripts/` starts Git only through `scripts/bounded_run/` (`git_run`), which holds it to a deadline and output limits, sweeps its process group before reaping it and stops it on SIGTERM, SIGHUP or SIGINT (STD-03 R11 to R15, R22). [The guard](#the-script-subprocess-guard) is below.
- **Child waits:** `CommandDeadline::output_with_deadline`, `ChildGuard::finish` and the fixture's `run`, `ok` and `git` share one 120-second budget (`CHILD_TIMEOUT`). [What it covers](#deadlines-of-test-children) is below.
- **Unix-only guard fallbacks:** When adding a guard that exists only on Unix, manually check that the fallback for other systems keeps clean operations working and does not weaken the ownership check, because Linux-only CI never executes that branch (PR 898).

### The unit-test reason check

`scripts/check-unit-test-reasons.py` runs in `make structure` against the merge base with `origin/agent-main` (else `agent-main`; with neither it prints `skip`).

- Any other Git failure (missing executable, a command past `CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT` seconds, default 60, or a nonzero exit) prints an `error` line and fails.
- Untouched files are not checked.
- It cannot judge whether the reason is true or the coverage duplicated; reviewers do.

### The script subprocess guard

`scripts/check-script-spawns.py` runs in `make structure` and rejects `subprocess` and `os` process creation, aliased imports included, in other `scripts/**/*.py` files.

- It resolves each module name in its lexical scope with `scripts/python_scope/`, where a parameter or local assignment hides an outer import and every import that binds the name in one scope counts.
- It does not follow `getattr`, a dynamic import or a module bound to another name.
- The template's `check-source-style.py` and the `scripts/test-*.py` tests are exempt.

A script imports the package after adding its own directory to `sys.path`, which `python3 -I` leaves out. A test that copies such a script copies the package too.

`scripts/check-module-cycles.sh` runs `cargo metadata` through `command_run` in the same package. When the root has a `Cargo.toml`, a Cargo that is missing, fails or passes `CHECK_MODULE_CYCLES_CARGO_TIMEOUT` seconds (default 60) exits 2. Without one it reads `crates/*/src` and starts no Cargo.

### The test-child guard

`scripts/check-test-children.py` runs in `make structure` and guards direct test child calls against a shrinking baseline. It scans Rust integration tests under `crates/*/tests/` and Rust unit tests under `crates/*/src/**/tests/`, and Python plugin tests.

- **Python:** Imports are resolved by the scope rules of `scripts/python_scope/`, which the script subprocess guard shares: a parameter or local assignment hides an outer import, every import that binds a name in one scope counts, and the order of reassignments is not tracked. A call is reported once, under the function its last such import names.
- **Rust:** Method matching is conservative; it cannot verify reaping, descendant cleanup, or helper correctness.
- **Baseline identities:** They use the path, method and a hash of the normalized Rust statement or Python call AST, with repeated entries for identical sites; diagnostics report current source lines for new calls. Editing a call requires resolving its stale baseline entry.

### Deadlines of test children

The shared `CHILD_TIMEOUT` budget starts after the spawn: the child's exit and its pipe drain must both finish within it, or the test panics.

- The spawn itself has no deadline. It makes one attempt and returns the error at once, `ExecutableFileBusy` included, so no helper retries a launch.
- A direct `Command::output()` or `status()` in a test waits with no deadline.
- The copy `support::write_executable` makes is owned by a `ChildGuard` and polled to its own `CHILD_TIMEOUT` deadline, which starts after its spawn. A copy still running then panics with `executable copy did not finish within`, and the guard kills it and waits at most 5 seconds to reap it.

## Citing code in docs

Cite code as `path#symbol` (such as `crates/canon-store/src/store.rs#try_hold`), never by line number: a line number is wrong as soon as the source above it moves.

`scripts/check-doc-line-citations.py` runs in `make docs-check`. In `docs/**/*.md` outside `docs/standards/`, it refuses a source path followed by `:<line>` or a line range, and a backticked `:<line>` follow-on.

Older citations are listed in `scripts/doc-line-citations.baseline`, keyed by document and citation text, so changing a number counts as a new citation. Replace such a citation with `path#symbol` and remove its entry; an entry with no matching citation fails, and none is added. The guard does not check that a cited line or symbol exists.
