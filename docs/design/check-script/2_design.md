---
title: "Design: check script"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-31
status: Accepted
feature: check-script
type: design
doc_role: design
summary: "Approved; the cleared environment, Python check scripts and baseline count comparison, the per-rule count (built as `canon audit`, now `canon check --by-rule`), the `canon baseline` writer and the `canon check --base` ratchet are built; this design covers the script contract, trust and containment, portability, lint gates, migration and the certification ledger, since removed."
---

# Design: check script

The owner approved this design on 2026-12-08. Built: the cleared environment, which shipped in
`cd31031` (section 3), the Python script contract (section 2), which shipped in `b5f4d21`,
and the count comparison against the baseline (section 5), which shipped in `7a7abc9`.
The per-rule count (section 4) is built, as `canon check --by-rule`, and so are the `canon baseline` writer and the `canon check --base`
ratchet (section 5). Naming changed scripts in `canon sync` and `canon status --clones`, and
reading each adopter's baseline totals from git objects there (sections 3 and 4), are built too. Not built: the rest of the build order in
[1_overview.md section 5](1_overview.md#5-build-order). Command names, flags, file names and
error codes are settled by the build with goldens. Section 1 says what existed and where it
was read; section 11 lists what was measured and what was not.

## 1. What existed before the build

Read in the code at `3d0b862`, before the build, not only the docs. Section 2 says what the
build changed:

- **The files.** A standard may hold `checks/`, flat, `<name>.sh` only; lint refuses anything
  else and reports a script no rule names (`script_unused`) or a named script that is missing
  (`script_missing`) (`crates/canon-core/src/format/lint/mod.rs`).
- **The rule.** `check = "portable"` and `script = "checks/<name>.sh"` in `rules.toml`. One
  script may be named by several rules: the one shipped script, STD-11's, enforces eleven.
- **The contract** ([format.md §5](../../format.md#5-checks)). No arguments, the repository
  root as working directory, reads the working tree, writes nothing, prints
  `STD-nn §Rn <path>: <what>` per finding on stdout, exits 0, 1 or 2.
- **The run.** A sync vendors the scripts byte for byte and lists them in `SHA256SUMS`. The
  generated `check.sh` checks every vendored file against that list, then runs each selected
  script as `sh <script>` from the root (`crates/canon-core/src/format/vendor/check.rs`). In
  format 2 the selected scripts are those of live portable rules in the parts that bind.
- **The containment.** `canon check` runs `check.sh` in its own process group with a
  600-second deadline, a 1 MiB output cap and five variables: `PATH`, `HOME`, `LANG`,
  `LC_ALL`, `TMPDIR` (`crates/canon-core/src/script/mod.rs`). The generated `check.sh`,
  run directly (how every adopter's `make` target runs it), passed its whole environment to
  each script at `3d0b862` (`crates/canon-core/src/format/vendor/check.rs`). `cd31031` made it
  start each script under `env -i` with the same five variables; `crates/canon/tests/check.rs`
  covers both routes.
- **The move.** `amend`'s `change` sets a rule's check kind and script, and bumps the version.
  No refusal of an `editorial` that does so existed at `3d0b862`; `525d680` added one, refusing
  it as `invalid_input` (`crates/canon-core/src/app/amend/change.rs`). Only `change` and `merge`
  stamp `changed` (`crates/canon-core/src/app/amend/edit.rs`).

So a canon can already ship a script per rule. What stops the adopters' checkers from moving
in is below.

## 2. The script contract

Changes to format.md section 5. Everything not named here stays.

Rows 1, 3 and 4 shipped in `b5f4d21` and row 5 in `cd31031`. Row 2 is written in
`docs/format.md` section 5; `canon lint` does not check a script's imports.

| Before the build | After the build | The need |
|---|---|---|
| `<name>.sh`, run with `sh` | Also `<name>.py`, run as `python3 -I -B <script>` | All five copies of the source-style checker are Python or wrap it; the R53 gate became 2,757 characters of inline Python for want of a file |
| Nothing said about other files | A script is one file and loads only its language's standard library | A reviewer of a sync reads one file; a planted module beside it cannot be imported |
| `STD-nn §Rn <path>: <what>` | The same, and the path may end `:<line>` | The Python copies print `path:line: Rn: message` on stderr and scribe's prints a third shape; the baseline counts by rule and path, so there must be one shape, on stdout |
| Exit 0, 1, 2 | Unchanged; a missing interpreter is 2 | Scribe's copy exits 1 when it cannot scan, which reads as findings |
| `canon check` gives a script five variables; `check.sh` run directly gives it its whole environment | The same five variables, whichever way a script is started (`check.sh` or `canon check`) | Section 3 |

`-I` keeps Python from reading `PYTHON*` variables, the user's site directory and the
script's own directory; `-B` keeps it from writing bytecode beside a vendored file, which the
next integrity check would report as unlisted.

**Project data.** The wrapper passes no arguments. The [workspace dependency decision](4_decisions.md#the-project-declares-its-cargo-workspace-edges)
allows one project table, `[adopt.facts.crates]`. The format 2 reader reads and validates
that table from `canon.toml` and reads no Cargo manifests, so a project may declare and
validate the table before it takes the standard that checks it. Comparing the table to
Cargo metadata is the workspace dependency check supplied by an adopted standard (for
example `checks/layout.py`); it runs only when that standard supplies the check, and it
reads the table directly from `canon.toml` with Python 3.11 or later, using a
preinstalled Cargo toolchain. Declaring the table alone does not run that check. An
adopter cannot disable a check the adopted standard supplies through this table.

The five copies
differ in what they allow (one extra module name), which files they read (one reads only
`crates/`) and where the width comes from. Those differences are the divergence this design
removes. An exception one adopter needs is a deviation with baseline entries (section 5),
which records it where a reviewer and the canon's owner can see it.

**The cost.** An adopter whose standards carry a Python script needs `python3` on the path
where `check.sh` runs. The generated script needs POSIX sh and a SHA-256 tool, and `python3` where
an adopted standard holds a `.py` script; before `b5f4d21` it needed nothing beyond those two.
The Python version a script may assume is the build's to pin; the scripts ran here on 3.14
and the oldest in use across the adopters' runners was not read.

## 3. Trust and containment

Adopter CI executes code that came from the canon. That is true today for one script; this
design makes it true for thousands of lines, so the boundary is stated here whole.

**What is trusted.** The canon at the pinned commit, and nothing looser. A sync writes the
scripts, their checksums and the lock's tree hash for each standard, and the adopter approves
them by merging that change. The approval is bound to bytes, not names (STD-05 R21): a script
changed without its `SHA256SUMS` line does not run. A script changed together with its line
does run, because the list is local and unsigned, which the format already says; a change
inside the adopter can as easily edit the adopter's own CI file.

**What a script may do.** Read the working tree, run `git` to list files and print results.
When the adopted standard supplies it, the workspace dependency check may also run
`cargo metadata --format-version 1 --no-deps --locked --offline` from the repository root.
It writes nothing and makes no network request (STD-05 R20).

**What enforces it.**

| Guard | Covers | Does not cover |
|---|---|---|
| `check.sh` starts every script under `env -i` with the five variables, as `canon check` already did (shipped in `cd31031`) | Secrets in CI variables (STD-05 R10) | Files under `HOME`, the checkout's own credentials |
| `python3 -I -B`, one file, standard library | A module planted in the adopter's tree or the user's site; writes beside vendored files | What the standard library itself can do |
| The integrity check runs before any script | A vendored script edited without its checksum | One edited with it |
| `canon sync` and `canon status` name each script whose bytes differ between the pin and the target, added and removed ones included. Built | A script that changes with no version change: the reviewer is told code changed | A reviewer who does not read it |
| Deadline and output cap | A script that hangs or floods | Only under `canon check`; `check.sh` alone relies on the CI job's limit |

**What nothing enforces.** A script can read any file the CI user can read and open a
network connection. No sandbox is built; the owner accepted that at approval. One that behaves the same on the Linux and macOS
runners the adopters use was not looked for, and the scripts have one author, the canon's
owner. The defence is that a script is one file, changes only through the canon's own
review, and reaches an adopter only through a diff the adopter merges.

**Need.** STD-05 R10 asks that a child that is not fully trusted start from a cleared
environment with a named allowlist. The generated `check.sh` did not do that when read,
and every adopter runs it directly; since `cd31031` it starts each script under `env -i`
with the five variables, so both routes clear, and adopters get it at their next sync.

## 4. Audit

```sh
canon check --by-rule
canon check --by-rule --standard STD-12 --json
```

It was built as its own command, `canon audit`, and later folded into `canon check` as the
`--by-rule` flag with the same output, `--standard` filter and refusals; the `audit` command
and its MCP tool were removed.

A read. It runs the selected scripts under the same containment as `canon check`, reads their
finding lines on stdout, and prints for each rule: findings, files with findings, and the baseline's
total for that rule. With `--json` it also lists the findings, bounded. It never fails on
findings: exit 2 is kept for a script that could not run, and exit 1 for a run `check.sh`
refused before any script ran.

As built, it runs the generated `check.sh` as `canon check` runs it, not each script
alone, so the integrity stage, the freshness refusals and the containment are `check`'s; it
counts the finding lines that run printed. A script that exits 1 without a finding line is
marked `cannot run`, even beside another script's findings, so `--by-rule` never reports an
incomplete count as clean. `--standard` narrows the rows, not the run. The list
under `--json` is cut at 200 findings, with `total` counting all. Through MCP it is the `check`
tool with `by_rule`, annotated as one that may write because it runs code the client cannot see
([decision](../0-canon/4_decisions.md#the-mcp-surface)).

The `check` app alone reads how a run failed, for every mode: the first failure line (the text
after the first `FAIL: `, else the first line that is not blank) and how the script ended. The
modes differ in what they do with it:

| | `canon check` | `canon check --by-rule`, `canon baseline` |
|---|---|---|
| Exit 1 | `check_failed` after the payload, with the failure line, or none when nothing was printed | With a finding line, a count; else `check_failed` with the failure line when a `canon check: FAIL: ` line shows `check.sh` refused the run; else `check_cannot_run` |
| `canon check: cannot run` line | Not read; the exit decides | Read before the exit: `check_cannot_run` with that line's text |
| Any other exit but 0, a signal, the deadline, an interrupt | `check_cannot_run` after the payload, with how it ended | `check_cannot_run`, with how it ended and the first line that is not blank, when there is one |

`canon check` returns its payload with these failures; the other two return the error alone.
The MCP `check` tool follows the same split: an ordinary call returns the payload as its result
and carries the failure only in the payload's `exit` and `lines`.

Nothing is stored. A count is recomputed in seconds and a stored count goes stale at the next
commit. The figure that is kept is the baseline (section 5), and `canon status --clones` reads
each adopter's baseline from git objects, without running anything, to show recorded debt per
rule across a fleet.

**Need.** Orbit's debt was counted by a hand run of its own copy of the checker, and the
count of newly bound files for one version of STD-12 was measured by hand across seven
adopters and written into that standard's changelog.

## 5. The baseline

An adopter with findings it cannot fix in one change needs the gate on and the debt recorded.
Orbit shows both halves: its source-style wrapper fails only findings a change adds, by
checking the merge base again on every run, and its source-order gate keeps a file of counts
that may only shrink. That file is empty today, so the count form has carried a debt to zero
once.

**The file.** `canon.baseline` beside `canon.toml`: one line per rule and file, sorted,
tab-separated.

```
STD-12 §R13	4	crates/app/src/note/list.rs
STD-12 §R1	1	crates/app/src/passes/mod.rs
```

**The gate.** After a script runs, `check.sh` counts its findings by rule and path. A path
with more findings than its entry, or any finding with no entry, fails and is printed. Fewer
findings than the entry passes with a notice that the baseline can be lowered. The comparison
is in the generated POSIX script, so a repository needs no tool in CI for it.

**Who may have an entry.** Only a rule with a `[[adopt.deviation]]` in `canon.toml`. A `debt`
names when it is paid; a waiver stands. `canon lint` reports an entry whose rule has no
deviation. So the deviation says why and until when, and the baseline says where and how
much.

**The ratchet.**

- `canon baseline` rewrites the file from a fresh run: each entry becomes the lower of its
  value and the current count, and an entry at zero is removed. It adds or raises nothing.
- `canon baseline --admit 'STD-nn §Rn'` records the current counts for one rule. It refuses
  a rule with no deviation.
- `canon check --base <rev>` fails when an entry is new or higher than at `<rev>`, unless
  the lock's tree hash for that entry's standard also differs from `<rev>`: a sync that brings
  a new or stricter script may admit what it finds, and no other change may.

The last check needs git history and the lock, so it is in the tool and not in `check.sh`. An
adopter with a baseline runs it in CI against its base branch; an adopter with none needs
nothing.

**Need.** When the canon owns the gate, an adopter can no longer leave it off. Orbit holds
nine recorded deviations on STD-12's mechanical rules, and without a baseline its next sync
would fail on every one of them or the rules would have to be switched off there, which is
less than the ratchet it has now.

**The cost.** Counts are per file. A change that fixes one finding and adds another in the
same file passes. Orbit's wrapper catches that by comparing line text, in 404 lines and with
a second checkout; this design gives that precision up for a file a person can read.

## 6. A rule becomes portable

A rule moves from `local` to `portable` by `amend`'s `change`, with the script added in the
same call, and never by `editorial`. `change` bumps the standard's version and stamps
`changed`, so:

- the drift routine, which opens a sync for an adopter that is behind by version, carries
  the new gate to every adopter;
- the sync lists each adopter's deviations on the rule, as the
  [project design](../0-canon/2_design.md#62-deviations) says it does for any changed rule;
- the adopter's own copy of the gate is removed in that sync, and its findings are fixed
  there or admitted to the baseline.

A later fix to a script's bytes is `editorial`: the rule says what it said. It reaches an
adopter at its next sync, named as section 3 says.

`amend` refuses an `editorial` that sets the rule's kind or names a script, for any rule, as
`invalid_input` naming `op: change` as the versioned route.

**Need.** Read in the code before that refusal: an `editorial` could put a new script into every adopter's CI
with no version change and no `changed` stamp, and an adopter that is only editorially behind
may not be offered a sync. Whether the drift routine acts on an editorial distance was not
read.

Unverified: whether one `amend` call can move several rules in one version. If not, moving
STD-12's mechanical rules is one version each.

## 7. A gate that is configuration

Some rules are enforced by a lint the adopter's own build runs: `clippy::min_ident_chars`
for STD-12 R14, `wildcard_imports` and `enum_glob_use` for R15, the source-order lints for
R20 and R23, `rustfmt` for R11. The canon cannot run a compiler in every adopter.

It can read the configuration. A script checks that `Cargo.toml` enables the lint and that
`clippy.toml` holds the keys the rule names, and prints a finding when one is missing. The
rule is `portable`, the script is the gate on the configuration, and the lint's own run in
the adopter's build is the gate on the code.

No new check kind is added.

**Need.** Orbit's root workspace does not enable `min_ident_chars`, `wildcard_imports` or
`enum_glob_use`, and scribe does not enable `min_ident_chars`. Both are recorded only in
prose.

**The limit.** The script proves the lint is configured. That CI runs clippy with warnings
denied is another rule's gate.

## 8. Fix mode

Left out. Orbit's copy of the checker has `--fix` for two rules, written for a one-time
paydown that is under way with mechanical changes. The other four repositories gate the
whole tree and carry no debt, so a new finding there is a few lines in one change. A fixer
is real code that rewrites source; shipping it in every adopter's vendored copy needs a
second repository that wants it.

If it is added later, it is a separate command, never something `check.sh` can be asked to
do: the script that CI runs must not be able to write.

## 9. Migration order

1. **STD-12's Rust layout rules** (R12, R13, R16, R19, R21, R22, R26, R27): one Python
   script, taken from the template's copy, which is the origin, flattened to one file and
   printing the contract's line. Each adopter's sync deletes its own copy and its `make`
   line. This removes the five copies. The script follows the rule text of the version it
   lands with. Version 10 of STD-12 changed how R12 treats a run of `mod` declarations, and
   the five copies disagree on exactly that: one allows a blank line there, one reports more
   than one, one neither requires nor reports any, and one has no such case. Version 10 was
   not read here; the copy vendored in this repository is version 9.

   This repository has deleted its own Rust layout checks. `make ci-fast` runs the vendored
   `source_style.py` once, through `standards-check` and `check.sh`; `make structure` keeps only
   the local R1 check and the shell R2, R4 and R5 checks. The other adopters' copies were not
   read for this note.
2. **STD-12 R1**, the checker's names mode, as a second script.
3. **STD-02 R53**: its `rg` line becomes a script, and `checks.md` stops carrying a command
   to copy.
4. **The lint configuration rules** of STD-12 (R11, R14, R15, R20, R23).
5. **After that, by evidence:** a `local` rule moves when two adopters carry a script for
   it. Which those are cannot be listed today, because no adopter declares its gates.

Orbit admits a baseline at step 1 for whatever its paydown has not retired by then.

Not every `local` rule moves. A rule whose gate needs the adopter's build, its tests or its
service stays `local`, and `[adopt.gates]` stays the place to declare it.

## 10. The certification ledger

The [certification ledger](../_archived/certification-ledger/1_overview.md) was a separate
design, since removed: a record of the files a reader has checked against the rules no machine checks. This design
changes it in one way. Each rule that gains a script leaves the set a reader must cover, so
the ledger's subject shrinks toward rules that are judgement and nothing else. The baseline
gives a mechanical rule what the ledger was to give a reader-checked one: a figure per
repository that only goes down. The two do not overlap, and nothing here depends on it.

## 11. Verification

Read or measured on 2026-12-08:

- canon's code at `3d0b862` for section 1.
- The five copies of the source-style checker, Orbit's two wrappers, each repository's
  `Cargo.toml`, `clippy.toml`, `canon.toml`, `Makefile` and CI workflow, at the commit each
  local checkout was on.
- R53's history in formation's vendored `checks.md`.
- A whole-tree run of this repository's checker: 2.2 seconds for 294 files.

Not measured: the same run on Orbit's 5,285 files; the Python versions on the adopters'
runners; whether one `amend` moves several rules; whether the drift routine acts on an
editorial distance; how many `local` rules a script could check.

The build's tests follow the template: unit tests of the finding grammar and the count
comparison, a golden for each command, a test that a script sees none of the caller's
variables, and a test that an entry raised without a moved pin fails.

## 12. Concerns & Honest Limitations

- **A script is not sandboxed.** Section 3 says what that leaves open.
- **The checksum list is not provenance.** It catches an edit, not a forged copy.
- **The baseline counts per file.** A finding traded for another in one file passes.
- **The ratchet needs the tool and the base commit.** `check.sh` alone will pass an entry
  someone raised by hand.
- **Python becomes a requirement** for an adopter of a standard with a Python script.
- **`check.sh` alone has no deadline.** A script that hangs is stopped by the CI job.
- **One behaviour for every adopter.** A repository that needs the checker to differ must
  record a deviation, or the canon's script must change for all.
- **Most `local` rules stay `local` for now.** The migration is five steps with named rules;
  the rest waits on evidence that does not exist while no gate is declared.
- **A lint script proves configuration only.**

## Task References

No public task is filed yet.
