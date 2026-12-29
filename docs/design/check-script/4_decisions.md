---
title: "Decisions: check script"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-29
status: Accepted
feature: check-script
type: design
doc_role: decisions
summary: "Decisions for check scripts: two languages, a cleared environment and no sandbox, a count baseline under a deviation, a version for a rule that becomes portable, no fix mode, lint gates as scripts, and projects declaring their Cargo workspace edges."
---

# Decisions: check script

A decision is recorded here by title, with what forced it, what was chosen and what it costs.
The owner approved the design and the first six choices together on 2026-12-08, each as the draft
recommended. The mechanisms are in [2_design.md](2_design.md).

## A check script is POSIX sh or Python 3, one file, standard library only

**Recorded:** 2026-12-08 · no public task · approved by the owner with the design
**Principles:** CP-7 over CP-4: the two languages in use are admitted and no third, at the price of `python3` in an adopter's CI.

### Context

`checks/` admitted POSIX sh only. Every copy of the source-style checker is Python or wraps
it, and one gate was written as 2,757 characters of inline Python in a table cell because a
standard had nowhere to put a file.

### Decision

A script is `<name>.sh`, run with `sh`, or `<name>.py`, run as `python3 -I -B`. It is one
file and loads only its language's standard library. A request for another language is
answered by this entry until a rule exists that neither can check.

### Consequences

- A sync's reviewer reads one file per script.
- Cost: an adopter of a standard that carries a Python script needs `python3` where
  `check.sh` runs, and a checker written as a package is flattened before it moves in.

## Canon code runs in an adopter's CI in a cleared environment, with no sandbox

**Recorded:** 2026-12-08 · no public task · approved by the owner with the design
**Principles:** CP-1; CP-4 over CP-2: the environment is cleared and what stays open is stated, and no sandbox is built before a need shows.

### Context

The generated `check.sh` passed its own environment to every script, and every adopter runs
it directly. Moving the adopters' checkers into the canon turns one vendored script into
thousands of lines that run in every adopter's CI.

### Decision

Every script starts from `env -i` with `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR`,
whichever way it is started. A sync and a status name each script whose bytes change. Nothing
confines a script's reads or its network use; the docs say that, and the adopter's approval
is the sync it merges.

### Consequences

- A secret in a CI variable does not reach canon code.
- Cost: a script can read any file the CI user can and open a connection. The guard against
  that is review of one file per script, at the canon and again at each sync.

## Recorded debt is a count per rule and file, under a deviation, and only goes down

**Recorded:** 2026-12-08 · no public task · approved by the owner with the design
**Principles:** CP-1 over CP-4: debt is counted and may only fall, at the price of a second file and the tool in CI.

### Context

A gate the canon owns cannot be left off by an adopter with findings. Orbit held nine
deviations on mechanical rules of one standard, gated only the findings a change added, and
had carried another debt to zero with a file of counts.

### Decision

`canon.baseline` holds, for a rule and a file, how many findings are tolerated. A rule may
have entries only while `canon.toml` records a deviation on it. An entry is lowered at any
time and is added or raised only in the change that moves the standard's pin.

### Consequences

- An adopter with debt runs the whole-tree gate from the first sync.
- Cost: a finding traded for another in the same file passes, and the check that an entry was
  not raised needs the canon binary and the base commit in CI.

## A rule becomes portable by a version, never by an editorial change

**Recorded:** 2026-12-08 · no public task · approved by the owner with the design
**Principles:** CP-3, CP-1: code that starts running in every adopter arrives the one way any rule change does.

### Context

`amend`'s `editorial` could set a rule's check kind and script with no version and no
`changed` stamp, so a new gate could reach an adopter unannounced, and an adopter only
editorially behind might never be offered it.

### Decision

A rule moves to `portable`, or gains a script, by `change`. `amend` refuses the same through
`editorial`. A later fix to a script's bytes is editorial.

### Consequences

- The drift routine carries a new gate, and each adopter's deviations on the rule are re-read.
- Cost: every rule that moves bumps its standard's version; whether several can move in one
  version was not verified.

## The canon ships no fixer

**Recorded:** 2026-12-08 · no public task · approved by the owner with the design
**Principles:** CP-7, CP-2: one repository used a fixer once, so it is shaped when a second needs it.

### Context

One of the five checker copies can rewrite source for two rules, written for a single
paydown. The other four repositories gate the whole tree and carry no debt.

### Decision

A check script only reads. A fixer is not vendored, and `check.sh` can never be asked to
write. The question reopens when a second repository needs the same fixer.

### Consequences

- The script CI runs cannot change the tree.
- Cost: a repository paying down debt writes or borrows its own fixer.

## A gate that is lint configuration is a script that reads the configuration

**Recorded:** 2026-12-08 · no public task · approved by the owner with the design
**Principles:** CP-4, CP-5: the cheap check is taken and its limit is stated.

### Context

Several rules are enforced by a lint the adopter's build runs. Two adopters had such lints
switched off, recorded only in prose, and the canon cannot run a compiler in every adopter.

### Decision

The rule is `portable` and its script fails when the manifest does not enable the lint or the
lint's settings are missing. No check kind is added for it.

### Consequences

- A lint switched off is a finding in every adopter.
- Cost: the script proves the lint is configured, not that CI runs it with warnings denied.

## The project declares its Cargo workspace edges

**Recorded:** 2026-12-29 · approved by the owner
**Principles:** CP-3 and CP-4. One shared check can enforce the dependency tables that projects already review.

### A Rust workspace declares the direct dependencies its crates may take

A project already reviews these permissions in its dependency script alongside its architecture. Put the permissions in the project’s `canon.toml` and check them once with the shared `checks/layout.py`. This is the only project fact added. For example, Canon’s table would be

```toml
[adopt.facts.crates]
canon = { normal = ["canon-core"] }
canon-core = { normal = ["canon-store"], dev = ["canon-store"] }
canon-store = {}
```

Use Cargo package names. Each workspace member has one row. Each list grants direct edges of that kind alone. An omitted list is empty. The only kinds are `normal`, `build` and `dev`. A test may depend on its own package to enable test features when the row names it under `dev`. A grant covers every target and feature configuration. Projects keep narrower local restrictions.

Run `cargo metadata --format-version 1 --no-deps --locked --offline` once from the repository root. Select packages by workspace member ID and match direct path dependencies to member directories and package names. Inspect every declaration, including optional, renamed and target-specific dependencies. Use the package name before renaming. Treat Cargo’s null kind as normal. Check declarations without compiling, resolving the full graph or parsing Rust. Keep existing checks for lockfiles, external and kit packages, reserved prefixes, cycles, module boundaries and Clippy.

Missing rows, stale rows, unknown member targets and unlisted edges are findings. Report the source manifest, kind and target for an edge, and `canon.toml` for a table problem. Missing input, malformed tables, unknown fields, duplicate entries within a list, failed Cargo or ambiguous metadata mean the check cannot run. An empty row grants no dependencies. There is no catch-all.

### Consequences

- Cost: the check requires Python 3.11 or newer and a preinstalled Cargo toolchain. Older Canon readers reject the new table.
- The reader can accept the table before a project takes the standard that checks it. Projects retain their existing gates until both checks agree on the same revision.

## Task References

No public task is filed yet.
