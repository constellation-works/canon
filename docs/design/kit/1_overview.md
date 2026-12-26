---
title: Kit — Overview
id: DS-02
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-26
last_validated: 2026-12-17
status: Accepted
feature: kit
doc_role: overview
stage: shipped
next: —
type: design
summary: How canon inherits, tracks, and audits the Rust CLI template and cw-kit foundation decisions across its crates, gates, and standards deviations.
tags: [kit]
paths: ["Makefile", "scripts/**", "crates/**"]
related_features: [kit]
---

# Kit — Overview

This feature design tracks the template-level and `cw-kit` foundation decisions,
standard deviations, and rule-coverage audits that `canon` carries from the
constellation Rust CLI template (`template.toml`, version 43, kind `cli`),
together with the historical per-kind template-copy design from which the
folder originated.

## 1. Motivation

In the upstream Rust CLI template, `scripts/init.sh` removed the example
domain's design folder when instantiating a project copy. A standard deviation
recorded only inside the example's decisions left every other copy kind—such as
`cli-bare` or `workspace`—even though the shared gate scripts and crate
scaffolding that carried the deviation stayed behind. A reviewer reading that
copy's decisions could not tell a deliberate departure from an oversight.

Moving every shared deviation and unexercised-rule record into `docs/design/kit/`
kept that record outside the example folder so it survived in every copy kind.
`canon` later removed the template's example domain
([scaffold](../_archived/scaffold/1_overview.md)) and dropped the upstream
per-kind instantiation scripts, but keeps this folder as the active record for
template-inherited gates, pinned `cw-kit` crates, and standards compliance.

## 2. Core Concepts

- **Template baseline** — `template.toml` records the Rust CLI template version
  (`43`) and kind (`cli`) from which `canon` was generated.
- **`cw-kit`** — the nine `cw-*` crates from `constellation-works/satellites`
  pinned in `Cargo.toml` (`cw-app`, `cw-cli`, `cw-mcp`, `cw-base`, `cw-fs`,
  `cw-sqlite`, `cw-git`, `cw-supervise`, and dev-only `cw-testkit`).
- **Kit decisions** — [4_decisions.md](4_decisions.md) records deviations from
  adopted standards, lists standard rules not yet exercised by the codebase, and
  audits exercised rules with call sites and open gaps.
- **Adopted deviations** — `canon.toml` links kit-level waivers (`[[adopt.deviation]]`)
  to their settled decision entries in [4_decisions.md](4_decisions.md).

## 3. At a Glance

| Concern | File | Notes |
|---|---|---|
| Template baseline | [template.toml](../../../template.toml) | Records template version 43, kind `cli` |
| Pinned `cw-kit` crates and lint config | [Cargo.toml](../../../Cargo.toml) | Pins each of the nine `cw-*` crates to an exact version |
| Layering and kit dependency table | [ARCHITECTURE.md](../../../ARCHITECTURE.md) | Enforced by `scripts/check-dependency-direction.sh` |
| Gate targets and pre-handoff checks | [Makefile](../../../Makefile) | Runs `ci-fast`, `ci-lint`, `test`, and `goldens` |
| Structure and documentation gates | [scripts/](../../../scripts/) | Source-style, module, link, frontmatter, and index checks |
| Adopter deviation registry | [canon.toml](../../../canon.toml) | Each `[[adopt.deviation]]` whose `decision` is in `4_decisions.md` links there; the rest link to `docs/design/0-canon/4_decisions.md` |
| Current `canon init` implementation | [create.rs](../../../crates/canon-core/src/app/init/create.rs) | Replaced upstream `scripts/init.sh` per-kind copies |
| Current `canon init` integration tests | [init.rs](../../../crates/canon/tests/init.rs) | Verifies `canon.toml` and `<path>/_template/` output |
| Legacy template-copy context and current design | [2_design.md](2_design.md) | Preserves the original scope's per-kind design and current behavior |
| Decisions and rule-coverage audit | [4_decisions.md](4_decisions.md) | Deviations, unexercised rules, exercised call sites, and open points |

## Task References

- No public task ID is cited; task provenance is tracked in the project tracker.
