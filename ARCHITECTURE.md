---
type: architecture
summary: The crates, their allowed and forbidden edges, the shared layering rules, the dependency table, and links to each component's architecture page.
reader: "Someone about to change canon's code or add a crate, module or dependency"
question: "Which crate owns each part of canon, which dependencies are allowed or banned, and what enforces those boundaries?"
created_date: 2026-09-26
updated_date: 2027-01-01
---

# Architecture

Canon splits into three crates — `canon` (CLI and Model Context Protocol, or MCP, surfaces), `canon-core` (apps and composition), and `canon-store` (storage and record shapes) — with one-way downward dependencies enforced by Cargo metadata, Clippy, and source guards.

A lower layer never imports a higher one (STD-02 R1, R6). Adding a crate or dependency edge updates this file and `scripts/check-dependency-direction.sh` in the same commit.

Every crate and top-level module has a documented place in its component page under `docs/architecture/`, and every path written in code formatting exists (`scripts/check-architecture-map.sh`, STD-02 R43).

## Contents

- [Crates](#crates)
- [Components](#components)
- [Module rules](#module-rules)
- [The cw-kit](#the-cw-kit)
- [Exemptions and test-only dependencies](#exemptions-and-test-only-dependencies)

## Crates

The layer graph flows downward from surfaces to apps to storage, resting on the shared foundation crates of the `cw-kit` (external `cw-*` crates from [constellation-works/satellites](https://github.com/constellation-works/satellites)).

```
canon  ->  canon-core  ->  canon-store
   |            |   |              |   |    |
   |            |   +--> cw-base <-+   |    +--> cw-fs -> cw-base
   |            |                      +--> cw-sqlite -> cw-fs, cw-base
   |            +--> cw-app -> cw-fs, cw-base
   |            +--> cw-fs -> cw-base (worktree/ only)
   |            +--> cw-git -> cw-supervise, cw-base
   |            +--> cw-supervise
   +--> cw-cli -> cw-app, cw-base
   +--> cw-mcp -> cw-app, cw-base
```

Each crate's allowed internal dependencies, allowed `cw-kit` dependencies, dev-only dependencies, and banned crates are enforced from Cargo's package graph:

| Crate | Kind | Owns | Normal internal and kit deps | Dev deps and test-only features (policy / declared) | Banned |
|---|---|---|---|---|---|
| `canon` | binary `canon` | CLI and MCP surfaces | `canon-core`, `cw-cli`, `cw-mcp` | `cw-testkit`; dev feature `cw-mcp` (`test-support`); on Linux, `rustix` (`use-libc`) | `canon-store`, every other `cw-*` crate, `rusqlite`, `libsqlite3-sys`, `tracing-subscriber`, any terminal crate, `rustix` (normal) |
| `canon-core` | library | Apps and composition | `canon-store`, `cw-base`, `cw-app`, `cw-fs` (`worktree/` only), `cw-git`, `cw-supervise` | `cw-testkit`; dev feature `canon-store` (`test-support`) | `cw-sqlite`, `cw-cli`, `cw-mcp`, `rusqlite`, `libsqlite3-sys`, `clap`, `tracing-subscriber`, any terminal crate, `tempfile`, `rustix`, path-finding crates |
| `canon-store` | library | Storage and record shapes | `cw-base`, `cw-fs`, `cw-sqlite` | `cw-testkit` | `cw-cli`, `cw-mcp`, `clap`, `tracing-subscriber`, any terminal crate, `tempfile`, `rustix`, `rusqlite` directly, `libsqlite3-sys`, path-finding crates |

The banned path-finding crates on `canon-store` and `canon-core` are `dirs`, `dirs-next`, `directories`, and `home`. The banned terminal crates are `anstream`, `anstyle`, `termcolor`, `terminal_size`, `crossterm`, `owo-colors`, and `colored`.

`canon-core` re-exports everything a surface needs so `canon` takes no second domain or storage dependency:

- Store types: `canon_core::contract`, `BadRecord`, `BadRecordReason`, and `RecordLocator`.
- Error types: `canon_core::Error` and `canon_core::Kind` (from `cw-base`).
- Command-path and composition types: `APP`, `Runtime`, `State`, `start`, `capture_env`, `env`, `Env`, `EnvVar`, `Origin`, `Surface`, `Finished`, and `AuditWarning`.

`canon-core` uses the external `unicode-ident` library to validate Cargo package names in the format 2 reader without launching Cargo.

`scripts/check-dependency-direction.sh` reads edges from `cargo metadata --no-deps --locked`, catching quoted or renamed dependencies by package name. A normal or build dependency on an unlisted `cw-*` crate fails, as does any `cw-*` dev-dependency outside the crate's allowed kit and dev-only kit lists (other dev-dependencies are unrestricted).

Why the workspace splits into three crates by app, and why it rests on the `cw-kit`, is recorded in the scaffold decisions: [three-crate layout](docs/design/_archived/scaffold/4_decisions.md#the-template-is-laid-out-by-app-in-three-crates) and [the cw-kit decision](docs/design/_archived/scaffold/4_decisions.md#the-foundation-is-the-cw-kit).

## Components

Each crate has its own architecture page documenting its modules, entry points, and internal boundaries. For the end-to-end flow of one command across all three crates, see [docs/architecture/README.md](docs/architecture/README.md).

| Crate | Page | What it covers |
|---|---|---|
| `canon` | [docs/architecture/canon.md](docs/architecture/canon.md) | CLI command tree, argument-to-app mapping, output views, remedies, and MCP server |
| `canon-core` | [docs/architecture/canon-core.md](docs/architecture/canon-core.md) | Domain apps, pure canon format and lint, worktree/git/script adapters, and composition |
| `canon-store` | [docs/architecture/canon-store.md](docs/architecture/canon-store.md) | Data directory, SQLite driver and schema steps, private repositories, and record contracts |

Module rows on each component page name allowed sibling imports; external crates follow the table above, and submodule imports follow the module rules below.

## Module rules

Three mechanisms enforce module and boundary rules, each where it is exact:

| Mechanism | Source of rules | What it enforces |
|---|---|---|
| Cargo package graph | `scripts/check-dependency-direction.sh` (`cargo metadata`) | Allowed internal and `cw-kit` crate edges and banned external crates |
| Clippy | `clippy.toml` and `[workspace.lints.clippy]` | File access, process environment, process spawning/exit, unbounded channels, and std streams |
| Source grep and cycle check | `scripts/check-dependency-direction.sh` and companion scripts | Module-to-module imports, `crate::` trees, `std::net`, import cycles, terminal vars, naming, and style |

### Clippy bans across every crate

`clippy::disallowed_methods` and `clippy::disallowed_types` are denied workspace-wide. Clippy resolves every call to its path, catching aliases (`use std::env;` then `env::var`), renamed imports, and re-exports in every target, including tests.

- **Filesystem:** No `std::fs` functions, `std::path::Path` I/O methods, or `std::fs` file, directory, metadata, or permission types. Data-directory (local store and audit folder) I/O goes through `cw-fs` in `canon-store`, except the [diagnostic removal](#production-and-build-time-exemptions) in `prune.rs`; repository working-tree I/O goes through `crates/canon-core/src/worktree/`, which takes one call from `cw-fs`, the rename that never replaces anything.
- **Environment and arguments:** No `std::env` functions (`var`, `var_os`, `vars`, `vars_os`, `set_var`, `remove_var`, `current_dir`, `set_current_dir`, `home_dir`, `temp_dir`, `current_exe`, `args`, `args_os`) and no `cw_app::Env::capture`.
- **Processes:** No `Command::output`, `status`, or `spawn`, no `CommandExt::exec`, and no `std::process::Child`, `exit`, or `abort`. Git runs through `cw-git` under `cw-supervise`; an adopter's (a repository adopting standards from a canon) `check.sh` and configured programs run through `cw-supervise`.
- **Channels and streams:** No `std::sync::mpsc::channel` (use bounded channels, STD-03 R2), and no `std::io::stdout`, `std::io::stderr`, or `std::io::IsTerminal::is_terminal` outside `cw-cli`.

### Source-level rules by crate

Non-test source scans and companion scripts in `make structure` hold the rules Clippy cannot state. `scripts/check-module-cycles.sh` parses `crate::`, `super::`, and `self::` imports (including grouped `use` trees) and fails on any import cycle (STD-02 R6, R39); shared code moves to the lower module. With a `Cargo.toml` at the root it takes the crates from `cargo metadata`, and exits 2 when that fails or passes its deadline.

- **`canon-store`:** No `std::net`, `tempfile`, or `rustix`; `rusqlite` only via `cw_sqlite::rusqlite`. No `db` module and no file-system driver. No public item names a `rusqlite` or `cw_sqlite` type (or `Connection`, `Transaction`, `Reader`, or `Db`), and no non-test code (comments aside) names `cw_app`, the audit log (`<root>/audit.jsonl`, `<root>/.audit.lock`), or its types (`AuditEvent`, `AuditStatus`, `AuditLine`, `AuditGuard`). Doc comments in `crates/canon-store/src/lib.rs` and `crates/canon-store/src/store.rs` mention `cw_app` to explain that audit ownership lies outside the store; `scripts/check-dependency-direction.sh` skips `//` comment lines and `tests/` directories.
- **`canon-store` schema and contracts:** Schema-changing statements (`CREATE`, `ALTER`, `DROP` on tables, indexes, views, or triggers, `PRAGMA user_version`, or `Step`) live only under `driver/sqlite/schema/`, and only `schema/mod.rs` lists steps. `contract/` imports no `driver`, `repository`, `Store`, file access, or SQLite, defines no `check_*`, and reads no clock.
- **`canon-core`:** No `std::net`, `tempfile`, `rustix`, `cw_sqlite`, or `rusqlite` in non-test code, and `cw_fs` only in `worktree/` (`rusqlite` and `cw_sqlite` are refused outside `canon-store` in tests too, comments aside). `cw_supervise::` is named only in `script/`, outside `tests/` directories and comments. The store's `repository` module is private, so records are reached only via `snapshot.<record>()` or `tx.<record>()`.
- **`canon-core` apps and format subdomains:** Every app's `mod.rs` forwards to `cw_app::exec::<`. No app's `mod.rs` declares a `pub` or `pub(crate)` submodule: another app reaches an app only through what its `mod.rs` re-exports. Each app in `app/` and each subdomain in `format/` may import only the direct siblings declared in [docs/architecture/canon-core.md](docs/architecture/canon-core.md) and enforced by `scripts/check-dependency-direction.sh` (STD-02 R61). An app's `rule` module imports no `composition`, `cw_app`, `Ctx`, `Store`, `Snapshot`, or `Tx`. There is no `common`, `shared`, or `util` app.
- **`canon`:** No non-test code (comments aside) names `canon_store`, `cw_base`, `cw_fs`, `cw_sqlite`, `cw_app`, or `rusqlite` (`scripts/check-dependency-direction.sh` checks `crates/canon` while skipping `//` comment lines and `tests/` directories). As an explicit doc-comment exception, `crates/canon/src/mcp/mod.rs` names `cw_app::exec` in its `//!` comment describing the delegation path through `canon-core`, and `crates/canon/tests/dependency_direction.rs` uses `cw_app::exec` in test fixture strings. `command/` names no `Env`, `Store`, `Ctx`, `Runtime::`, or `start(` (it receives the runtime). The `check` handler names neither `script::Ended` or its variants nor `script::DEADLINE`: it takes a script's failure from the `check` app's `Outcome::failure`. `output/` imports no `cli` or `command`.
- **Streams and terminals:** Only `crates/canon/src/output/` writes stdout/stderr or reads presentation variables via `cw-cli`, except `crates/canon/src/lib.rs`, which calls `cw_cli::Probe::detect()` once to probe streams and `cw_cli::Logging::from_env(env, APP).init()` to initialize stderr logging. `scripts/check-terminal-guard.sh` bans `use` imports of `io::stdout`/`io::stderr` and literal `"NO_COLOR"`, `"CLICOLOR_FORCE"`, `"TERM"`, `"COLUMNS"`, and `CANON_FORMAT` outside `crates/canon/src/output/` (and `tests/`), while `clippy.toml` bans direct calls to `std::io::{stdout, stderr}` and `IsTerminal::is_terminal`. `mcp/` writes nothing to stdout outside the protocol: stdout carries only `cw-mcp`'s MCP protocol stream, while `tracing` diagnostics emitted by `mcp::call` go to stderr through the subscriber `lib.rs` initializes before serving MCP — separately from `output/`'s CLI rendering of payloads and errors through the sink, which does not write the MCP stream.
- **Chokepoint, naming, and style (every crate):** No non-test code (comments aside) calls `…App::run` directly or writes the audit log (`AuditLog::new`, `.append(`, `cw_app::Pending`, `cw_app::audit::`). Module, directory, and file names are singular (`scripts/check-singular-names.sh`, STD-12 R1), and shell style by `scripts/check-source-style.sh` (STD-12 R2, R4, R5). The Rust layout rules that rustfmt cannot check (STD-12 R12, R13, R16, R19, R21, R22, R26, R27) are not local: the vendored `docs/standards/STD-12-source-style/checks/source_style.py` checks them, run by `docs/standards/check.sh` (`make standards-check`, part of `make ci-fast`).

## The cw-kit

The `cw-kit` crates live outside this workspace in [constellation-works/satellites](https://github.com/constellation-works/satellites). The root `Cargo.toml` pins each of the nine crates to an exact crates.io version. Each crate's README in `satellites` is its contract.

| Kit crate | Used by | Role |
|---|---|---|
| `cw-base` | `canon-store`, `canon-core` | Shared `Error` wrapper, exhaustive `Kind`, and clock |
| `cw-fs` | `canon-store`; `canon-core` in `worktree/` only | Atomic file writes, bounded reads, private dirs, owner-only checks, advisory locks, and a rename that never replaces anything |
| `cw-sqlite` | `canon-store` | Private WAL SQLite database, strict read-only reader, `IMMEDIATE` writes, and bundled `rusqlite` |
| `cw-app` | `canon-core` | Command chokepoint (`exec`), `App` trait, `Runtime`, `Ctx`, `Env`, and `AuditLog` |
| `cw-git` | `canon-core` | Bounded `git` runner (sealed or operator profile) and typed commit/tree/blob reads |
| `cw-supervise` | `canon-core` | Process-group child runner with deadline, polite-then-forced stop, output cap, and cleared env |
| `cw-cli` | `canon` | Terminal probe and decision, output sink, error rendering, logging, and grouped help |
| `cw-mcp` | `canon` | Stdio MCP server over typed tools (`test-support` feature for in-process tool tests) |
| `cw-testkit` | all crates (dev) | Test isolation: private temp roots, isolated child runner, and golden comparisons |

Key kit contracts that canon's crates rely on:

- **`cw-base`:** `Error` wraps a unit's typed error whole with a `Kind` and canon's stable code. `Display` and `source()` stay the typed error's own; `downcast_ref` recovers it. `Kind` is intentionally exhaustive (`Usage`, `NotFound`, `Refused`, `Busy`, `Corrupt`, `Incompatible`, `Config`, `Io`, `Internal`) so every surface handles each variant explicitly.
- **`cw-fs`:** Mechanism only, knowing no record or file name: atomic write, append, bounded read, directory listing, removal, private directories, owner-only checks, one advisory lock with a deadline, and `rename_new`, which refuses a taken name and judges no owner or mode. Its `Error` carries a `Kind` and no code; `canon-store` wraps it as `Error::Fs` and assigns every code, and `canon-core`'s `worktree/` maps a `rename_new` failure to its own error.
- **`cw-sqlite`:** Mechanism only, knowing no table: one private SQLite database in write-ahead log (WAL) mode with owner-only files, opt-in strict read-only readers (creating and changing no file), `IMMEDIATE` write transactions, and append-only `PRAGMA user_version` migrations. It bundles SQLite, re-exports `rusqlite`, and `canon-store` wraps its `Error` as `Error::Sqlite` with codes.
- **`cw-git` and `cw-supervise`:** `cw-git` runs `git` under `cw-supervise`, either sealed (no system/global config, no hooks, no replace objects, discovery stopped at the root's parent) or with the operator's profile, and `canon-core`'s `git/` maps every `cw-git` error variant to canon's codes. `canon-core`'s `script/` calls `cw-supervise` directly for an adopter's `check.sh` and configured inbox backends or scribe. For `check.sh`, `script/` captures stdout and stderr separately with a 1 MiB cap per pipe (so up to 2 MiB may be held transiently in memory during capture), inspects all captured stderr for cannot-run and refused-run diagnostics before trimming, and enforces one aggregate 1 MiB output and display cap before counting, display, or baseline writes: either stream alone may use the full 1 MiB, and combined output past 1 MiB is marked truncated and trimmed to 1 MiB, keeping up to the first 64 KiB of stderr and trimming stdout when needed.
- **`cw-app`:** Command-path mechanism only: `App` (state, commands, audit policy, dispatch, target id), the `exec` chokepoint (single command entry point returning `Finished` to render then `settle()`, with failed audit writes as `AuditWarning`), `Runtime`/`Ctx` (state, clock, origin), and `Env::capture()` / `Env::from_vars` with `env.app(name)` (program variables and data directory).
- **`cw-app` audit log:** `AuditLog` writes versioned lines (checking actor, target, and instruction IDs as identifiers; time, surface, command, and error code are written as given) to `<root>/audit.jsonl` under `<root>/.audit.lock`. For mutating commands, the start line fails closed before the command runs, and the outcome line fails open with an `AuditWarning`.

## Exemptions and test-only dependencies

Production and build-time exemptions from `clippy::disallowed_methods` and `clippy::disallowed_types` use a module-level `#![expect(..., reason = "...")]`, never `allow`. The three crate roots (`crates/canon/src/lib.rs`, `crates/canon-core/src/lib.rs`, and `crates/canon-store/src/lib.rs`) use `#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used, reason = "..."))]` for unit tests, and `crates/canon-core/src/format/config.rs` and `crates/canon-core/src/git/tests/` use item-level `#[expect(..., reason = "...")]`.

### Production and build-time exemptions

- **Directory open flags (`crates/canon-core/src/worktree/`):** Only `worktree/` uses `libc` on Unix for `O_DIRECTORY` and `O_NOFOLLOW` when retaining created directory handles during rollback.
- **Working-tree I/O (`crates/canon-core/src/worktree/`):** Exempt from the `std::fs` and `Path` I/O bans, because a repository's working tree is `canon-core`'s subject (STD-02 R47).
- **Diagnostic removal (`crates/canon-store/src/prune.rs`):** The one production `canon-store` module exempt from the `std::fs` bans. It uses a plain cross-platform `std::fs::rename` to move a diagnostic to its private name, as recorded by the STD-03 R29 deviation; `cw_fs::rename_new` is not a substitute because it refuses a taken name and is available only on Linux/macOS filesystems that support it. The module also uses `symlink_metadata` to check name occupancy, `hard_link` and `remove_file` to restore a file without replacing a concurrent file at its original name, and a held `std::fs::File` descriptor to detect late edits. Its other file operations go through `cw-fs`.
- **Environment and arguments:** `crates/canon-core/src/environment.rs` is the sole production exemption for `Env::capture()`, and `crates/canon/src/main.rs` is the sole production exemption for `std::env::args_os()`.
- **Build script (`crates/canon/build.rs`):** Exempt from `clippy::disallowed_methods` at build time only, to read `CARGO_MANIFEST_DIR` and run `git` to embed `CANON_VERSION`; it is not part of the runtime binary.

### Test exemptions and dev-only edges

- **Test modules:** An integration test file or unit test module needs a file-level `#![expect(..., reason = "...")]` for `clippy::disallowed_methods` or `clippy::disallowed_types` only when it directly uses a method or type on the corresponding ban list. Creating a fixture with `cw_testkit::TempRoot` or using its child-process helpers does not by itself need a boundary exemption. The Git tests use item-level `#[expect(..., reason = "...")]` for their listed operations. The crate-root test-only allowances for `unwrap` and `expect` are separate; no unit test currently uses a separate `fixture` submodule.
- **Dev-only kit edges:** Every crate takes `cw-testkit` as a dev-dependency only (no non-test source may name `cw_testkit`). `canon` enables `cw-mcp`'s `test-support` feature for in-process MCP tests. On Linux, `canon` also takes `rustix` with its `use-libc` feature, so that the init tests can hook the rename `cw-fs` makes through libc. Cargo turns the feature on only when it builds `canon`'s tests; a release build calls the kernel directly.
- **Raw SQL in tests:** `canon-core` takes `canon-store` with its `test-support` feature in `[dev-dependencies]` so tests can construct database states the public API never writes while keeping `rusqlite` confined to `canon-store`. `crates/canon/Cargo.toml` does not depend on `canon-store` even in tests.
