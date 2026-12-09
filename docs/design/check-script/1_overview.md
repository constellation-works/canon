---
title: "Overview: check script"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-08
status: Draft
feature: check-script
type: design
doc_role: overview
stage: designing
next: "The owner reviews the draft and answers its six open points; nothing is built before that."
summary: "Draft, not accepted: the canon ships the script that checks each mechanical rule, in POSIX sh or Python, run by the vendored check.sh in a cleared environment, with an audit that counts findings per rule and a baseline of recorded debt that only goes down."
---

# Overview: check script

Draft, not accepted. Nothing here is built.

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
| Nobody declares a gate | None of the 13 adopter declarations holds `[adopt.gates]`, so `canon health` cannot count per-adopter coverage |
| The scripts run with CI's whole environment | The generated `check.sh` starts each script with `sh` and passes its own environment on; only `canon check` clears it |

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
| Python beside POSIX sh | [2](2_design.md#2-the-script-contract) | New | Every real checker is Python; one became an inline program in a table cell |
| A cleared environment in `check.sh` | [3](2_design.md#3-trust-and-containment) | New | Canon code runs in every adopter's CI with that job's variables |
| Changed scripts named at sync | [3](2_design.md#3-trust-and-containment) | New | A script can change with no version change, and an adopter's approval is the sync |
| `canon audit` | [4](2_design.md#4-audit) | New | Orbit's debt was counted by hand |
| The baseline and its ratchet | [5](2_design.md#5-the-baseline) | New | A canon-owned gate cannot be switched off by an adopter with debt, and Orbit's present gate is a ratchet |
| A rule becomes `portable` by a version | [6](2_design.md#6-a-rule-becomes-portable) | A rule for an existing operation | Today the move can be made with no version and no `changed` stamp |
| A lint gate as a script that reads the configuration | [7](2_design.md#7-a-gate-that-is-configuration) | Migration | The missing lints above |
| Moving the five checkers into the canon | [9](2_design.md#9-migration-order) | Migration | The five copies |

## 4. Open points for the owner

Each has one recommendation, and the design text assumes it.

1. **Which languages.** POSIX sh and Python 3, standard library only, one file a script.
   *Recommended.* Nothing else has been needed. The cost: an adopter whose standards carry a
   Python script needs `python3` in CI.
2. **What contains a script.** A cleared environment, the interpreter's isolated mode, a
   script that is one reviewed file, and the sync's diff as the adopter's approval. No
   sandbox: a script can still read the runner's disk and reach the network.
   *Recommended:* accept that, and say it in the docs.
3. **The baseline.** Counts per rule and file in the adopter's repository, allowed only for a
   rule with a recorded deviation, raised only in the change that moves the pin.
   *Recommended.* The alternative is no baseline: a deviation switches a rule's script off for
   that adopter, which loses the ratchet Orbit has today.
4. **How a rule becomes `portable`.** By a `change`, which bumps the standard's version, so
   the existing drift routine carries it to every adopter and each adopter's deviations on it
   are re-read. A later fix to a script's bytes stays editorial. *Recommended.*
5. **A fix mode.** *Recommended: leave it out.* Orbit's copy has one for two rules, and its
   debt is being retired now by mechanical changes. Bring it in when a second repository
   needs the same fixer.
6. **A gate that is lint configuration.** A script that reads the manifest and fails when the
   lint is off; no new check kind. *Recommended.* It proves the gate is configured, not that
   CI runs it.

## 5. Build order

1. `check.sh`: a cleared environment for every script, Python scripts, and the count
   comparison against the baseline. The format's section 5 and lint follow.
2. `canon audit`.
3. `canon baseline`, and the ratchet check in `canon check`.
4. Sync names the scripts whose bytes change.
5. The migration, in the order of [design §9](2_design.md#9-migration-order).

## 6. Not in it

- **A fix mode.** Open point 5.
- **A sandbox.** Open point 2.
- **Other languages, and scripts that import a package.**
- **Arguments to a script**, a path list among them. A whole-tree run of the checker takes
  about two seconds here; on Orbit's 5,285 files it was not timed.
- **Per-adopter settings for a script.** An adopter's exception is a deviation and its
  baseline entries.
- **Running a compiler.** A lint's own run stays the adopter's.
- **A stored audit.** The baseline is the stored figure; a count is recomputed in seconds.
- **Rules only a reader can check.** They keep `check = "review"`.

## Task References

No public task is filed yet. The request and its tracking are in the private tracker.
