---
type: architecture
summary: The crates, their allowed and forbidden edges, the shared layering rules, the dependency table, and links to each component's architecture page.
created_date: 2026-09-26
updated_date: 2026-11-30
---

# Architecture

The layer model that `scripts/check-dependency-direction.sh` enforces
(STD-02 R1, R6). A lower layer never imports a higher one. Adding a crate or
an edge changes this file and that script in the same commit. Every crate
and top-level module has its place in the linked component pages, and every
path written in code formatting exists (`scripts/check-architecture-map.sh`, STD-02 R43).

## Crates

```
canon  ->  canon-core  ->  canon-store
   |            |   |              |   |    |
   |            |   +--> cw-base <-+   |    +--> cw-fs -> cw-base
   |            |                      +--> cw-sqlite -> cw-fs, cw-base
   |            +--> cw-app -> cw-fs, cw-base
   |            +--> cw-git -> cw-supervise, cw-base
   +--> cw-cli -> cw-app, cw-base
   +--> cw-mcp -> cw-app, cw-base
```

`cw-base`, `cw-fs`, `cw-sqlite`, `cw-app`, `cw-git`, `cw-supervise`, `cw-cli` and `cw-mcp` are the cw-kit, with `cw-testkit` (test isolation, a
dev-dependency only), all from
[constellation-works/satellites](https://github.com/constellation-works/satellites),
a git dependency pinned in the root `Cargo.toml` to commit
`f4d461845683fd17a5e19e4f68688bf2b8bbb18d` (no release is published yet; moving the
pin is a change of its own). Every kit crate is pinned to that one rev.

| Crate | Kind | Owns | Internal and kit dependencies | Banned |
|-------|------|------|-------------------------------|--------|
| `canon` | binary `canon` | `main` (the one read of the arguments; it calls the core's `capture_env()` for the environment, STD-02 R7), argument declarations, the mapping from arguments to an app's `Command`, each command's human view, settling the audit record and printing its warning, the remedy for each error. CLI stdout, stderr and terminal access go through `cw-cli`: the terminal decision, sink, error rendering with the exit code, logging setup and grouped root help are the kit's. The second surface, an MCP server (`canon mcp`) with one tool per command and protocol output, is `cw-mcp`'s. | `canon-core`, `cw-cli`, `cw-mcp`; `cw-testkit`, `cw-mcp` (its `test-support`) and `canon-store` (its `test-support`) as dev-dependencies only | `canon-store` as a normal dependency, every other kit crate, `rusqlite`, `tracing-subscriber`, any terminal crate, `rustix` |
| `canon-core` | library | The apps, each a `cw_app::App`, and composition (the runtime every command runs against). | `canon-store`, `cw-base`, `cw-app`, `cw-git` (running `git`); `cw-testkit`, `cw-fs` (the capacity the kit's audit reader takes) and the store's `test-support` as dev-dependencies only | `cw-fs` as a normal dependency, `cw-sqlite`, `cw-supervise`, `cw-cli`, `cw-mcp`, `rusqlite`, `clap`, `tracing-subscriber`, any terminal crate, `tempfile`, `rustix` |
| `canon-store` | library | The data directory: the database's driver, one repository per record, the record shapes (`contract`), and the store's stable code for each of the kit's errors. No audit code or file: the audit log is `cw-app`'s. It names no file primitive and no SQLite crate of its own: it reaches the directory through `cw-fs` and the database through `cw-sqlite`, and names `rusqlite` only through its re-export. | `cw-base`, `cw-fs`, `cw-sqlite`; `cw-testkit` as a dev-dependency only | `cw-cli`, `cw-mcp`, `clap`, `tracing-subscriber`, any terminal crate, `tempfile`, `rustix`, `rusqlite` as a dependency of its own |

`scripts/check-dependency-direction.sh` reads these edges from Cargo's own
package graph (`cargo metadata --no-deps --locked`), so a quoted or renamed
dependency is seen by its package. It holds each crate's kit list: a normal
or build dependency on a `cw-*` crate outside it fails the check, and so
does a dev-dependency outside the kit list and the dev-only kit list. The
dev-only kit edges are `cw-testkit` from every crate (the private temp
root, the isolated child and the goldens of their tests; no non-test source
names `cw_testkit`). The binary's and the core's tests also take
`canon-store` with its `test-support` feature, which runs raw SQL on the
database, so a test can set up a store the public API never writes
while no crate outside the store names `rusqlite`. The binary names
`canon-core` and, for its two surfaces, `cw-cli` and `cw-mcp`, which no
other crate names. The core re-exports the store's record shapes as
`canon_core::contract` and the kit's error type as
`canon_core::Error` and `canon_core::Kind`, and what a surface needs
of `cw-app` (`Env`, `EnvVar`, `Origin`, `Surface`, `Finished`,
`AuditWarning`, and the `Runtime` alias), so a surface needs no second
dependency.

Why the crates are laid out by app, and why the foundation is the kit:
[docs/design/scaffold/4_decisions.md](docs/design/scaffold/4_decisions.md#the-template-is-laid-out-by-app-in-three-crates),
[the kit decision](docs/design/scaffold/4_decisions.md#the-foundation-is-the-cw-kit).

The module rows name allowed sibling imports; external crates are governed by the
crate table above. Submodule imports are also subject to the module rules below.

## Components

- [canon](docs/architecture/canon.md)
- [canon-core](docs/architecture/canon-core.md)
- [canon-store](docs/architecture/canon-store.md)

## The cw-kit (`cw-base`, `cw-fs`, `cw-sqlite`, `cw-app`, `cw-git`, `cw-supervise`)

Not part of this workspace: crates from
[constellation-works/satellites](https://github.com/constellation-works/satellites)
at the pinned commit. Each crate's README there is its contract.

- `cw-base`: `Error` wraps a unit's typed error whole, with a `Kind` and the
  project's stable code. Its `Display` and source chain are the typed
  error's own; `downcast_ref` gives the typed error back. `Kind` is
  exhaustive on purpose (`Usage`, `NotFound`, `Refused`, `Busy`, `Corrupt`,
  `Incompatible`, `Config`, `Io`, `Internal`), so a new kind breaks every
  surface's match until it decides.
- `cw-fs`: atomic write, append, bounded read, listing, removal, private
  directories, owner-only checks and one advisory lock with a deadline;
  mechanism only, knowing no record and no file name. Its `Error` has a
  `Kind` and no code: the store wraps it as `Error::Fs` and names a code for
  every variant.
- `cw-supervise`: runs a child in its own process group with a required
  deadline, a polite-then-forced stop and capped output, and clears its
  environment to what the caller names. canon reaches it only through
  `cw-git`.
- `cw-git`: runs `git` for one repository under `cw-supervise`, sealed (no
  system or global config, no hooks, no replace objects, discovery stopped
  at the root's parent) or as the operator, and reads commits, tree entries
  and blobs. Its `Error` has a `Kind` and no code: the core's `git/` maps
  every variant to canon's own error and code.
- `cw-sqlite`: one private SQLite database: WAL, owner-only files, a
  read-only reader per read (opt-in strict, which creates and changes no file),
  one `IMMEDIATE` write transaction per write, and
  an append-only list of migrations keyed on `PRAGMA user_version`;
  mechanism only, knowing no table. It bundles SQLite and re-exports
  `rusqlite`. Its `Error` has a `Kind` and no code: the store wraps it as
  `Error::Sqlite` and names a code for every variant.
- `cw-app`: the command path, mechanism only. `App` (what a program supplies:
  state, commands, which are audited, how to run one, what an outcome acted
  on), `exec` (the chokepoint) returning `Finished` (render, then `settle()`;
  a failed audit write is an `AuditWarning` value), `Runtime` and `Ctx` (the
  state, the clock, the origin), `Env::capture()` (the only read of the
  process environment; `Env::from_vars` for tests) and `env.app(name)` (the
  program's variables and data directory), and `AuditLog`
  (`<root>/audit.jsonl` under `<root>/.audit.lock`, identifiers only,
  versioned lines; the started line before a mutating command fails closed,
  the outcome line fails open with a warning).

## Module rules

Three mechanisms hold these rules, each where it is exact:

- **Cargo's package graph** (`scripts/check-dependency-direction.sh`, from
  `cargo metadata`): the crate edges in the table above, including the
  external crates a crate may not take.
- **clippy** (`clippy.toml`, with `clippy::disallowed_methods` and
  `clippy::disallowed_types` denied in `[workspace.lints.clippy]`): file
  access, the process environment and spawning or ending a process. Clippy
  resolves each call to its path, so an alias (`use std::env;` then
  `env::var(..)`, a renamed import, a re-export) is refused too, in every
  target, tests included. An exemption is a module-level
  `#![expect(..., reason = "...")]`, never an allow.
- **grep** over non-test sources (the same script): module-to-module rules,
  `crate::` imports (grouped ones too), `std::net`, and names that are not
  paths clippy can resolve. `rusqlite` and `cw_sqlite` are refused outside
  `canon-store` in tests too. The same script runs
  `scripts/check-module-cycles.sh`, which reads the `crate::`, `super::`
  and `self::` paths (including grouped `use` trees) into an import graph
  and fails on a cycle at any module level (STD-02 R6, R39); code both ends
  need moves to the lower module.

By clippy, in every crate:

- No `std::fs` function, no `std::path::Path` I/O method and no `std::fs`
  file, directory, metadata or permission type: the data directory's file
  access is `cw_fs`'s, named only by the store, and a repository's working
  tree is the core's `worktree/`, its one module-level exemption.
- No `std::env` function (`var`, `var_os`, `vars`, `vars_os`, `set_var`,
  `remove_var`, `current_dir`, `set_current_dir`, `home_dir`, `temp_dir`,
  `current_exe`, `args`, `args_os`) and no `Env::capture`: the environment
  is read once, in the core's `environment.rs`, and the arguments once, in the
  binary's `main.rs`; those are the two exemptions in production code.
- No `Command::output`, `status` or `spawn`, no `CommandExt::exec`, no
  `std::process::Child`, `exit` or `abort`: the template spawns no process
  (a project that must spawn one uses the kit's `cw_supervise`; here, the
  core's `git/` runs `git` through `cw_git`).
- Tests: an integration test file that sets up fixtures or runs the built
  binary expects the file and process bans for its whole module. A unit-test
  module keeps its file set-up in a `fixture` submodule that carries the
  expectation, so the tests themselves still cannot read the environment.

By the package graph: the store and the core take no path-finding crate
(`dirs`, `dirs-next`, `directories`, `home`), on top of their banned lists
above.

By grep:

- `canon-store`: nothing names `std::net`, `tempfile` or `rustix`, and
  `rusqlite` only as `cw_sqlite::rusqlite`.
  A statement that changes the schema (`CREATE`, `ALTER` or `DROP` of a
  table, index, view or trigger, `PRAGMA user_version`, a `Step`) appears
  only under `driver/sqlite/schema/`, and only `schema/mod.rs` declares a
  list of steps. No public item names a `rusqlite` or
  `cw_sqlite` type. Nothing names the audit log, its lock or `cw_app`.
  `contract/` imports no `driver`, `repository`, `Store`, file access
  or SQLite, and defines no `check_*` function and reads no clock. There is
  no db module and no file-system driver.
- `canon-core`: no `std::net`, `tempfile`, `rustix`, `cw_fs`,
  `cw_sqlite` or `rusqlite` anywhere. A record is reached through
  `snapshot.<record>()` or `tx.<record>()`; the store's `repository` module
  is private, so no repository path compiles here (visibility, not a grep).
  Every app's `mod.rs` forwards to `cw_app::exec::<`. No
  common, shared or util app. An app's `rule` names no
  `composition`, `cw_app`, `Ctx`, `Store`, `Snapshot` or `Tx`.
- Every crate: no source calls an app's `run` (`…App::run`) or writes the
  audit log (`AuditLog::new`, `.append(`, `cw_app::Pending`).
- `canon`: nothing names `canon_store`, `cw_base`, `cw_fs`, `cw_sqlite`, `cw_app` or `rusqlite`. `command/` names no `Env`, `Store`,
  `Ctx`, `Runtime::` or `start(`: it receives
  the runtime, never builds it. `output/` imports no `cli` or
  `command`.
- Only `canon/src/output/` touches stdout, stderr, `IsTerminal` or the
  color/format variables (`scripts/check-terminal-guard.sh`), and it does
  so only through `cw-cli`. The MCP server's stdio is `cw-mcp`'s, and
  nothing in `mcp/` writes to a stream.
- Every crate: module, source directory and source file names are singular
  (`scripts/check-singular-names.sh`, STD-12 R1), and the source style that
  stable rustfmt cannot check holds (`scripts/check-source-style.sh`, STD-12
  R12, R13, R16, R19, R21, R22, R26).
