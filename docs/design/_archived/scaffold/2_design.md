---
title: scaffold — Design
owner: claude
created_date: 2026-09-26
updated_date: 2026-12-05
last_validated: 2026-11-27
status: Deprecated
feature: scaffold
doc_role: design
type: design
summary: How canon is layered, how an invocation flows from argv to bytes, how the store stays consistent, what the audit log records, and which gates hold each standard in place.
tags: [canon, cli, architecture]
paths: ["crates/**", "scripts/**", "Makefile"]
related_features: [canon]
---

# canon — Design

The current implementation: layering, the life of one invocation, the store,
and the gates. The output and store contracts are specified in
[specs/output-contract.md](specs/output-contract.md) and
[specs/store.md](specs/store.md); the product design is in
[../0-canon/2_design.md](../../0-canon/2_design.md).

## 1. Layering

Three crates laid out by app over the cw-kit (why:
[4_decisions.md](4_decisions.md#the-template-is-laid-out-by-app-in-three-crates),
[the kit](4_decisions.md#the-foundation-is-the-cw-kit)).
`canon` holds both surfaces: `cli` (the root flags), `command` (one
module per noun, holding its subcommands, flags and help, and mapping its
arguments to an app's `Command` and the `Outcome` to a payload), `output`,
and `mcp`, which serves every command as a tool of the kit's `cw-mcp` over
the same handlers.
`canon-core` holds the apps (`app/note/`: `Command`, `Outcome`, `Error`,
`exec`, one flow per command and the pure `rule`: the next id and list
selection), each implementing the kit's `cw_app::App`, and `composition`
(the runtime every command runs against, built from the environment `main`
captured: the data directory, the store, the clock and the audit log). The
command path itself is the kit's `cw-app`: the chokepoint every app's `exec`
forwards to, the captured environment and the audit log. `canon-store` owns
the data directory: the `Store` facade (one read, one write transaction)
over `driver/sqlite/` (the notes database's file and lock wait, and in
`schema/` one module per table and the one ordered step list, handed out as
a `cw_sqlite::Db`; no query), one repository per record
(`note`: the notes' SQL and row mapping) and the record shapes in
`contract/`; it holds no audit code and no audit file. A driver sets
one storage mechanism up once and returns a handle; a repository is one
record's use of it. The core reaches a record only through
`snapshot.<record>()` and `tx.<record>()`. The foundation is the cw-kit from
[constellation-works/satellites](https://github.com/constellation-works/satellites),
pinned to commit `99619ff5476e2ac78d5519eb5ac7bba3ca2375c7`: `cw-base` (the
one error type every unit translates its typed error into, with its `Kind`
and stable code), which the store and the core name; `cw-fs` (appends,
locking and private-state checks, mechanism only) and `cw-sqlite` (one
private SQLite database, mechanism only, re-exporting `rusqlite`), which
only the store names; and `cw-app` (the chokepoint, `Env` and the audit log),
which only the core names and re-exports what a surface needs of. No library has clap or terminal access. The crate and module rules are in
[ARCHITECTURE.md](../../../../ARCHITECTURE.md), and
`scripts/check-dependency-direction.sh` enforces them from source text
alone, so it runs in `make ci-fast` without compiling.

## 2. The life of an invocation

1. `main` has the core capture the environment once
   (`canon_core::capture_env()`, over the kit's `Env::capture()`, the
   only read of the process environment, which STD-02 R7 keeps out of the
   CLI crate) and hands it to `run` with
   the arguments, which parses them with `Cli::parse_args`. `--help`/`--version` go to
   stdout (exit 0); a usage error goes to stderr (exit 2) through the kit's
   `Sink::report` — as one JSON object when the raw arguments or
   `CANON_FORMAT` asked for JSON.
2. The kit (`cw-cli`) decides once, from one probe of the streams and the
   captured `Env`, the output mode (flag > `CANON_FORMAT` > auto), color
   (`NO_COLOR`, `CLICOLOR_FORCE`, `TERM`, TTY, for stdout and stderr each)
   and width (`COLUMNS`, else the terminal's size; terminals only), and
   opens the `Sink` every byte goes through. Nothing in the template asks
   these questions; `scripts/check-terminal-guard.sh` rejects any attempt.
3. `canon_core::start` builds the runtime: the kit resolves the data
   directory from the captured `Env` (`--root` > `CANON_ROOT` >
   `$HOME/.canon`), and the runtime holds the store there, the system
   clock and the audit log in the same directory. A failure here is reported
   like any command error and audits nothing. The surface names its client
   as an `Origin`: the CLI surface, and the actor the environment claims
   (`USER`, else `USERNAME`).
4. The noun's handler maps the parsed arguments to the app's `Command` and
   calls `app::note::exec`, which forwards to the kit's chokepoint,
   `cw_app::exec`, written once for every app and every surface; the app
   supplies its parts by implementing `cw_app::App`. If the command is
   audited the chokepoint starts its record (section 5); then the command's
   flow loads from the store, decides with the app's rules and commits in one
   write. An app's typed error crosses into the one error type through the
   app's translator, inside the chokepoint. The handler takes the result
   from the returned `Finished`, turns an `Outcome` into a payload
   (`Payload::Notes` or `Payload::Note`) with an optional stderr notice and any
   bad-record warnings, and `output::finish` renders it. Only then does the
   handler settle the audit record, so the line follows the output, and a
   line that could not be written comes back as an `AuditWarning` that the
   surface prints on stderr after the payload or JSON error object, leaving
   the exit code alone.
5. `output::finish` hands the payload to the sink (writing any bad-record
   warnings and notices to stderr in every mode), or has the kit report the
   error (an `error: …` line and a `hint:` line when the surface knows the
   fix, or `{"error","code","hint"}` in JSON mode) with the exit code its
   kind calls for. A closed reader ends the writes, not the command, and
   the process exits 0 with no message.

stdout carries only the payload. Notices (nothing matched, the list was cut,
`added note <id> to <file>`), errors and `tracing` logs (`CANON_LOG`,
default `warn`; an unparseable filter is reported and ignored; the kit's
`Logging`) go to stderr.

## 3. Rendering

Every mode renders from the payload (`NoteSummaryPayload` for default `note
list`, omitting `body`; `NotePayload` for `note show`, `note add`, and `note
list --include-body`); the layout is the kit's `Table`. `table` is
borderless, one header row, two-space gutters, the ID column right-aligned,
absent cells as `-`, priority colored by role (high → warn, low → muted)
when color is allowed (the `note show` detail view is uncoloured: the kit
escapes its text whole). On a terminal with a known width the TITLE (and,
with `--include-body`, BODY) column shrinks and ends in `…`; `note show`
and `--json` always carry the full values. `plain` (auto in a pipe) is one
tab-separated line per record without a header; a piped `note show` and `note
add` end that line with the body. `json` is one document on one
line; for a list it is always the envelope `{"notes", "total", "truncated",
"warnings"}`. A single-record list is still a table; an empty list prints
nothing (or the envelope with no notes) plus one stderr line naming the
filters. Filters apply before `--limit` (which defaults to 20, or `--all` for
every match), and a cut list says so on stderr in every mode.

## 4. The store

The notes live in one SQLite database, `store.db`, with SQLite's
`store.db-wal` and `store.db-shm` beside it, opened through the kit's
`cw_sqlite` (WAL, `synchronous = FULL`, owner-only files, no link followed).
Its schema is the driver's append-only `MIGRATIONS` list in
`driver/sqlite/schema/mod.rs`, naming each table's steps from
`schema/<table>.rs` (version 1: one
`STRICT` `note` table, timestamps as RFC 3339 UTC text, tags as a JSON
array in a text column checked by `json_valid`), keyed on
`PRAGMA user_version`. Every read and write first checks that the data
directory belongs to this user, is open to no group or other permission bit
and is not a link; the kit checks the database and its sidecars the same
way. A refusal names the `chmod` that fixes it.

An observation opens one strict read-only connection that holds one read
transaction, so every query in one command sees one committed version; it
takes no lock, changes no note and creates, rebuilds and changes no file,
including the `-wal` and `-shm` (STD-01 R31). A database whose `-wal` or
`-shm` is missing is refused with `store_wal_unavailable` rather than read
around, and the next write creates them. A missing data directory or
database reads as an empty store and creates nothing. Each row
is mapped to the contract types at the construction boundary with no
default: a row whose text is not valid UTF-8 or whose title, tag, priority
or timestamp fails validation is
isolated as a `BadRecord` (`store_bad_record`) naming its id and reason;
reads return the valid notes plus per-record warnings, `show <bad id>` fails
with that record's error, and `add` refuses while any bad record exists, so
a bad record is repaired before anything is added beside it.

The `add` flow reads the store once before touching anything, so a refused
store leaves nothing behind, and closes that read (an ordinary read, which
never refuses for a missing `-wal` or `-shm`, so `add` repairs a store whose
observations are refused). It then calls
`Store::write`, which creates the data directory (`0700`), opens the
database (creating it `0600` and running any schema step it lacks), begins
one `IMMEDIATE` transaction (waiting up to 10 seconds for another writer,
then `store_locked`), refuses a store with bad records, and runs the flow:
it assigns the next id (`rule::next_id`: checked max id + 1, refusing with
`note_id_exhausted` at `NoteId::MAX`, SQLite's largest integer) and puts the
note. The transaction commits when the flow succeeds and rolls back when it
fails. A database at a newer schema version is refused for reads and writes
(`store_too_new`) and left as it is.

## 5. The audit log

Every command that changes durable state is audited; today that is `note
add`. The app's `Command::audit` declares it per command with an exhaustive match, so a
new command does not compile until it decides. Read-only commands are not
audited, because they must not write (STD-01 R31).

The audit log is the kit's: `cw_app::AuditLog`, written only by the
chokepoint's record; the template holds no audit code of its own. For an
audited command `cw_app::exec` appends a `started` line before the flow runs
(`status` `unknown`), so the start is on disk even when the command returns
early or panics. The surface settles the record after `output::finish` has
rendered: the kit appends an `outcome` line with the same `id` and a `status`
of `success` or `failure`, carrying the note id on success (`App::target`) and
the stable error code on failure. A start with no outcome stays `unknown`.
Both lines go to `<root>/audit.jsonl` through `cw_fs::append` under the kit's
`<root>/.audit.lock` (apart from the database, so a lock timeout on a note
write still records its failure line within one deadline), creating the file
`0600`. A read-only command creates no file and takes no lock.

Each line is `{"format": 6, "phase", "id" (started and outcome only), "at",
"surface", "self_reported_actor", "euid", "command", "status", "target",
"instruction_session", "instruction_message", "error_code", "duration_ms"}`:
identifiers only, never argument values or error text (STD-05 R13). `phase` is
`standalone`, or `started` and `outcome`, which share the pair's `id`.
`surface` is `cli` or `mcp`. `self_reported_actor` is the client's claim, never
an identity: on the command line the user the captured environment names
(`USER`, else `USERNAME`), and through a tool the client's name from its
handshake; `null` when there is none and `<invalid>` when the claim is not an
identifier. `euid` is the host process's effective user ID, `null` where the
platform has none. `instruction_session` and `instruction_message` name the
instruction a command was given, when one was. The kit reads every format from
1 on, through upgrade steps for the lines earlier builds of the template wrote,
and refuses to append to a log whose newest line is in a newer format than it
writes. The
log is a side channel, so it fails open (STD-02 R31): a line that cannot be
written comes back to the surface as an `AuditWarning`, printed as
`warning: …` on stderr after the command's own output or JSON error object,
and never changes the command's result or exit code.

## 5a. The MCP surface

`canon mcp` serves every command as a tool of the kit's `cw-mcp` on
stdin and stdout, until the client closes its input. It starts the same
runtime as any command (`--root`, `CANON_ROOT`, then `$HOME/.canon`)
and reads no environment of its own.

- A tool is named by its command's path (`status`, `note_add`), described
  by the command's summary, and takes the command's clap `Args` as its
  input: the struct also derives `Deserialize` (unknown fields refused; a
  text value parsed by its type's `FromStr`, as clap does) and
  `JsonSchema`, so the schema advertises the same parameters, help and
  allowed values as `--help` (STD-01 R25, R36).
- The tool's function wraps the input in the CLI's `Command` and calls the
  command's handler, which runs `app::<app>::exec` and the kit's
  `cw_app::exec` and settles the audit record. Its result is the value
  `--json` prints; a failure is the command's own error, answered as a
  tool error with the template's code and `isError: true`. Bad-record and
  audit warnings are logged to stderr and also carried in the tool result's
  `warnings` field (skipped records as `{record, reason}` on `note_list` and
  `note_show`, and an audit-write failure message on mutating tools); nothing
  in the surface writes to stdout, which carries the protocol.
- Each call's `Origin` is the `mcp` surface and the client's name, so the
  audit log tells the surfaces apart.

## 6. Gates

| Gate | Make target | Holds |
|------|-------------|-------|
| `cargo fmt --check` on stable, with `rustfmt.toml` at `max_width = 100` and only stable options | `ci-fast` | formatting (STD-12 R11); an option stable rustfmt calls unstable fails the gate |
| `check-architecture-map.sh` | `ci-fast` | the architecture map (STD-02 R43): every crate from `cargo metadata` has a section in its component page, `docs/architecture/<crate>.md`, linked from `ARCHITECTURE.md`, and each of its top-level modules is named there, every path the doc writes in code formatting exists, and every crate root and top-level module begins with a `//!` line |
| `check-dependency-direction.sh` | `ci-fast` | crate edges from Cargo's package graph and module layering by grep (STD-02 R1–R6), no import cycle at any module level, grouped imports included (`check-module-cycles.sh`; R6, R39), no `std::net` in the store or the core, `rusqlite` only in the store and only through `cw_sqlite`, schema statements only in `driver/sqlite/schema/` and step lists only in its `mod.rs`, every app's `exec` forwarding to `cw_app::exec` and no audit code outside the kit, no clock-defaulted timestamps (R16), retired paths stay gone (R17) |
| `check-test-modules.sh` | `ci-fast` | every sibling unit-test file is declared (STD-02 R19) |
| `check-terminal-guard.sh` | `ci-fast` | one owner for streams, TTY and color env, including imported `stdout`/`stderr` (STD-01 R12, R17) |
| `check-singular-names.sh` | `ci-fast` | module names (paths and `mod` declarations), source directories and source files are singular; `tests`, `examples` and `benches` only where Cargo and STD-02 R19 fix them (STD-12 R1) |
| `check-source-style.sh` | `ci-fast` | what stable rustfmt cannot check: blank lines between the module doc, the use block, top-level items and impl methods (STD-12 R12), lines of at most 100 characters apart from one string literal or URL, with `rustfmt.toml` failing at any other `max_width` (R13), one module per `use` (R16), a comment before each `rustfmt::skip` (R19), each type followed by its impls with the standard library's traits before the project's (R21), an inherent impl's members in the standard's order (R22), no `super::super` (R26); both scripts run `check-source-style.py`, whose header lists the known limits |
| `check-private-task-ids.sh` | `ci-fast` | public tree excludes private task IDs outside the vendored canon |
| `check-readme.py` and `generate-feature-board.py --check` | `ci-fast` | README size and local links, contained inside the repository after symlinks (STD-09 R2, R12), the design feature board (STD-06 R9) |
| `check-doc-frontmatter.py` | `ci-fast` | valid YAML frontmatter with `type` and a one-sentence `summary` on every root and `docs/` Markdown document but `README.md`, the agent files and the vendored standards (STD-09 R15), with `created_date` and `updated_date` as dates in order and no legacy date key (R29; the vendored standards are skipped, a recorded deviation); the numbered design docs' fields and a known `status` (STD-06 R4) |
| `check-doc-links.py` | `ci-fast` | every relative and root-relative link, image path and heading anchor in the documents `check-doc-frontmatter.py` covers resolves inside the repository after symlinks, with `check-readme.py`'s parser (STD-09 R17) |
| `generate-doc-index.py --check` | `ci-fast` | `docs/INDEX.md` is what the script renders from the summaries of those documents outside the feature design folders, which the feature board (`docs/design/FEATURES.md`) lists instead; `make doc-index` rewrites it, and `scripts/init.sh` regenerates it for a copy (STD-09 R16) |
| `docs/standards/check.sh` | `ci-fast` (`standards-check`) | vendored standards (warns until vendored; fails in CI) |
| `clippy --all-targets -D warnings` with the STD-02 lint table and its adoptable additions, plus STD-12's lints and `clippy.toml` | `ci-lint` | no unwrap/expect/print/dbg, no lock across await, no wildcard enum arms, no narrowing `as`; every suppression an `#[expect]` with a reason (`allow_attributes`, `allow_attributes_without_reason`; STD-02 R35), at most one bool parameter (`fn_params_excessive_bools`, `max-fn-params-bools = 1`; R36), at most seven parameters (`too_many_arguments`, `too-many-arguments-threshold = 7`; R51), visible `Rc`/`Arc` clones, no `Rc<String>` and no by-value parameter that is only read (`clone_on_ref_ptr`, `rc_buffer`, `needless_pass_by_value`; R38); no one-letter binding (`min_ident_chars`, no allowed idents; STD-12 R14), no glob import (`wildcard_imports`, `enum_glob_use`; R15), every public item documented (`missing_docs`; R18), a file's modules, `use` items, macros, constants, types and functions in that order (`arbitrary_source_item_ordering`, the groups in `clippy.toml`; R20), a struct literal in declaration order (`inconsistent_struct_constructor`; R23); and, through `clippy.toml`'s `disallowed_methods` and `disallowed_types` (denied), no `std::fs` call, `std::path::Path` I/O method or file type, no `std::env` read, no `Env::capture` outside the core's `environment.rs` and no argument read outside `main.rs`, and no spawned or ended process, aliases and tests included, each exemption a module-level `#![expect]` |
| `cargo deny check` | `ci-lint` | advisories, licenses, sources |
| nextest `--no-tests=fail` (timeouts in `.config/nextest.toml`, no retries), then `cargo test --doc` | `test` | behaviour, and runnable doc examples |
| help and output goldens from the built binary, and the MCP `tools/list` golden | `goldens` | the public surfaces (STD-01 R24) |
| `check-template.py` (the template's own; removed by `scripts/init.sh`) | `ci-fast` (`structure`) | the example is removable: note-named paths and note references only in the `example` entries and regions of `scripts/template-manifest.txt`, balanced region markers, every file with markers listed |

Every Cargo target says it skips while `cargo metadata` reports no packages, so
a `workspace` copy passes `make ci` from its first commit. The template's
own workflow (`.github/workflows/template.yml`) fails a pull request that
changes a shipped file without raising `version` in `template.toml`
(`scripts/check-template-version.sh`) and runs `scripts/init.sh` for each
kind on a scratch copy, checks that none of the template's name or summary
is left, then runs `make ci` there; the workflow goes with `init.sh`.
Cargo builds and tests pass `--locked`. When Cargo's advisory cache is
read-only, the supply-chain check uses `target/cargo-deny/advisory-dbs`.
Missing gate tools warn locally and fail under `CI=true`; locally,
`make ci` ends with a line naming each gate it skipped for a missing tool.
CI runs `make ci` on Linux and macOS with a 30-minute job timeout and pins
actions, the toolchain (`rust-toolchain.toml`, which the workflows read) and
tools. Its `msrv` job checks every target with the oldest supported Rust,
`rust-version` in `Cargo.toml` (`make msrv`). A newer push to a pull request
cancels the run it supersedes. Dependabot proposes crate and action updates
as one grouped pull request per ecosystem, a week after a release.

## 7. Concerns & Honest Limitations

- Terminal width comes from exported `COLUMNS`, read from the environment
  captured at start. It controls table truncation
  and wrapping of root command summaries on a terminal. Piped help keeps
  one line per command. Sampling an unexported terminal width needs a
  dependency (`terminal_size`) the template does not take.
- Usage errors keep clap's multi-line rendering in human mode
  ([4_decisions.md](4_decisions.md#usage-errors-keep-claps-rendering); the STD-08 deviation is in [the kit's decisions](../../kit/4_decisions.md#usage-errors-keep-claps-tips-and-usage-line)).
- Under plain `cargo test` (nextest absent) there is no per-test timeout;
  only the CI job timeout bounds a hang.
- A note-write lock timeout (`store_locked`) names no holder: SQLite's locks
  record no owner ([the decision](4_decisions.md#a-note-write-lock-timeout-names-no-holder),
  a deviation from STD-03@2 §R7). The audit lock is the kit's (`cw-app` over `cw-fs`), and
  its holder record is the kit's best effort.
- `note list` and `note add` read every row: fine for thousands of notes. A
  domain that outgrows that adds a query to the notes repository.
- The ownership and mode checks are unix-only; on Windows they are no-ops.
- The audit log grows without bound and has no reader command; rotating or
  querying it is left to the domain (`AuditLog::read` reads it within a
  cap). A crash mid-append can leave a torn last line: the kit's reader
  leaves it out and its next append closes it with a line break.
- An audit line records that a command ran, not that its output reached the
  reader: a `note add` whose stdout write then fails is still `success`,
  because the note was written.
- A store holding any bad record remains readable (valid notes plus stderr
  warnings), but writes refuse until the bad record is fixed by hand with
  SQL ([4_decisions.md](4_decisions.md#bad-note-records-are-isolated-on-read-and-block-writes)).
- In a writable data directory a read may rebuild `store.db-shm` (SQLite's
  index) and creates a missing `store.db-wal` (empty) or `store.db-shm`,
  owner-only, as SQLite needs them to read a WAL database. In a read-only
  directory a read writes nothing.
