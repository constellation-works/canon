---
title: Kit — Decisions
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-08
last_validated: 2026-11-27
status: Accepted
feature: kit
doc_role: decisions
type: design
summary: Each standard deviation and each rule left unexercised that the code and gate scripts of every kind of copy still carry, moved here from the example's decisions so that no kind loses the record.
tags: [kit, decisions]
paths: ["Makefile", "scripts/**", "crates/**"]
related_features: [kit]
---

# Kit — Decisions

Record a deviation here when the code or the gate script that carries it ships
in more than one kind of copy. A decision about the crates sits in a crates
region, which the `workspace` kind drops; the other decisions reach every kind.
A deviation that only the example carries stays in the example's decisions.
The template's `scripts/check-template.py`, which this repository does not
carry, holds each title below to the kinds that carry it.
See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for
the admission rule and the required `Cost:` line.

## Missing gate tools warn locally and fail in CI

**Recorded:** 2026-09
**Code anchors:** `Makefile` `missing_tool`, `test`, `goldens`, `deny`, `ci-fast`

### Context

STD-04@2 §R10 says a gate whose tool is missing fails, and §R12 puts every
parity check CI runs into the fast local gate, except those that need a
build. `cargo-nextest` (per-test timeouts, `--no-tests=fail`) and
`cargo-deny` are not installed everywhere a copy of this template is built.

### Decision

Deviation from STD-04@2 §R10 for local runs only: without `cargo-deny` the
supply-chain check is skipped, and without `cargo-nextest` the tests run
under `cargo test`, each with a warning naming the install command. Under
`CI=true` (set by GitHub Actions) either missing tool fails the gate, and CI
installs both at pinned versions. `ci-fast` runs formatting, the structure
checks, `standards-check`, the documentation checks and the plugin checks.
Checks that need a build stay out of it under STD-04@2 §R12, among them the
help and output goldens (`make goldens`) and Cargo.lock freshness (`--locked`
on every cargo build). `make ci-lint` and `make test` also run outside it.

### Consequences

- A fresh clone passes `make ci` with only cargo installed, and CI cannot
  pass with a gate missing.
- Cost: a local green `make ci` without those tools is weaker than CI's.

## standards-check warns locally and fails in CI

**Recorded:** 2026-09
**Code anchors:** `Makefile` `standards-check`; `.github/workflows/ci.yml` `STANDARDS_STRICT`

### Context

The adopted standards are vendored into `docs/standards/` by the
constellation's `sync-standards.sh`, which may run after the repository is
created. A fresh copy must still pass `make ci`, but a real project whose
standards were never vendored should not pass CI. STD-04@2 §R10 asks a gate
whose tool is missing to fail.

### Decision

Deviation from STD-04@2 §R10 for local runs only: without
`docs/standards/check.sh`, `make standards-check` prints a warning and the
command to run, and exits 0 — unless `STANDARDS_STRICT=1`, which CI sets, and
then it fails.

### Consequences

- The template and a just-created project pass `make ci` locally.
- Cost: a local `make ci` can pass while CI fails, until the standards are
  vendored.

## The vendored standards carry no project frontmatter

**Recorded:** 2026-11-25
**Code anchors:** `scripts/check-doc-frontmatter.py::documents`

### Context

