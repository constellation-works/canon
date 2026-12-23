---
title: Kit — Design
owner: claude
created_date: 2026-12-17
updated_date: 2026-12-22
last_validated: 2026-12-17
status: Accepted
feature: kit
doc_role: design
type: design
summary: How the template-inherited gates, cw-kit integration, legacy per-kind copy design, and current canon initialization and deviation audit relate in the repository today.
tags: [kit]
paths: ["Makefile", "scripts/**", "crates/**"]
related_features: [kit]
---

# Kit — Design

This design covers how `docs/design/kit/` functions in `canon` today and
preserves the historical template-copy context from the retired `1_scope.md`.
Product commands and architecture belong in [0-canon/2_design.md](../0-canon/2_design.md);
the removed example domain and its kept store, audit, and output layering are
archived in [_archived/scaffold/2_design.md](../_archived/scaffold/2_design.md).

## 1. Historical Per-Kind Copy Design (Retired in canon)

The original scope document defined how the upstream Rust CLI template kept
shared decisions visible across every generated copy kind (`cli`, `cli-bare`,
`workspace`) when `scripts/init.sh` stripped the example domain:

- Every copy kind kept [4_decisions.md](4_decisions.md) with an active decision
  for each standard deviation carried by its own code and gate scripts, and for
  each rule left unexercised, without naming the example domain.
- Decisions covering gate scripts, `Makefile` targets, or vendored files sat
  outside any region and reached every kind.
- Decisions covering Rust crates sat inside a `crates` region so the
  crate-less `workspace` kind dropped them; `scripts/template-manifest.txt`
  listed the file as `regions`.
- Deviations specific to the example domain stayed in the example's own
  decisions.
- Upstream verification ran `scripts/check-template.py`, which checked each
  decision title against the kinds that carried it and failed on missing,
  superseded, or misplaced region entries, alongside `crates/canon/tests/template.rs`
  over copies produced by `scripts/init.sh`.

## 2. Current Canon Initialization

The per-kind template instantiation machinery described above is absent from
`canon`: `scripts/init.sh`, `scripts/template-manifest.txt`,
`scripts/check-template.py`, and `crates/canon/tests/template.rs` are not
tracked in this repository.

Current initialization in `canon` starts a canon rather than a template copy:
[crates/canon-core/src/app/init/create.rs](../../../crates/canon-core/src/app/init/create.rs)
validates the canon name and standards directory in memory, stages five
standard template files (`STD-nn.md`, `why.md`, `checks.md`, `exemplars.md`,
`CHANGELOG.md`) under `<path>/_template/`, renames the staging directory into
place, and writes `canon.toml`. This behavior is covered by
[crates/canon/tests/init.rs](../../../crates/canon/tests/init.rs). No current
gate checks decision regions or per-kind template copies.

## 3. Active Kit Surface, Gates, and Decision Tracking

In `canon`, the `kit` feature governs three active surfaces:

- **Pinned `cw-kit` foundation:** [Cargo.toml](../../../Cargo.toml) pins all
  nine `cw-*` crates (`cw-app`, `cw-cli`, `cw-mcp`, `cw-base`, `cw-fs`,
  `cw-sqlite`, `cw-git`, `cw-supervise`, and dev-only `cw-testkit`) to exact versions
  from `crates.io`. [ARCHITECTURE.md](../../../ARCHITECTURE.md) states the
  allowed crate edges, which [scripts/check-dependency-direction.sh](../../../scripts/check-dependency-direction.sh)
  verifies from `cargo metadata --no-deps --locked`.
- **Template-inherited gates:** [Makefile](../../../Makefile) and [scripts/](../../../scripts/)
  enforce formatting (`fmt-check`), structure and architecture checks
  (`structure`), vendored standards (`standards-check`), documentation checks
  (`docs-check`), and plugin checks (`plugin-check`) in `make ci-fast`, plus
  Clippy lints and `cargo deny` in `make ci-lint`.
- **Decisions and rule-coverage audit:** [4_decisions.md](4_decisions.md)
  records kit-level deviations (local missing-tool fallbacks, `docs/standards/`
  frontmatter exemption, the content-edit date window, `cw_base::Error`
  wrapping, non-Unix ownership checks, and upstream `cw-supervise` unbounded
  channels cited in [canon.toml](../../../canon.toml)),
  tracks rules the codebase does not exercise, and audits exercised rules with
  their call sites and open gaps.

## 4. Concerns & Honest Limitations

- **Unchecked region markers and call-site drift:** Because `scripts/check-template.py`
  is absent, no automated gate checks decision regions, per-kind coverage, or
  whether file paths and line references in [4_decisions.md](4_decisions.md)
  match current code; accuracy depends on review and targeted updates.
- **Upstream `cw-kit` coupling:** Deviations and gaps attributed to pinned
  `cw-*` crates (such as unbounded `cw-supervise` channels and `reap` behavior
  noted in [4_decisions.md](4_decisions.md#open-points)) wait on upstream
  `constellation-works/satellites` releases because `canon` does not fork the
  kit.
- **Pending owner deviation decisions:** Two open points in
  [4_decisions.md](4_decisions.md#open-points) — the diagnostic bare PID in
  `worktree/lock.rs` (`STD-03@3 §R14`) and process/memory ceilings on CI runners
  (`STD-03@3 §R22`) — remain awaiting an owner decision and have no
  `[[adopt.deviation]]` entry in [canon.toml](../../../canon.toml).

## Task References

- No public task ID is cited; task provenance is tracked in the project tracker.
