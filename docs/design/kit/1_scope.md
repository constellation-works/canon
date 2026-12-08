---
title: Kit — Scope
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-07
status: Accepted
feature: kit
doc_role: scope
type: design
summary: The original design for keeping template-kind decisions visible across project copies; current canon initialization no longer implements those per-kind copies.
stage: shipped
next: —
---

# Kit — Scope

This scope records the kind-specific copy design that motivated the kit
decisions; it does not describe current canon behavior. Current code and
verification are recorded below.

## Problem

`scripts/init.sh` removes the design folder of the example with the example.
A deviation recorded only there left every other kind of copy, because the
code and the gate scripts that deviate stay: a project made with `cli-bare` or
`workspace` carried the deviation and no record of it, and a reviewer reading
its decisions could not tell a deliberate departure from a mistake.

## Goal

Every kind of copy holds, in [4_decisions.md](./4_decisions.md), an active
decision for each standard deviation that its own code and scripts carry, and
for each rule they leave unexercised. Nothing in the folder names the example,
so it survives in every kind.

## Shape

- A decision about a gate script, a Makefile target or a vendored file sits
  outside any region and reaches every kind.
- A decision about the crates sits inside a crates region of the file, so the
  `workspace` kind, which has no crate, drops it.
- `scripts/template-manifest.txt` lists the file as `regions`.
- A deviation the example alone carries stays in the example's own decisions.

## Verification

The per-kind copy machinery described by this design is absent from the
current repository: `scripts/init.sh`, `scripts/template-manifest.txt`,
`scripts/check-template.py` and `crates/canon/tests/template.rs` are not
tracked. Current canon initialization is implemented in
`crates/canon-core/src/app/init/create.rs` and covered by
`crates/canon/tests/init.rs`; it writes `canon.toml` and a standard skeleton
under `<path>/_template/`. No current gate checks decision regions or
per-kind copies.
