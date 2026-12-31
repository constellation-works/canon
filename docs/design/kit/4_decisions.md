---
title: Kit — Decisions
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-31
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

STD-04@7 §R10 says a gate whose tool is missing fails, and §R12 puts every
parity check CI runs into the fast local gate, except those that need a
build. `cargo-nextest` (per-test timeouts, `--no-tests=fail`) and
`cargo-deny` are not installed everywhere a copy of this template is built.

### Decision

Deviation from STD-04@7 §R10 for local runs only: without `cargo-deny` the
supply-chain check is skipped, and without `cargo-nextest` the tests run
under `cargo test`, each with a warning naming the install command. Under
`CI=true` (set by GitHub Actions) either missing tool fails the gate, and CI
installs both at pinned versions. `ci-fast` runs formatting, the structure
checks, `standards-check`, the documentation checks and the plugin checks.
Checks that need a build stay out of it under STD-04@7 §R12, among them the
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
standards were never vendored should not pass CI. STD-04@7 §R10 asks a gate
whose tool is missing to fail.

### Decision

Deviation from STD-04@7 §R10 for local runs only: without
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

STD-09@8 §R15 asks every Markdown document under `docs/` to open with
`type` and `summary`, and §R29 asks each such document for `created_date`
and `updated_date`. The vendored standards under `docs/standards/` are
Markdown under `docs/`, and most of them carry no such frontmatter (the
`STD-nn.md` files carry the canon's own). STD-09 also says an adopting repo
never edits its vendored copy, and `docs/standards/check.sh` fails on any
byte changed there.

### Decision

Deviation from STD-09@8 §R15 and §R29 for `docs/standards/` only:
`scripts/check-doc-frontmatter.py` skips the directory, and the template
adds no frontmatter to it. The alternative, adding frontmatter to the
vendored files, breaks the vendoring check and the rule never to edit them.

### Consequences

- Every other document under `docs/` is held to both rules.
- Cost: the vendored files stay outside the frontmatter check until the
  canon either carries the frontmatter itself or exempts vendored copies.

## A content edit may keep a date within a day of today

**Recorded:** 2026-12 (restated 2026-12-28 for STD-09@9)
**Code anchors:** `scripts/check-doc-frontmatter.py::check_content_edits`; `canon.toml` `[[adopt.deviation]]`

### Context

STD-09@9 §R29 requires `updated_date` to record the date of the latest
content edit, and further edits on the same day leave that date unchanged.
The same-day sentence is new in v9: STD-09@8 §R29 required the date to
change with every content edit, although a date has no time of day, so a
second edit on the day of the last one had no new true date to take and a
gate that refused every unchanged date passed such an edit only with an
invented one. STD-06@8 §R4 still carries the old wording for numbered
design docs: `updated_date` changes with every content edit. Writers also
date documents on either side of UTC, so the local date of an edit can be
a day ahead of or behind the UTC date for the same moment.

### Decision

No deviation from STD-09@9 §R29 for the same-day case: a document whose
body differs from the base may keep the base's `updated_date`, as
STD-09@9 §R29 requires for a further edit on the same day. The gate has
no time of day and no writer time zone, so it tests "same day" against
UTC: the base date may stay unchanged when it is yesterday, today or
tomorrow in UTC, and outside that window an unchanged date is refused.
`CHECK_DOC_FRONTMATTER_TODAY` replaces today for a test. A date earlier
than the base's is refused inside and outside the window. The script
refuses any `created_date` or `updated_date` after tomorrow in UTC. The
alternative, refusing every unchanged date, leaves a same-day edit no
honest way to pass and contradicts STD-09@9 §R29.

Two deviations remain, both for the date window only, and both are
declared in `canon.toml`:

- STD-06@8 §R4, for numbered design docs: a content edit may keep the
  base date inside the UTC window, although §R4 still asks the date to
  change with every content edit.
- Time zone, from STD-09@9 §R29: the window is measured against UTC
  today, not the writer's local edit date, so a base date of UTC
  yesterday or tomorrow passes unchanged when it is the writer's today.
  The day on either side is for time zones only: a writer ahead of or
  behind UTC has a different date for the same moment.

**Principles:** CP-1 over CP-8: a true date matters more than a gate that
catches every unchanged one.

### Consequences

- The script cannot tell a second edit on one day from a first edit on the
  next, so an edit a day after the last one passes with yesterday's (UTC)
  date kept.
- Cost: inside the window, a writer who forgets to move the date is not
  told.
- STD-09@9 now carries the same-day rule, so the STD-09 deviation above is
  only the time-zone window. The STD-06 deviation ends if STD-06 adopts
  the same-day wording; if a second repository needs the same window, the
  rule belongs in STD-06, and these deviations end.

## Environment settings fall back rather than refuse

**Recorded:** 2026-09
**Code anchors:** the kit's `cw_cli::Terminal::decide` and `cw_cli::Logging::from_env`; `crates/canon/src/lib.rs::run`

### Context

STD-02@21 §R28 refuses a bad configuration value at load, naming the key.
STD-01@8 §R8 requires an unrecognized output-format variable to fall back
to `auto`, so one exported typo does not break every command in a shell.
The log filter is a side channel (STD-02@21 §R31).

### Decision

Deviation from STD-02@21 §R28 for the environment: an unrecognized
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

STD-01@8 §R40 asks an error shown to a reader to say in one plain line what
failed, why and the next step. clap's usage errors are an `error:` line
followed by a tip or did-you-mean suggestion, the usage line and a pointer to
`--help`. STD-01@8 §R19 allows exactly this multi-line rendering for the
form of the error; §R40 still reads it as more than one line.

### Decision

Deviation from STD-01@8 §R40: human usage errors retain clap's tips and
usage line, written after the first `error: …` line as a notice (exit 2). In
JSON mode a usage error is one `{"error","code":"usage_error"}` object like
every other error. Command errors include the resolved record ID or path when
those details explain the failure, as STD-02@21 §R26 requires.

### Consequences

- Wrappers still branch on exit code 2 and the stable `code`.
- Cost: a script reading human-mode stderr gets several lines for a usage
  error and one line for a command failure.

## cw_base::Error holds a boxed cause and carries no non_exhaustive

**Recorded:** 2026-11-24
**Code anchors:** the kit's `cw_base::Error`, `cw_base::Kind`; `crates/canon-store/src/error.rs` (`impl From<Error> for cw_base::Error`); `crates/canon/src/error.rs`

### Context

STD-02@14 §R10 says library code never returns `Box<dyn Error>` and that a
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

STD-05@4 §R8 wants state created owner-only regardless of the umask, and §R9
wants it refused when it is foreign-owned, writable by others, or reached
through a link. std has no safe way to get the effective uid, and Windows has
no mode bits; STD-05 says a platform without file modes meets both rules with
owner-only ACLs.

### Decision

Deviation from STD-05@4 §R8 and §R9 for platforms without Unix modes: the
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
**Principles:** CP-5 and CP-4. Record which platforms exercise each rule and
reserve native Mac runs for explicit requests and exact release checks.
**Audited:** 2026-12-08 against STD-03@3 and STD-05@1; 2026-12-10 for the open
points, the STD-02@14 §R33 recovery paths and the STD-01@6, STD-02@14,
STD-04@3 and STD-09@6 citations; 2026-12-12 for the STD-04@3 §R8 platform note
and the §R17 to §R20 child-wait bounds; 2026-12-18 for the STD-03@3 §R1
single-flight gates in `setup` and `amend` (FR-0372 closed)

### Context

The [adopted standards](../../standards/README.md) are pinned to the canon.
Some of their rules govern things this template's code does not do. A project
grown from the template must not read their absence as a waiver.

### Decision

These rules are met trivially today because the code does not do what they
govern. Each binds as soon as it does, and this entry is edited then. The rules
the code does exercise are in [Exercised rules](#exercised-rules), with their
call sites.

- No destructive verb, prompt, removed flag or default filter: STD-01@6 §R5,
  §R27, §R35 (and §R33's default-filter clause).
- No agent hand-off: STD-02@14 §R46. canon itself starts no model and no agent
  provider. Its one hand-off is to scripts, which STD-02@14 §R25 governs, listed
  under [Exercised rules](#exercised-rules). Its recovery paths are exercised
  too, under §R33 in the same list.
- No async code, no channel and no nested lock in the product: STD-03@3 §R1
  (the await clause), §R2 and §R3. Each operation holds one lock: `declare`
  takes the worktree lock exclusively (`app/adopt/declare.rs:23`), `sync`
  takes it exclusively, `check` takes it shared, and `setup` and `amend` each take one
  store lock. The kit's supervisor is the exception to §R2: its two channels are
  unbounded, see [Supervisor channels are unbounded upstream](#supervisor-channels-are-unbounded-upstream).
- No detached process: STD-03@3 §R16. The product calls no `setsid`.
- No listener: STD-05@1 §R16 to §R19. The product binds no socket. `canon mcp`
  is a stdio server that a provider starts.
- No authorization, escape hatch, consent, plugin registry or security token:
  STD-05@1 §R3, §R4, §R21, §R22 and §R25. Staging names are not tokens
  (`git/mirror.rs:451`).
- Capability-dependent tests skip visibly (STD-04@3 §R8): no silent early
  return. The relay suite probes the host at run time:
  `a_relay_pickup_that_cannot_be_queued_is_warned_and_retried_by_each_import`
  (`crates/canon/tests/inbox.rs:1388`) returns early through
  `directory_mode_binds` (:1457), which writes a probe into the mode-0500
  outbox and, when the caller bypasses directory permissions (root or
  `CAP_DAC_OVERRIDE`), prints the missing capability to stderr and asserts
  `CI` is unset so the skip fails in CI. Two further tests are compile-time
  platform gates (`cfg(target_os = "linux")`), compiled out on macOS rather
  than skipped at run time: `published_executable_runs_with_an_inherited_writer`
  (`crates/canon/tests/check.rs:202`) and
  `a_tree_refuses_a_name_that_is_not_utf8`
  (`crates/canon-core/tests/worktree.rs:219`). The Ubuntu `ci` job
  (`.github/workflows/ci.yml`) runs all three. The macOS `ci` job
  (`.github/workflows/ci-macos.yml`) runs the same `make ci` with the two
  Linux-gated tests compiled out. It runs on request with the `mac-ci`
  pull request label or by manual dispatch, including the required run on
  the exact release commit before tagging. The inherited-writer `ETXTBSY`
  regression has Linux coverage only.

### Exercised rules

These rules the code does exercise, so they are not on the list above. Each
entry gives the call site and its status: met, a recorded deviation, a gap with
its follow-up, or a point that waits for the owner's deviation decision.
[Open points](#open-points) holds the gaps and the waiting points that this list
cites.

STD-02@14:

- **§R25: met.** canon hands work to scripts: an adopter's `check.sh`
  (`crates/canon-core/src/script/mod.rs#Script::run`) and the configured inbox and scribe programs
  (`script/call.rs:82`). It leaves no obligation it later relies on to the
  script's say-so or to convention. Code maps how each child ended
  (`match outcome.end` in `script/mod.rs` and `script/call.rs`), and it takes a
  program's reply only as the JSON it owes, else `Why::Malformed`
  (`app/inbox/backend.rs:452`, `app/inbox/import.rs:213`). `check` compares the
  lock pins and the vendored bytes in code before it runs `check.sh`
  (`app/check/run.rs:112–141`), so the script's own checks are not the only
  guard.
- **§R33: met for the paths traced here.** `amend`'s shared `rollback` and
  `setup`'s rerun, accept the states they exist to fix.
  - `amend`'s `Canon::rollback` (`app/amend/canon.rs:257`, reached from both
    `Canon::apply` at :124 and `Canon::write` at :186 through `write_guarded`
    at :221) runs after a failed write. It walks the applied entries newest
    first (:266) and puts a file back only while it still holds this run's
    bytes (`current.as_deref() != after` skips the file at :276–278), leaving
    a file an outside editor changed alone. The guard is per file, not an
    atomic guarantee against an outside editor. A file it cannot read or put
    back is collected in order into `Error::Rollback`'s `cleanup`, with its
    path in `remaining` (`app/amend/mod.rs:199–206`; collection at
    `canon.rs:264–299`), never guessed at. Entries are also pre-checked before
    anything is written (:230), so a stale read refuses with nothing written.
  - `setup`'s rerun (`rule::install`, `Step::Keep`, handled at
    `app/setup/file.rs`) accepts the half-applied state of an interrupted
    run of the same release. A file whose bytes already match what the release
    ships is kept and recorded, so the rerun completes the receipt.
  - The refusal side of the rule holds: a file that matches nothing the receipt
    recorded is preserved as "not written by setup" and an edited one as "edited
    since setup wrote it", both reported and never overwritten. That is §R33's
    "cannot identify with certainty" clause. The journal now handles upgrades too, as described in
    [Open points](#open-points). Legacy orphans still lack provenance.
    This read covers `amend` and `setup` only; the recovery behaviour of
    `sync` and the other commands was not traced.

STD-03@3:

- **§R1, slow-work clause and single-flight exception: met** for both holds that the gap FR-0216
  (constellation inbox) named — see [Check and sync hold the worktree lock only
  around reads and writes, never slow work](../0-canon/4_decisions.md#check-and-sync-hold-the-worktree-lock-only-around-reads-and-writes-never-slow-work) —
  and for the dedicated `setup` and `amend` single-flight gates (FR-0372 closed) — see
  [Setup and amend take zero-wait single-flight gates outside store transactions](../0-canon/4_decisions.md#setup-and-amend-take-zero-wait-single-flight-gates-outside-store-transactions).
  `check` takes the shared worktree lock to recheck the pins and stamp the
  vendor generation, drops it before `check.sh` runs (`Script::run` in
  `app/check/run.rs`), and takes it again after to stamp once more, refusing a
  run whose stamps differ. `check --by-rule` and `baseline` run through
  `execute` in the same file, which takes the lock at the same two points. Where the
  profile in effect needs the repository's file names (a format 2 lock with a
  declared profile), each of them walks the repository before the first hold, then
  reads the pins again under it and refuses `concurrent_edit` when they changed. `sync` reads the canon with sealed Git and runs the
  publication probe `git ls-remote` (`git/mirror.rs`) before it takes the
  exclusive worktree lock in `app/sync/vendor.rs`; under the lock it compares
  the stamp and writes. None of these worktree holds spans a subprocess, a directory scan
  of the repository or network I/O. A scan of the vendored directory for the
  stamp, as in `sync`, is metadata only.
  `setup` (`app/setup/flow.rs:85` in `flow::install`, `:169` in `flow::remove`) holds `<root>/setup.lock` and `amend`
  (`app/amend/canon.rs:388–393`, shared with `inbox::write`)
  holds `<root>/amend-<16-hex>.lock` via
  `Store::try_hold` (`canon-store/src/store.rs:169–177`) with `Duration::ZERO`.
  Nothing waits on either gate (contenders on the same key fail at once with
  `concurrent_edit`), each uses its own lock file disjoint from `store.db` and
  other keys, and no SQLite transaction spans provider I/O (`setup` uses brief
  `Store::write` transactions in `recovery.rs:92–94` (pending decision in
  `Decision::start`), `:198–202` (receipt publication in `Decision::apply`) around file I/O;
  `amend` opens no `Store` transaction).
- **§R11: met; §R13: met except one kit path.** The kit's `Run` makes each
  child its own process-group leader (`command.process_group(0)` in `cw-supervise`
  `run/supervise.rs`, 0.1.1, which `Cargo.lock` pins). The call sites are `crates/canon-core/src/script/mod.rs#Script::run`
  (`sh` for `check.sh`) and `script/call.rs:82` (the inbox and scribe programs).
  Git calls use the kit's git runner (`cw-git`), which this pass did not trace.
  A timed-out or interrupted child maps to its own end state and is never
  reported as a clean exit (`match outcome.end` in `script/mod.rs`). A leader that
  outlives the kit's bounded wait is handed to its collector rather than dropped,
  see [Open points](#open-points).
- **§R12, §R14: met, as read in the kit at rev 99619ff, the revision pinned at the
  time; the macOS build was not read separately.** The line numbers here are that
  revision's. On a timeout or interrupt the supervisor sends SIGTERM and
  SIGCONT to the group and waits the grace period for the leader
  (`run/supervise.rs:100–101`). It then sends SIGKILL to the group whether or
  not the leader exited (`run/group.rs:122–131`), so survival is not inferred
  from the leader's exit. A failed probe leaves the group unswept, which is
  reported as `swept: false`, never as a clean sweep. A signal goes only to a
  group whose leader the kit spawned and has not reaped (`run/group.rs:106–113`).
  The bare-PID clause of §R14 for canon's own lock holder waits for the owner, see
  [Open points](#open-points).
- **§R15: met.** Output is drained concurrently and capped under `cw-supervise`:
  separate stdout and stderr `Cap::truncate(OUTPUT_CAP)` (1 MiB per pipe, up to
  2 MiB held transiently during capture) trimmed to one combined 1 MiB output
  and display cap in `crates/canon-core/src/script/mod.rs#Script::run`, and `Cap::kill(ANSWER_CAP)`
  (16 MiB stdout) and `Cap::truncate(STDERR_CAP)` (64 KiB stderr)
  (`script/call.rs`). On non-zero exit or signal (`Why::Exited`,
  `Why::Signaled`) for configured inbox backends and local Scribe calls,
  captured stderr is lossily decoded as UTF-8 and redacted through
  `crate::redact::Redactor` before onward shortening or persistence. Complete
  short single-line stderr (at most 256 characters, no overflow, complete pipe)
  passes unadorned without writing a file. On multiline stderr, a line past 256
  characters, 64 KiB capture overflow, or incomplete capture, a command that
  only reads saves nothing (STD-01 §R31): its bounded error says the rest was
  not saved because the command only reads. For a command that writes,
  `script/call.rs` persists the full redacted capture with capture metadata via
  `canon_store::Store::save_diagnostic` to owner-only (`0600`) files in
  verified `0700` `<root>/diagnostics/` (recording each save with its SHA-256 in
  `<root>/.diagnostics.manifest` and pruning only the oldest recorded files
  past 20 whose contents still match, under `<root>/.diagnostics.lock`;
  unrecorded or edited files are kept and reported; refusing symlinks and
  unsafe destinations), and returns a bounded error that distinguishes capture
  overflow from display shortening, names the saved path without implying bytes
  beyond 64 KiB were saved, or reports any persistence failure without claiming
  a saved copy or hiding the original failure (closing FR-0374).
- **§R17 to §R20: met for the test fixtures.** The spawn has no deadline:
  `CommandDeadline::output_with_deadline` (`crates/canon/tests/support/mod.rs:203–207`)
  makes one `spawn` and returns its error at once, so a launch error such as
  `ExecutableFileBusy` is not retried. The 120-second `CHILD_TIMEOUT`
  (`support/mod.rs:38`) starts after the spawn and is one deadline for both the
  child's exit and its pipe drain (`ChildGuard::finish` and
  `finish_with_timeout`, `support/mod.rs:237–246`; deadline :261;
  `try_wait` poll :287–293; pipe readers :263–284 and results :294–300).
  `output_with_deadline`, `ChildGuard::finish` and the fixture's `run`, `ok`
  and `git` are bounded by it. A timeout panics, and `ChildGuard`'s drop kills
  and reaps the child (`impl Drop`, :310–316; `reap`, :339–347).
  `ChildGuard::read_line` has its own 120-second bound per line (:222–234).
  The executable copy in `write_executable` (:350–358;
  `write_executable_with`, :360–368) is a separate wait under the same
  `CHILD_TIMEOUT`: its spawn makes one attempt and panics at once on a launch
  error, the child is owned by a `ChildGuard` (:382–388), and `try_wait` is
  polled to a deadline set after the spawn (:389–400). A copy still running
  then panics with `executable copy did not finish within`; the guard's drop
  kills it, and `reap` waits at most 5 seconds for it (:339–347). The checksum
  probe itself is guarded: `Checksum::backing` delegates to `backing_in`
  (`crates/canon/tests/check.rs:103–105`), which resolves either tool through
  `which_lookup_in` (:109–127, :141–163). That lookup owns the spawned child
  with a `ChildGuard` (:150–153) and calls `finish_bounded` with
  `WHICH_TIMEOUT` (:70, :157; `support/mod.rs:248–255`). Its `collect` helper
  starts the deadline after the spawn (:257–262), drains both pipes in reader
  threads and collects their results (:263–284, :294–300), and polls
  `try_wait` to the deadline (:287–292), so a stalled `which` counts as missing
  instead of blocking. Other direct test waits remain unbounded: `check.rs` has
  17 direct `Command::output()` or `status()` calls at lines 584, 609, 633,
  727, 775, 951, 964, 1032, 1082, 1151, 1483, 1500, 1543, 1553, 1571, 1583
  and 1835. No test polls a child through a shell loop, and no production source under
  `crates/` re-execs itself. One test does, on purpose, since 2026-12-24 (`245e525`):
  `output_with_deadline_gives_the_child_an_empty_input` in
  `crates/canon/tests/check.rs` runs its own test binary again (`current_exe`) for
  that one case under an open stdin pipe. An environment variable marks the second run,
  which returns before it could start a third, and the runner kills its process group
  after 5 seconds. The
  fixtures start a child from a cleared environment with four defaults:
  `HOME`, `PATH`, `CANON_ROOT` and `GIT_CEILING_DIRECTORIES`
  (`support/mod.rs:6–10`; `cw-testkit`'s `child::isolated` clears the
  environment and sets them, read at revision `99619ff`, pinned at the
  time, not in this tree). Named additions go on top of the defaults: `Fixture::git` adds
  `GIT_CONFIG_NOSYSTEM` and the Git author and committer identity
  (`support/mod.rs:161–166`). The wait polls `try_wait` in-process to the
  deadline (`support/mod.rs:287–292`), which is the liveness check §R17 asks
  for.
- **§R22: met for wall-clock deadlines; ceilings wait for the owner.** Every git call and
  the `check.sh` run carry a deadline (`git/mirror.rs:316`,
  `crates/canon-core/src/script/mod.rs#Script::run`), inbox calls take `[inbox] timeout`
  (`app/inbox/host.rs:39`), and CI jobs set `timeout-minutes`
  (`.github/workflows/ci.yml:26`, :55).
- **§R25 (SHOULD): met.** `setup` records the digest of what it wrote, and it
  updates or removes a file only while its bytes still match
  (`app/setup/rule.rs:51`, :65; recorded at `app/setup/file.rs`).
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
  actor as `self_reported_actor` (`cw-app` 0.1.1, `audit/line.rs` and
  `audit/pending.rs`),
  apart from the recorded identity, and no permission decision reads it.
- **§R10, §R11: met.** The kit clears the child's environment
  (`cw-supervise` `env/mod.rs:87`) and then applies an allowlist. `check.sh`
  gets `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR` (`crates/canon-core/src/script/mod.rs#VARS`, `crates/canon-core/src/script/mod.rs#Script::run`).
  The inbox and scribe programs get `PATH`, `HOME` and the variables the
  operator names (`script/call.rs:15`, :89; `app/inbox/host.rs:32`). Git gets
  `FETCH_VARS` (`composition.rs:30–50`). No `CANON_*` variable is in any list.
- **§R12 met (FR-0219 closed).** In `git/mirror.rs`, mirror construction
  and publication reject HTTPS userinfo, passwords and percent escapes in
  the authority before Git receives the URL. SSH permits a login name.
  `sync::locate` also checks the declaration with `--canon`, before sync or
  check can report it. Origin mismatches disclose neither URL. The recording
  Git fixture in `tests/sync.rs` checks arguments, output, audit and origin.
- **§R8, §R9: met for store state and saved diagnostics.** Data-directory state
  (`store.db`, `config.toml`, locks, and `<root>/diagnostics/` captures) is
  created owner-only (`0700` directories, `0600` files) and verified through
  `cw-fs` (`private_root`, `inspect_dir`, `inspect_file`, `create_new`),
  refusing symlinks, foreign owners, unsafe ancestors, and group/other mode
  bits.
- **§R13, §R14: met for inbox records and subprocess diagnostics.** Every
  free-text writer passes its text through one shared redactor
  (`crates/canon-core/src/redact.rs`): every inbox item writer (`file`, `import`,
  `draft`, `resolve`, and `write` via `app/inbox/redact.rs`, which also redacts
  a stored draft before `amend` persists it) and every configured subprocess
  diagnostic writer (`inbox-backend` and `scribe` in `script/call.rs`, which
  redacts captured stderr before formatting public errors or saving durable
  captures through `Store::save_diagnostic`). The redactor masks the live
  values of the variables in `SECRET_VARS` (read from the captured `Env`, 8
  characters or more, except common words such as `credential`, and never
  inside a longer word), the token of an `Authorization` header, `Bearer`
  tokens and provider key shapes (`sk-`,
  `ghp_`, `github_pat_`, `AKIA`, `xoxb-` and the like), in the item's text,
  quote, source, canon, repository and place, a rejection's reason, every
  string of a draft, and captured backend or Scribe stderr. The inventory is
  `inbox::tests::redact`: exhaustive `match`es over both `inbox::Command` and
  `script::DiagnosticSource` name every writer, and real-entry-point tests
  verify both public and durable output. A secret under a variable name outside
  `SECRET_VARS` is caught only when it has a known shape. The audit log and the
  logs are the kit's, and canon gives them no item text.
- **§R15 met.** Git uses the operator's credential helpers and SSH agent
  through operator configuration and the named environment in
  `composition.rs`. The §R12 guard keeps embedded credentials out of new
  mirrors and locks. Existing mirrors must have exactly one matching
  `remote.origin.url`. Canon refuses a mismatch without rewriting it.
- **§R20: met as operator-initiated.** Canon itself reaches the network in three
  places, each through Git: `canon fetch` (`app/fetch/update.rs#update`), the publication
  probe in `canon sync` (`app/sync/vendor.rs`), and, since 2026-12-24 (`2d65415`),
  the first fetch when `canon adopt` adds ids and there is no mirror yet
  (`app/adopt/canon.rs#read`). `canon adopt` with a mirror, `--list` and `--remove`
  stay offline. `canon check` makes no network request of its own; the check scripts
  it runs, and an inbox backend or scribe program an operator configures, keep
  whatever dependencies they have.

### Open points

Each point is decided as a gap or as a deviation that waits for the owner. A
gap is filed in the constellation inbox and takes the FR id it is given, as
FR-0216 and FR-0219 did. A deviation needs the owner's decision and an `[[adopt.deviation]]`
entry; none is recorded here, and `canon.toml` carries none for these points.

**Gaps, decided and filed.** Each gap below is filed in the constellation inbox
under the FR id it names. File a further gap the same way:
`orbit --workspace ws_constellation tool run canon.gap` returns the FR id. A bare
`canon gap` from this checkout writes to the local store or files friction
instead, so it is not the route.

- **STD-03@3 §R8, §R9, FR-0371.** Apply the recovery rules locally to setup
  even though the provider files live outside the store. Under `setup.lock` a
  provider commits its original payload or removal and ownership evidence in
  SQLite before file changes. A restart rechecks the target and replays those
  conditional operations before publishing the receipt and retiring the decision
  atomically. If recovery fails the provider stays pending and its receipt stays
  hidden. Independent providers can proceed. This cannot recover differing
  unrecorded files from releases that had no journal. The broader question of
  the standard's scope remains with the canon.
- **STD-03@3 §R13: gap in the kit, FR-0373, fixed in the pinned release.** At rev
  99619ff the kit's `reap` returned without reaping the leader when it was still
  alive after the 2-second `REAP_WAIT`. The leader is SIGKILLed first, so this path
  is reached only when it outlives SIGKILL past that wait. Canon moved to the
  registry release 0.1.0 on 2026-12-13 (`85d2e6d`) and to 0.1.1 on 2026-12-22
  (`5ab2803`). In 0.1.1, `reap` (`cw-supervise` `run/group.rs`) transfers a child it
  could not collect within that wait to the kit's collector, which owns the wait
  from then on.

**Awaiting an owner deviation decision.** Neither point is recorded as a
deviation, and no FR is filed for either.

- **STD-03@3 §R14, bare PID: awaiting owner.** The `Busy` error names the
  lock holder's PID (`worktree/lock.rs:66–69`), read from `/proc/locks` when the
  lock is refused (`lock_holder`, :93; `None` off Linux, :126). No PID is
  persisted, and the PID is diagnostic (§R7) and grants no authority. The
  start-identity clause is not met. The owner decides whether to record a
  deviation for a diagnostic PID that is read live and never stored, or to ask for
  a start-time token in the error.
- **STD-03@3 §R22, ceilings: awaiting owner.** Every wait carries a deadline
  (see the §R22 entry above), but the repository sets no process-count or memory
  ceiling for a CI job or a test run, and the host that would enforce one is not
  visible from here (`.github/workflows/ci.yml` sets `timeout-minutes` only). The
  owner decides whether to record a deviation for the hosted runners or to add
  ceilings.

### Consequences

- A reviewer checks a new feature against this list first.
- Cost: the list goes stale unless the change that starts doing one of these
  things also edits it. The exercised rules go stale when their call sites move.

## Supervisor channels are unbounded upstream

**Recorded:** 2026-12

**Principles:** CP-3 over CP-4: canon uses the kit's one supervisor and records the gap, rather
than keeping a fork of it.

**Code anchors:** `Cargo.toml` (`cw-supervise`, pinned to a registry release); `canon.toml` `[[adopt.deviation]]`

### Context

STD-03@3 §R2 requires every channel between concurrent threads to be bounded,
and its construction site to say what a full producer does. The kit's
supervisor, `cw-supervise`, creates two unbounded
`mpsc::channel()`s: the overflow signal in `src/run/supervise.rs` and the
reader completion in `src/run/reader.rs`. This was recorded at satellites rev
`99619ff` and still holds in 0.1.1, the release `Cargo.lock` pins. canon runs an adopter's `check.sh`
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

- The deviation lasts until a `cw-supervise` release bounds both channels. The pin
  then moves, and this entry and its `canon.toml` deviation are removed.
- Cost: a third reader, or a second sender per reader, in the kit would make
  the bound false. A change of that shape must revisit this entry.
