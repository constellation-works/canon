---
title: Kit — Decisions
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-10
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
**Audited:** 2026-12-08 against STD-03@3 and STD-05@1

### Context

The [adopted standards](../../standards/README.md) are pinned to the canon.
Some of their rules govern things this template's code does not do. A project
grown from the template must not read their absence as a waiver.

### Decision

These rules are met trivially today because the code does not do what they
govern. Each binds as soon as it does, and this entry is edited then. The rules
the code does exercise are in [Exercised rules](#exercised-rules), with their
call sites.

- No destructive verb, prompt, removed flag or default filter: STD-01@4 §R5,
  §R27, §R35 (and §R33's default-filter clause).
- No agent or script hand-off, no recovery path: STD-02@11 §R25, §R33.
- No async code, no channel and no nested lock in the product: STD-03@3 §R1
  (the await clause), §R2 and §R3. Each operation holds one lock: `declare`
  takes the worktree lock exclusively (`app/adopt/declare.rs:23`), `sync` takes
  it exclusively, `check` takes it shared, and `setup` and `amend` each take one
  store lock. The kit's supervisor is the exception to §R2: its two channels are
  unbounded, see [Supervisor channels are unbounded upstream](#supervisor-channels-are-unbounded-upstream).
- No detached process: STD-03@3 §R16. The product calls no `setsid`.
- No listener: STD-05@1 §R16 to §R19. The product binds no socket. `canon mcp`
  is a stdio server that a provider starts.
- No authorization, escape hatch, consent, plugin registry or security token:
  STD-05@1 §R3, §R4, §R21, §R22 and §R25. Staging names are not tokens
  (`git/mirror.rs:451`).
- No capability-dependent tests: every test runs on every CI runner, so
  there is nothing to skip (STD-04@2 §R8).

### Exercised rules

These rules the code does exercise, so they are not on the list above. Each
entry gives the call site and its status: met, a recorded deviation, a gap with
its follow-up, or an open point with no decision and no follow-up.

STD-03@3:

- **§R1, slow-work clause: met** for both holds that the gap FR-0216
  (constellation inbox) named; see [Check and sync hold the worktree lock only
  around reads and writes, never slow work](../0-canon/4_decisions.md#check-and-sync-hold-the-worktree-lock-only-around-reads-and-writes-never-slow-work).
  `check` takes the shared worktree lock to recheck the pins and stamp the
  vendor generation, drops it before `check.sh` runs (`Script::run` in
  `app/check/run.rs`), and takes it again after to stamp once more, refusing a
  run whose stamps differ. `sync` reads the canon with sealed Git and runs the
  publication probe `git ls-remote` (`git/mirror.rs`) before it takes the
  exclusive worktree lock in `app/sync/vendor.rs`; under the lock it compares
  the stamp and writes. Neither hold spans a subprocess or network I/O.
- **§R11: met; §R13: met except one kit path.** The kit's `Run` makes each
  child its own process-group leader (`cw-supervise` `run/supervise.rs:57` at
  rev 99619ff, which `Cargo.lock` pins). The call sites are `script/mod.rs:106`
  (`sh` for `check.sh`) and `script/call.rs:82` (the inbox and scribe programs).
  Git calls use the kit's git runner (`cw-git`), which this pass did not trace.
  A timed-out or interrupted child maps to its own end state and is never
  reported as a clean exit (`match outcome.end` in `script/mod.rs`). The one
  path that returns without reaping the child is an open point below.
- **§R12, §R14: met, as read in the kit at rev 99619ff; the macOS build was not
  read separately.** On a timeout or interrupt the supervisor sends SIGTERM and
  SIGCONT to the group and waits the grace period for the leader
  (`run/supervise.rs:100–101`). It then sends SIGKILL to the group whether or
  not the leader exited (`run/group.rs:122–131`), so survival is not inferred
  from the leader's exit. A failed probe leaves the group unswept, which is
  reported as `swept: false`, never as a clean sweep. A signal goes only to a
  group whose leader the kit spawned and has not reaped (`run/group.rs:106–113`).
  The bare-PID clause of §R14 for canon's own lock holder is an open point below.
- **§R15: met for the byte limits; open for the onward text.** Output is capped:
  `Cap::truncate(OUTPUT_CAP)` (`script/mod.rs:112`), and `Cap::kill(ANSWER_CAP)`
  and `Cap::truncate(STDERR_CAP)` (`script/call.rs:92–93`). The onward clause is
  an open point below.
- **§R17 to §R20: met for the test fixtures.** Child waits take a 120-second
  deadline (`crates/canon/tests/support/mod.rs:33`; `output_with_deadline` at
  :197), and no test polls a child through a shell loop. `ChildGuard` kills and
  reaps its child on drop (:294–297). The fixtures run `CARGO_BIN_EXE_canon`
  (:36), and no product code re-execs itself (`current_exe` appears only in the
  tests). The fixtures pass a child only `HOME`, `PATH`, `CANON_ROOT` and
  `GIT_CEILING_DIRECTORIES` (:7). The wait polls `try_wait` in-process to the
  deadline (`finish_with_timeout`, :269–277), which is the liveness check §R17
  asks for.
- **§R22: met for wall-clock deadlines; open for ceilings.** Every git call and
  the `check.sh` run carry a deadline (`git/mirror.rs:316`,
  `script/mod.rs:111`), inbox calls take `[inbox] timeout`
  (`app/inbox/host.rs:39`), and CI jobs set `timeout-minutes`
  (`.github/workflows/ci.yml:26`, :55).
- **§R25 (SHOULD): met.** `setup` records the digest of what it wrote, and it
  updates or removes a file only while its bytes still match
  (`app/setup/rule.rs:51`, :65; recorded at `app/setup/flow.rs:267`).
- **§R26 (SHOULD): recorded deviation.** `canon.toml` carries
  `[[adopt.deviation]]` for `STD-03@3 §R26`, decided in
  [A running canon MCP server is not marked as superseded](../0-canon/4_decisions.md#a-running-canon-mcp-server-is-not-marked-as-superseded).
- **§R27 to §R30: met.** `sync` resolves the default ref once to a commit and
  reads only that commit afterwards (`app/sync/vendor.rs:187–200`). `check`
  compares the lock pins and the `canon.toml` bytes, and for a format-2 lock the
  vendored `check.sh` and vocabulary (`app/check/run.rs:112–141`). `sync` removes
  only files of the previous vendored tree (`app/sync/vendor.rs:565`, the `stale`
  function; removals at :651), and `setup` removes only files whose bytes match
  its digest (`app/setup/rule.rs:65`). A failed clone withdraws only the mirror,
  a fetch cache that holds no operator work (`git/mirror.rs:484`). `sync`
  refuses before it writes anything (`app/sync/vendor.rs:312–316`).
- **§R31: met.** An inbox backend `add` whose reply is lost reports
  `inbox_backend_outcome_unknown` (`app/inbox/backend.rs`, `add`), and the request
  carries a `key` the backend must be idempotent on. A scribe pickup whose reply is
  lost is reported `outcome unknown` (`app/inbox/import.rs`, `cli_pickup`).
- **§R32: deviation for `status`; met for `fetch` and `sync`.** `fetch` runs
  `git fetch --prune origin` (`git/mirror.rs:110–123`). `sync`'s publication probe
  lists the advertised refs live with `git ls-remote` (`git/mirror.rs:316–335`) and
  fetches only those whose objects the repository lacks (`git/mirror.rs:357`) before
  it judges containment. `canon status` judges a pin "published" or "behind" from the
  refs as of the last fetch, and it never fetches: `published` reads
  `refs/remotes/origin/*` through `on_origin` (`git/mod.rs:459`, called at
  `app/status/read.rs:440`), and `locate` reads `origin/<branch>` or `origin/HEAD`
  (`app/status/read.rs:264`). That is the deviation recorded against STD-03@3 §R32 in
  `canon.toml`, decided in [Status reads each clone as of its last fetch and says when
  that was](../0-canon/4_decisions.md#status-reads-each-clone-as-of-its-last-fetch-and-says-when-that-was).
  The compare-and-set push clause is unexercised, since canon pushes nothing.

STD-05@1:

- **§R1, §R2: met.** The audit's actor is a claim. The kit stores the caller's
  actor as `self_reported_actor` (`cw-app` `audit/itemized.rs:277`, rev 99619ff),
  apart from the recorded identity, and no permission decision reads it.
- **§R10, §R11: met.** The kit clears the child's environment
  (`cw-supervise` `env/mod.rs:87`) and then applies an allowlist. `check.sh`
  gets `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR` (`script/mod.rs:39`, :110).
  The inbox and scribe programs get `PATH`, `HOME` and the variables the
  operator names (`script/call.rs:15`, :89; `app/inbox/host.rs:32`). Git gets
  `FETCH_VARS` (`composition.rs:30–50`). No `CANON_*` variable is in any list.
- **§R12: gap, FR-0219** (constellation inbox), *mirror URL credentials*; not a
  recorded deviation. The clone (`git/mirror.rs:146–149`) and `ls-remote`
  (:319–320) pass the mirror URL in argv, and `supported()` (:694–696) accepts an
  `https://` URL with userinfo. Git also records the URL, userinfo included, as
  the mirror's `remote.origin.url`, which `verify` compares (:197).
- **§R13, §R14: met for the inbox, the one store that holds free text.** Every
  inbox writer passes its free text through one redactor before it is stored or
  sent to a command backend: `file` (and the scribe import, which files through
  it), `draft` and `resolve` (`app/inbox/redact.rs`, called from `file.rs`,
  `transition` in `app/inbox/mod.rs` and `write.rs`). `write` also redacts a
  stored draft before `amend` persists it, so an older row cannot reintroduce a
  secret. The redactor
  masks the live values of the variables in `SECRET_VARS` (read from the
  captured `Env`, 8 characters or more, except common words such as
  `credential`, and never inside a longer word), `Bearer` tokens and provider
  key shapes (`sk-`, `ghp_`, `github_pat_`, `AKIA`, `xoxb-` and the like), in the
  item's text, quote, source, canon, repository and place, a rejection's reason
  and every string of a draft. The inventory is `inbox::tests::redact`: an
  exhaustive `match` on `Command` names each writer, and a real-entry-point test
  per writer checks its durable output. A secret under a variable name outside
  `SECRET_VARS` is caught only when it has a known shape. The audit log and the
  logs are the kit's, and canon gives them no item text.
- **§R15: met, except for the userinfo URL.** canon reads the operator's git
  credentials where the operator keeps them, through named pass-through
  variables (`SSH_AUTH_SOCK`, `GIT_ASKPASS`, `SSH_ASKPASS`, `GIT_SSH_COMMAND` in
  `composition.rs:30`). It copies none of them into its own state, except that a
  mirror URL with userinfo is stored as the mirror's `remote.origin.url`, which
  `verify` compares (`git/mirror.rs:197`). That case breaches §R15 as well as
  §R12, and the §R12 gap, FR-0219, covers it.
- **§R20: met as operator-initiated.** The network is reached only by
  `canon fetch` (`app/fetch/update.rs:24`) and by the publication probe in
  `canon sync` (`app/sync/vendor.rs:316`). `canon check` makes no network request.

### Open points

Not decided here. No follow-up is named for these, and the owner must decide each.

- STD-03@3 §R8, §R9: `setup` records each provider's files after writing them
  (`app/setup/flow.rs`, the install step). canon writes one store, but whether
  §R8 reaches files written outside a store is undecided.
- STD-03@3 §R1 for store locks: `setup` (`app/setup/flow.rs:71`, :152) and
  `amend` (`app/amend/canon.rs:378`) hold a store lock across file writes. Their
  spans are not measured against the slow-work clause.
- STD-03@3 §R14: the `Busy` error names the lock holder's bare PID
  (`worktree/lock.rs:66–69`). The PID is diagnostic (§R7) and grants no authority,
  but the start-identity clause is not met.
- STD-03@3 §R15: `first_line` (`script/call.rs:168`) keeps the first stderr line
  of `Why::Exited` (`script/call.rs:102`) with no truncation mark, and the full
  text is not kept.
- STD-03@3 §R22: the process-count and memory ceilings cannot be verified from
  this repository.
- STD-03@3 §R13: the kit's `reap` returns without reaping the leader when the
  leader is still alive after the 2-second `REAP_WAIT` (`run/group.rs:21`,
  `reap` at :122, rev 99619ff). The leader is SIGKILLed first, so this path is
  reached only when it outlives SIGKILL past that wait. No follow-up is named.

### Consequences

- A reviewer checks a new feature against this list first.
- Cost: the list goes stale unless the change that starts doing one of these
  things also edits it. The exercised rules go stale when their call sites move.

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