STD-09@4 §R15 asks every Markdown document under `docs/` to open with
`type` and `summary`, and §R29 asks each such document for `created_date`
and `updated_date`. The vendored standards under `docs/standards/` are
Markdown under `docs/`, and most of them carry no such frontmatter (the
`STD-nn.md` files carry the canon's own). STD-09 also says an adopting repo
never edits its vendored copy, and `docs/standards/check.sh` fails on any
byte changed there.

### Decision

Deviation from STD-09@4 §R15 and §R29 for `docs/standards/` only:
`scripts/check-doc-frontmatter.py` skips the directory, and the template
adds no frontmatter to it. The alternative, adding frontmatter to the
vendored files, breaks the vendoring check and the rule never to edit them.

### Consequences

- Every other document under `docs/` is held to both rules.
- Cost: the vendored files stay outside the frontmatter check until the
  canon either carries the frontmatter itself or exempts vendored copies.

## Environment settings fall back rather than refuse

**Recorded:** 2026-09
**Code anchors:** the kit's `cw_cli::Terminal::decide` and `cw_cli::Logging::from_env`; `crates/canon/src/lib.rs::run`

### Context

STD-02@11 §R28 refuses a bad configuration value at load, naming the key.
STD-01@4 §R8 requires an unrecognized output-format variable to fall back
to `auto`, so one exported typo does not break every command in a shell.
The log filter is a side channel (STD-02@11 §R31).

### Decision

Deviation from STD-02@11 §R28 for the environment: an unrecognized
`CANON_FORMAT` means `auto`, and a `CANON_LOG` that does not parse is
reported once on stderr and replaced by `warn`. Command-line values are
validated when parsed (a numeric bound, a non-blank text) and refused as
usage errors naming the flag.

### Consequences

- A stray variable never stops a command.
- Cost: an unrecognized `CANON_FORMAT` gives no warning, by STD-01's
  rule.

## Usage errors keep clap's tips and usage line

**Recorded:** 2026-09
**Code anchors:** `crates/canon/src/output/common/error.rs::finish_parse_error`

### Context

STD-08@4 §R10 asks an error shown to a reader to say in one plain line what
failed, why and the next step. clap's usage errors are an `error:` line
followed by a tip or did-you-mean suggestion, the usage line and a pointer to
`--help`. STD-01@4 §R19 allows exactly this multi-line rendering for the
form of the error; STD-08 still reads it as more than one line.

### Decision

Deviation from STD-08@4 §R10: human usage errors retain clap's tips and
usage line, written after the first `error: …` line as a notice (exit 2). In
JSON mode a usage error is one `{"error","code":"usage_error"}` object like
every other error. Command errors include the resolved record ID or path when
those details explain the failure, as STD-02@11 §R26 requires.

### Consequences

- Wrappers still branch on exit code 2 and the stable `code`.
- Cost: a script reading human-mode stderr gets several lines for a usage
  error and one line for a command failure.

## cw_base::Error holds a boxed cause and carries no non_exhaustive

**Recorded:** 2026-11-24
**Code anchors:** the kit's `cw_base::Error`, `cw_base::Kind`; `crates/canon-store/src/error.rs` (`impl From<Error> for cw_base::Error`); `crates/canon/src/error.rs`

### Context

STD-02@11 §R10 says library code never returns `Box<dyn Error>` and that a
failure is classified from structure, never from a message. §R11 asks the
surface error type to be `#[non_exhaustive]` when it is part of a public API.
The store and the core both return the kit's `cw_base::Error`, which wraps a
unit's typed error in a boxed cause beside a `Kind` and a stable code, and
`Kind` is a plain enum.

### Decision

Three readings of the standard are deliberate. §R10: `cw_base::Error` holds
the box inside a typed struct built only through `Error::new` from the unit's
one translator, each unit keeps its typed `thiserror` enum intact behind it,
and a caller classifies by `Kind` and code or by `downcast_ref` to the typed
enum, never by message. §R11: `Error` has private fields and one constructor,
so it cannot be built or matched field by field from outside; `Kind` is not
`#[non_exhaustive]`, so that adding a kind breaks every match that must decide
about it, and the binary maps `Kind` to an exit code in one exhaustive match.
§R12: each unit translates with one `From` impl beside its enum.

### Consequences

- A new unit writes one translator, and a surface handles one type whatever
  the unit.
- Cost: a surface reaches a variant only by `downcast_ref`, and a new `Kind`
  is a breaking change for every surface that matches on it.

## Owner-only checks are no-ops without Unix modes

**Recorded:** 2026-09
**Code anchors:** the kit's `cw_fs::create_private_dir`, `cw_fs::inspect_dir`, `cw_fs::inspect_file`; `crates/canon-store/src/store.rs::Store::write`, `Store::read`

### Context

STD-05@1 §R8 wants state created owner-only regardless of the umask, and §R9
wants it refused when it is foreign-owned, writable by others, or reached
through a link. std has no safe way to get the effective uid, and Windows has
no mode bits; STD-05 says a platform without file modes meets both rules with
owner-only ACLs.

### Decision

Deviation from STD-05@1 §R8 and §R9 for platforms without Unix modes: the
data directory is created `0700` and the files `0600`, and every load refuses
foreign ownership, a group or other permission bit and a link, on Unix. On
other platforms the kit's `cw-fs` creates and checks nothing: its owner and
mode check returns success and its files are opened with the default access
list. Setting and checking owner-only ACLs would need a Windows security API
the kit does not take.

### Consequences

- Unix, where CI runs the template, meets both rules in full.
- Cost: on Windows a store is as private as its parent directory's access
  list makes it, and nothing refuses a store another user can read.

## Standard rules this template does not exercise

**Recorded:** 2026-09

### Context

The [adopted standards](../../standards/README.md) are pinned to the canon.
Some of their rules govern things this template's code does not do. A project
grown from the template must not read their absence as a waiver.

### Decision

The rules below govern things this template's code does not do. Each binds as
soon as it does, and this entry is edited then:

- No destructive verb, prompt, removed flag or default filter: STD-01@4 §R5,
  §R27, §R35 (and §R33's default-filter clause).
- No agent or script hand-off, no recovery path: STD-02@11 §R25, §R33.
- No async code or nested locks in canon's own crates: STD-03@3 §R1 (the await
  clause) and §R3. The MCP transport is the kit's `cw-mcp`, which is async
  (`cw-mcp/src/wire/handler.rs:42`); its locks are the kit's, not canon's. No
  function takes two of canon's advisory locks. The worktree lock is taken at
  `app/check/run.rs:111`, `app/sync/vendor.rs:158` and `app/adopt/declare.rs:23`;
  the store's named locks at `app/setup/flow.rs:71`, `:152` and
  `app/amend/canon.rs:378`. Each is taken in a function that takes no other.
- One store file, so no multi-store commit or replay: STD-03@3 §R8, §R9. Open
  point for the owner: `setup` writes provider files (`app/setup/flow.rs`,
  `install_files`) and then one receipt in the store (`commit`, `flow.rs:384`).
  The files are not a second store, so this entry does not claim §R8 covers
  them. canon has no recovery code for an interrupted `setup`; the store's
  damage probe refuses a damaged file (`canon-store/src/driver/sqlite/damage.rs`).
  Not filed.
- No detached process and no self re-exec: STD-03@3 §R16, §R19. No `setsid`
  or daemonizing in `crates/`, and no `current_exe()`; the tests run the binary
  as `CARGO_BIN_EXE_canon` (`crates/canon/tests/support/mod.rs:36`).
- No process-count or memory ceiling: the clauses of STD-03@3 §R22 that ask for
  one. canon sets wall-clock deadlines only (see below). Whether the sandbox or
  runtime that runs canon supplies a ceiling cannot be checked from this
  repository. Not filed.
- No capability-dependent tests: every test runs on every CI runner, so
  there is nothing to skip (STD-04@2 §R8).
- No authorization, surface-based permission check, plugins, listeners, consent
  or tokens: STD-05@1 §R3, §R4, §R16–§R19, §R21, §R22, §R25. The MCP read-only
  mark is a hint advertised to the client (`cw-mcp/src/tool/access.rs`), and
  nothing refuses on it. No socket or HTTP listener is in `crates/`; `canon mcp`
  is stdio. There is no consent, plugin registry or token.

Exercised rules, removed from the list above. Each names its call site, then
its compliance or the gap that carries the fix. A gap is a rule the code does
and does not meet.

- STD-03@3 §R1, slow-work clause: not met, gap. `check` holds the worktree lock
  shared across `check.sh`: taken at `app/check/run.rs:111`, the script run at
  `:142`, bounded by a 600 s deadline (`script/mod.rs:29`). `sync` holds the
  worktree lock exclusively from `app/sync/vendor.rs:158` to its return, across
  the sealed Git reads and the publication probe (`published`, `vendor.rs:316`,
  which runs `git ls-remote` against the canon URL at `git/mirror.rs:316`). This
  entry records no reading of the R1 exception, for a lock whose only job is to
  serialize that work; that call is the owner's. One gap covers both scopes:
  FR-0216 in the constellation inbox, and a task in canon's backlog that carries the fix. The
  store locks in `setup` and `amend` are not measured against R1 here; that is
  an open point.
- STD-03@3 §R2: the kit's supervisor is a recorded deviation; canon's own
  channels comply. Canon's test channels are `sync_channel`s
  (`crates/canon/tests/support/mod.rs:224`, `crates/canon-core/tests/sync.rs:160`);
  canon PR #234 moved the tests off `mpsc::channel`. The kit's supervisor
  keeps two unbounded channels at satellites rev `99619ff`
  (`cw-supervise/src/run/supervise.rs:86`, `src/run/reader.rs:30`); see
  [Supervisor channels are unbounded upstream](#supervisor-channels-are-unbounded-upstream)
  and the `canon.toml` deviation for it. The test modules' module-level
  `expect(clippy::disallowed_methods)` would not flag an unbounded channel in a
  test.
- STD-03@3 §R11–§R13: met, in the kit's supervisor. §R14 and §R15 are partly
  met; their caveats are below. Every canon child runs under
  `cw_supervise::Run`: `sh check.sh` (`script/mod.rs:106–112`), the inbox and
  scribe programs (`script/call.rs:82`), and every Git call through `cw-git`
  (`cw-git/src/run/mod.rs:153`). The kit makes each child a group leader
  (`cw-supervise/src/run/supervise.rs:57`, §R11), sends TERM, waits a grace and
  KILLs the group (`cw-supervise/src/lib.rs:46`, §R12), sweeps and reaps on every
  path (`lib.rs:54`, §R13), signals only its own live leader (§R14), and drains
  both streams under a byte cap (`script/mod.rs:112`, §R15). Caveat on §R14: the
  `Busy` error names a holder PID read from `/proc/locks` (`worktree/lock.rs`,
  `lock_holder`). It is diagnostic and never signalled, but §R14 asks for a start
  identity on a cross-process reference. Caveat on §R15's onward
  clause: the first stderr line in `Why::Exited` is cut from the capped bytes
  (`script/call.rs:102`, `first_line` at `:168`) with no truncation mark, and
  its full text is not kept. Not filed.
- STD-03@3 §R17, §R18, §R20 (tests): met. Tests wait in process under one
  deadline (`crates/canon/tests/support/mod.rs:235–290`); `ChildGuard` kills and
  reaps on drop (`support/mod.rs:210`, `:294`); each child runs through
  `TempRoot::command`, a cleared environment with only `HOME`, `PATH`,
  `CANON_ROOT` and `GIT_CEILING_DIRECTORIES` (`support/mod.rs:1–14`, `:87`).
- STD-03@3 §R22, wall-clock clause: met. Waits on children and Git have
  deadlines: `check.sh` 600 s (`script/mod.rs:29`), Git 300 s
  (`git/mirror.rs:27`), scribe 60 s (`app/inbox/import.rs:25`), and the inbox
  backend's `[inbox] timeout` (default at `app/inbox/host.rs:69`).
- STD-03@3 §R25, SHOULD: met. `setup` records a SHA-256 per installed file
  (`app/setup/rule.rs:36`, `flow.rs:267`) and updates or removes a file only
  while its bytes still match that digest (`rule.rs:51`, `:65`).
- STD-03@3 §R26, SHOULD: not met, recorded as a deviation rather than a gap.
  `canon mcp` is a long-lived stdio server (`crates/canon/src/mcp/mod.rs:43–44`)
  with no superseded marking. `canon.toml` `[[adopt.deviation]]` cites
  `docs/design/0-canon/4_decisions.md#a-running-canon-mcp-server-is-not-marked-as-superseded`.
- STD-03@3 §R27: met. `sync` resolves the default rev to one commit before it
  reads (`app/sync/vendor.rs:450`, with `DEFAULT_REV` at `:515`), and `fetch`
  does the same (`app/fetch/update.rs:27`).
- STD-03@3 §R28: met. `check` compares the lock pins and the declared
  `canon.toml` bytes it acts on. For a format-2 lock it also compares the
  vendored `check.sh` and vocabulary, which the run depends on
  (`app/check/run.rs:112–141`).
- STD-03@3 §R29: met. `setup` removes a file only while its bytes match the
  recorded digest (`rule.rs:65`, `flow.rs:287`). `amend` undoes a write only
  while the file holds the bytes it wrote (`app/amend/canon.rs:322–336`). The
  mirror creates its staging directory with `create_new_dir`
  (`git/mirror.rs:142`) and takes back only that one (`git/mirror.rs:486`).
- STD-03@3 §R30: met for the mirror. A failed clone is withdrawn, and the mirror
  is a cache its remote can refill (`git/mirror.rs:602`, `:617`).
- STD-03@3 §R31: not met, gap: a backlog task. Inbox `add` (`app/inbox/backend.rs:199`)
  maps a deadline stop to `inbox_backend_timeout` (`backend.rs:151`), a failure
  code, and scribe pickup logs a timeout as "scribe pickup not noted"
  (`app/inbox/import.rs:115`). Neither carries an idempotency key.
- STD-03@3 §R32: met for the mirror, not met for `status`. The mirror runs
  `fetch --prune origin` and settles before it reads (`git/mirror.rs:112–122`).
  `canon status` and `upkeep` judge behind or current against `origin/<branch>`
  in each operator clone without a fetch (`app/status/read.rs:258–268`, and
  `on_origin` at `:418–420`). Gap: a backlog task. canon never pushes or merges, so the
  compare-and-set and merge clauses do not apply.
- STD-05@1 §R1, §R2: met as a claim. The actor is `USER`, else `USERNAME`
  (`cw-app`'s `env.user()`, read at `crates/canon/src/lib.rs:86`). It is stored
  in the audit line's own field, and nothing authorizes on it.
- STD-05@1 §R10: met. A child gets a cleared environment and only named
  variables: `script::VARS` and `CALL_VARS` (`script/mod.rs:39`,
  `script/call.rs:15`). Git calls get the kit's Sealed profile (PATH only) or
  Operator profile with `FETCH_VARS` (`composition.rs:30`;
  `cw-git/src/profile/mod.rs:43–67`).
- STD-05@1 §R11: met, by judgment. No `CANON_*` variable is in any pass list. The
  `[inbox]` variable names are chosen by the operator in `canon.toml` and are not
  checked against that namespace.
- STD-05@1 §R12: not met for a URL with userinfo. canon passes no secret of its
  own in argv, but a mirror URL with userinfo goes into argv: `clone` at
  `git/mirror.rs:146` and `ls-remote` at `git/mirror.rs:316`. `supported`
  (`git/mirror.rs:694`) accepts such a URL and nothing refuses it. The URL is
  operator-supplied. Not filed: a gap or a deviation is the owner's call.
- STD-05@1 §R13, §R14: not met, gap: a backlog task. The inbox persists `NewItem.text`
  and `quote` verbatim (`app/inbox/rule.rs:29`), and no redactor exists under
  `crates/`. §R13 has no exception for content the caller asked to keep.
- STD-05@1 §R15: met. Operator credentials pass through, not copied: `FETCH_VARS`
  names `SSH_AUTH_SOCK`, `GIT_ASKPASS`, `SSH_ASKPASS` and the proxy and CA
  variables (`composition.rs:30`), and no credential is stored under `crates/`.
- STD-05@1 §R20: met. canon's own network calls are Git fetch, clone and
  `ls-remote` against the canon URL the operator declares in `canon.toml`
  (`git/mirror.rs:112–189`). `sync`'s publication probe is one of them
  (`git/mirror.rs:316`). `status` makes none.

### Consequences

- A reviewer checks a new feature against this list first.
- Cost: the list goes stale unless the change that starts doing one of
  these things also edits it.

## Supervisor channels are unbounded upstream

**Recorded:** 2026-12
**Code anchors:** `Cargo.toml` (`cw-supervise` at the satellites pin); `canon.toml` `[[adopt.deviation]]`

### Context

STD-03@3 §R2 requires every channel between concurrent threads to be bounded,
and its construction site to say what a full producer does. The kit's
supervisor, `cw-supervise` at satellites rev `99619ff`, creates two unbounded
`mpsc::channel()`s: the overflow signal in `src/run/supervise.rs` and the
reader completion in `src/run/reader.rs`. canon runs an adopter's `check.sh`
through the supervisor, so both channels are on canon's runtime path. The
change belongs to the satellites owner, and canon does not fork the kit.

### Decision

A deviation from STD-03@3 §R2 for these two channels only; canon's own
channels are bounded. The bound holds by construction rather than by the
channel: a run captures at most two streams, so it has at most two readers.
A reader sends at most one overflow signal, and only under `Overflow::Kill`
when its cap is exceeded, after which it stops. Each reader sends one
completion unit when its thread ends. So each channel carries at most two
messages per run.

### Consequences

- The deviation lasts until a satellites rev bounds both channels. The pin
  then moves, and this entry and its `canon.toml` deviation are removed.
- Cost: a third reader, or a second sender per reader, in the kit would make
  the bound false. A change of that shape must revisit this entry.
