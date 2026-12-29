---
title: "Overview: check script"
id: DS-04
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-29
status: Accepted
feature: check-script
type: design
doc_role: overview
stage: building
next: "Build step 5: migrate the checkers in the order of design §9."
summary: "Approved; the cleared environment, Python check scripts and baseline count comparison, the per-rule count (built as `canon audit`, now `canon check --by-rule`), the `canon baseline` writer and `canon check --base` ratchet are built; `canon sync` reports added, changed and removed scripts, and `canon status --clones` reports script drift and baseline totals, while the vendored `check.sh` runs mechanical rule scripts in a cleared environment."
---

# Overview: check script

The owner approved this design on 2026-12-08 with its six recommendations as written
([section 4](#4-decided-at-approval)). Built so far: the cleared environment, which shipped in
`cd31031` ([section 3](#3-at-a-glance)); Python check scripts with the optional `:<line>`
finding line, which shipped in `b5f4d21` ([section 2](2_design.md#2-the-script-contract)); and
the count comparison against the baseline, which shipped in `7a7abc9`
([section 5](2_design.md#5-the-baseline)). The per-rule count ([section 4](2_design.md#4-audit)), built as
`canon audit` and since folded into `canon check --by-rule`,
the `canon baseline` writer and the `canon check --base` ratchet are also built. `canon sync`
reports added, changed and removed check scripts, and `canon status --clones` reports script
drift and baseline totals. The remaining work is the migration in the [build order](#5-build-order).

The owner asked that each rule of a standard be able to carry a script that checks and audits
it, and that canon store and manage those scripts. Most of that mechanism exists: a standard
may hold `checks/`, a rule names its script, a sync vendors it and the generated `check.sh`
runs it ([format.md §5](../../format.md#5-checks)). It is barely used. Of the 294 live rules
in the ten standards vendored here, 11 are `portable`, all in one standard with one script;
145 are `local`, which leaves each adopter to write its own gate. This design says what has to
change for the scripts adopters wrote to move into the canon, and what is only migration.

## 1. Motivation

Read on 2026-12-08 in the five repositories that check the source-style standard (STD-12):

| What was observed | Evidence |
|---|---|
| One checker, five copies, none the same | No two entry files are byte-identical. This repository's copy does not check R27, though the template it was made from does. Scribe's is a separate implementation that reads only `crates/`, takes its width from `rustfmt.toml` and has no exemption for generated files. Formation's allows a module name the others reject |
| No count of findings | Orbit's whole-tree debt, about 8,700 findings, was counted by running its checker by hand |
| No way to gate a tree that has debt | Orbit runs a 404-line wrapper that builds two snapshots and fails only on findings a change adds. Its other gate keeps a count baseline that may only shrink, and that file is empty today |
| No place for a script | A structure gate for STD-02 R53 lives as a command in a table cell of `checks.md`, to be copied. It had three versions in two days: 801 characters of shell, 2,757 of inline Python, 307 of `rg` |
| A gate that is only lint configuration | Orbit's root workspace does not enable three lints STD-12 names, and scribe does not enable one |
| Nobody declares a gate | None of the 13 adopter declarations holds `[adopt.gates]`, so nothing can count per-adopter coverage |
| The scripts run with CI's whole environment | The generated `check.sh` starts each script with `sh` and passed its own environment on, before `cd31031`; only `canon check` cleared it |

## 2. Core concepts

- **Check script.** A file under a standard's `checks/` that one or more rules name. The
  canon owns it; a sync vendors it; `check.sh` runs it.
- **Finding.** One line a script prints: the rule, the path, and what is wrong.
- **Audit.** A run that counts findings per rule and file and fails nothing.
- **Baseline.** The adopter's file of recorded debt: for a rule and a file, how many findings
  are tolerated. It exists only under a recorded deviation.
- **Ratchet.** The rule that a baseline entry may be lowered at any time and raised only in
  the change that moves the standard's pin.

## 3. At a glance

What is new, what is migration, and the need each answers.

| Part | Design section | New or migration | The need |
|---|---|---|---|
| Python beside POSIX sh | [2](2_design.md#2-the-script-contract) | Shipped in `b5f4d21` | Every real checker is Python; one became an inline program in a table cell |
| A cleared environment in `check.sh` | [3](2_design.md#3-trust-and-containment) | Shipped in `cd31031` | Canon code runs in every adopter's CI with that job's variables |
| Script diffs in sync and clone status | [3](2_design.md#3-trust-and-containment) | Built in `0caba0d` | `canon sync` names added, changed and removed scripts; `canon status --clones` reports script drift and baseline totals |
| Per-rule count (`canon check --by-rule`, built as `canon audit`) | [4](2_design.md#4-audit) | Built | Orbit's debt was counted by hand |
| The baseline and its ratchet | [5](2_design.md#5-the-baseline) | Count comparison shipped in `7a7abc9`; `canon baseline` writer and the `canon check --base` ratchet built | A canon-owned gate cannot be switched off by an adopter with debt, and Orbit's present gate is a ratchet |
| A rule becomes `portable` by a version | [6](2_design.md#6-a-rule-becomes-portable) | A rule for an existing operation | `amend` refuses the move as `editorial`; `change` bumps the version and stamps `changed` |
| A lint gate as a script that reads the configuration | [7](2_design.md#7-a-gate-that-is-configuration) | Migration | The missing lints above |
| Moving the five checkers into the canon | [9](2_design.md#9-migration-order) | Migration | The five copies |

## 4. Decided at approval

The owner settled these six on 2026-12-08, each as recommended. The reason and the cost of each
are in [4_decisions.md](4_decisions.md).

1. **Languages.** POSIX sh and Python 3, standard library only, one file a script. Nothing
   else.
2. **Containment.** A cleared environment, the interpreter's isolated mode, a script that is
   one reviewed file, and the sync's diff as the adopter's approval. No sandbox: a script can
   still read the runner's disk and reach the network, and the docs say so.
3. **The baseline.** Counts per rule and file in the adopter's repository, allowed only for a
   rule with a recorded deviation, raised only in the change that moves the pin.
4. **A rule becomes `portable` by a `change`**, which bumps the standard's version. The
   editorial route is refused. A later fix to a script's bytes stays editorial.
5. **No fix mode.**
6. **A gate that is lint configuration** is a script that reads the manifest and fails when
   the lint is off. No new check kind.

## 5. Build order

1. `check.sh`: Python scripts, shipped in `b5f4d21`, the cleared environment, shipped in
   `cd31031`, and the count comparison against the baseline, shipped in `7a7abc9`.
2. `canon audit`, built; since folded into `canon check --by-rule`.
3. `canon baseline`, and the ratchet check in `canon check --base`, built.
4. `canon sync` names added, changed and removed scripts; `canon status --clones` reports
   script drift and baseline totals, built in `0caba0d`.
5. Migrate the checkers in the order of [design §9](2_design.md#9-migration-order).

## 6. Not in it

- **A fix mode.** Decision 5.
- **A sandbox.** Decision 2.
- **Other languages, and scripts that import a package.**
- **Arguments to a script**, a path list among them. A whole-tree run of the checker takes
  about two seconds here; on Orbit's 5,285 files it was not timed.
- **Per-adopter settings for a script.** An adopter's exception is a deviation and its
  baseline entries; the one exception is the project table `[adopt.facts.crates]` in
  `canon.toml`. The format 2 reader reads and validates that table and reads no Cargo
  manifests, so declaring it does not by itself run a Cargo graph check. The workspace
  check compares the table to Cargo metadata only when the adopted standard supplies
  that check ([decision](4_decisions.md#the-project-declares-its-cargo-workspace-edges)).
- **Running a compiler.** A lint's own run stays the adopter's.
- **A stored audit.** The baseline is the stored figure; a count is recomputed in seconds.
- **Rules only a reader can check.** They keep `check = "review"`.

## Task References

No public task is filed yet. The request and its tracking are in the private tracker.
