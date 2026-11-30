---
type: architecture
summary: The crates, their allowed and forbidden edges, each crate's modules, and the rules the structure gates hold them to.
created_date: 2026-09-26
updated_date: 2026-11-27
---

# Architecture

The layer model that `scripts/check-dependency-direction.sh` enforces
(STD-02 R1, R6). A lower layer never imports a higher one. Adding a crate or
an edge changes this file and that script in the same commit. Every crate
and top-level module has its place here, and every path written in code
formatting exists (`scripts/check-architecture-map.sh`, STD-02 R43).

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
`33e08150ea6b6d057666c188944c8e62410e2dad` (no release is published yet; moving the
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

## `canon` (binary)

```
main.rs              Captures the environment and arguments and runs the CLI; imports the CLI and core crates.
lib.rs               Wires parsing, output, runtime and dispatch; imports cli, command, error, mcp and output.
cli.rs               Declares the root command and global flags; imports command and error.
command/             Maps command arguments to apps and payloads; imports error and output.
  <noun>.rs          arguments -> app::<app>::Command; exec; Outcome -> payload; render, then settle
  common/            command machinery two or more commands share
    input.rs         how a text argument is read from a tool's JSON: through the type's own FromStr
mcp/                 Serves commands as MCP tools; imports cli, command, error and output.
  mod.rs             tools(): each command's Args as the input, its summary as the description, its handler as the call; server, serve
output/              Renders payloads and command views through the kit; imports error.
  mod.rs             module wiring and re-exports only
  common/            output machinery two or more commands share
    terminal.rs      the terminal decision and the sink built from it
    payload.rs       the payloads every mode renders
    render.rs        finish, emit and audit warnings through the sink
    error.rs         error and usage-error rendering
  status.rs          the status payload and its table
  note.rs            the note payloads, the list table, the detail text, the priority's colour role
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

## `canon-core`

```
lib.rs               Exports the apps, runtime, environment and contracts; imports app, composition and environment.
app/                 Defines one app per subject; imports composition, format, git and worktree.
  init/
    mod.rs           Command, Outcome, Error, exec, as for status; InitApp: cw_app::App (audited)
    create.rs        one flow: canon.toml and the template, validated in memory, then written
    template/        the five files a new standard starts from, shipped in the binary
  lint/
    mod.rs           Command, Outcome, Error, exec, as for status; LintApp: cw_app::App (nothing audited)
    canon.rs         one flow: a canon's canon.toml and standards, from its working tree or a commit, linted
  status/
    mod.rs           Command, Outcome, Error, exec (forwards to cw_app::exec); StatusApp: cw_app::App (nothing audited)
    show.rs          one flow per command: the data directory and the store format, read-only
  note/              the example domain
    mod.rs           Command, Outcome, Error, exec, as for status; NoteApp: cw_app::App (audit, run, target)
    add.rs list.rs show.rs   one flow per command
    rule.rs          the note rules: the next id, a stored note from a new one, list selection
format/              Defines the canon format 1 and its lint; imports nothing from the apps.
  config.rs          canon.toml: [canon] and [adopt]
  frontmatter.rs     a rules file's frontmatter fields and binds
  rule.rs            the rule bullets and clusters; the numbers why.md, checks.md and CHANGELOG.md name
  index.rs           rules.toml, the facts of each rule
  wrap.rs            the one-line-per-block rule of a canon's Markdown
  lint.rs            the lint of a canon: every problem as a stable code and one line
git/                 Reads a repository's files at a commit from git objects; imports format and worktree.
worktree/            Reads and writes a repository's working tree beneath a root; imports format.
environment.rs       Captures the process environment once; imports no sibling modules.
composition.rs       Builds the runtime from the captured environment; imports no sibling modules.
```

- An app's public surface is `Command`, `Outcome`, its typed `Error` and
  `exec(runtime, origin, command) -> Finished<Outcome>`. `exec` is one line:
  it forwards to the kit's chokepoint, `cw_app::exec`, which starts the
  audit record of a mutating command (as a failure until the command reports
  otherwise), runs it, translates its error once and returns the result with
  the pending record. The surface renders the result, then settles the
  record. The app supplies what differs by implementing `cw_app::App` on a
  crate-private marker: its state (the `Store`), whether a command is
  audited, its dispatch (`run`), and its outcome's record id for the audit
  line. Nothing calls `run` but the chokepoint
  (`scripts/check-dependency-direction.sh`). A flow receives the kit's
  `Ctx` over the store, and reads the clock and the actor from it.
- A flow loads from one `store.read()`, decides with the app's pure `rule`,
  and commits in one `store.write(|tx| …)`, re-checking inside the closure
  anything that must be atomic with the write.
- An app may call another only through what its `mod.rs` exports. There is
  no common, shared or util app: code two apps need goes to the lower app.
- Errors: each unit keeps a typed enum for its own matching (the app's
  `Error`, composition's, the store's) and translates it into
  `cw_base::Error` in one `From` impl beside the enum, naming its `Kind` and
  its stable code. `exec` returns that type, whatever the app; `run` returns the app's typed one. An
  app's enum holds its own refusals and one `Store(#[from] cw_base::Error)`
  variant, so a flow uses `?` on a store call with no hand-written
  conversion. What crosses a crate boundary is `cw_base::Error`: every public
  store operation returns it, translated at the store's edge, and a caller
  that needs the store's variant gets it back with `downcast_ref`.
- `format/` is the canon format ([docs/format.md](docs/format.md)) as pure
  functions over bytes: a caller hands in a `Tree` of a canon's files, so a
  working tree and a git commit are linted alike. It reads no file and
  names no store type.
- `composition.rs` builds the runtime from the captured `Env`: the data
  directory is the kit's pure function of it (`--root` > `CANON_ROOT` >
  `$HOME/.canon`). Nothing in the core but `environment.rs` reads the
  process environment, and nothing discovers a path: the records are reached
  through the store and the audit log through the kit.
- `worktree/` is the one module of the core that touches a file: a canon's
  or an adopter's working tree is the core's subject, so finding, reading and
  parsing it live together (STD-02@11 §R47). It takes the root from its
  caller, reads no environment, never imports `app/`, and refuses a path that
  leaves the root or crosses a link (STD-05). The data directory stays the
  store's, through `cw_fs`.
- `git/` reads a commit's files from git objects, as canon's adapter over the
  kit's `cw_git::Git::sealed` (the child, its cleared environment, deadline,
  capped output and discovery confined to the root are the kit's). It takes
  the root and the search path from its caller and keeps canon's rules: the
  working tree's names, `.DS_Store` skipped, the size caps checked before any
  blob is read, the mapping to `Tree` and canon's error codes.

## `canon-store`

```
lib.rs               Exports store types; imports contract, driver, error, repository and store.
store.rs             Opens the store and coordinates reads and writes; imports driver, error and repository.
driver/              Sets up each storage mechanism; imports no sibling modules.
  mod.rs             one module per storage mechanism
  sqlite/mod.rs      the database: STORE_FILE (store.db), open() -> cw_sqlite::Db; no record query, no schema statement
  sqlite/damage.rs   the one probe: is a main file without its -wal and -shm a damaged database (immutable, read-only)
  sqlite/schema/
    mod.rs           MIGRATIONS: the one append-only ordered list of every table's steps, each named
    note.rs          the note table's steps as named items (CREATE_NOTE)
repository/          Holds record queries and row mappings; imports contract and error.
  mod.rs             Snapshot (one reader; path() and format()), Tx (one write transaction)
  note.rs            notes: the SQL and row mapping; all, get, bad records; put
contract/            Defines persisted record shapes; imports no sibling modules.
  note.rs            Note, NoteId (1 to NoteId::MAX), Title, Body, Tag, Priority, NoteError
error.rs             Defines store errors and bad-record reports; imports contract.
test_support.rs      Provides raw SQL for tests behind a feature; imports driver, error and store.
```

- **A driver sets one storage mechanism up once and returns a handle; a
  repository is one record's use of it.** `driver/sqlite/` holds only this
  project's part of SQLite and returns the kit's `cw_sqlite::Db`; the kit is
  the mechanism. Its `mod.rs` holds the file name and `open()`, with no
  query and no schema statement. Its `schema/` holds one module per table,
  each exporting that table's steps as named items, and in `schema/mod.rs`
  the one append-only `MIGRATIONS` list naming every step in order. A step
  added later to an earlier table goes at the end of that list; per-table
  lists are never concatenated, so no shipped step is renumbered (STD-03
  R23). A step that changes two tables lives in the file of the table it
  creates or alters, and `schema/mod.rs` still sets its place in the order.
  A statement that changes the schema appears only under `schema/`.
  A record's repository (`repository/<record>.rs`) holds its SQL and the
  mapping between a row and the contract types, run on the reader `Store::read` opened or the
  transaction `Store::write` began. There is no file-system driver, and no audit
  repository: the audit log is `cw-app`'s.
- **The record-access seam.** A caller reaches a record only through
  `snapshot.<record>()` in a read and `tx.<record>()` in a write. The
  `repository` module is private: its types reach a caller only through the
  crate root's re-exports.
  `Snapshot::path()` exposes the database path, and `Snapshot::format()` its
  format; `Store::root()` and `Store::path()` expose the store paths to apps.
  The public store error's `Sqlite` variant carries `cw_sqlite::Error`, but no
  `rusqlite` type or connection/document borrow escapes. Repository calls
  return owned values.
- **A second driver.** There is no trait per repository and no driver chosen
  at run time. When a second storage mechanism is added, `driver/<other>/`
  sets it up, and `repository/<record>.rs` becomes
  `repository/<record>/mod.rs` (the record's public surface, unchanged for
  the core), `<record>/sqlite.rs` and `<record>/<other>.rs`.
- One repository per record, never per command. The store holds no rule of
  any app: no next-id rule, no list selection, no validation beyond what a
  contract type enforces on itself.
- `contract/` holds shapes only: type definitions, the constructor or
  parser that enforces the type's own invariant, serde and `Display`. No
  function that decides across records, no `check_*`, no clock, no file and
  no SQLite.
- A write refuses a store holding bad records, so a bad record is repaired
  before records are added beside it; checks a flow wants before the data
  directory or the database exists run on its own read first.
- `Store` is one concrete type.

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
