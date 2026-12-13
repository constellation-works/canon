---
type: guide
summary: Start page for canon's documentation, organized by subject from setup and adoption through checking, authoring and maintainer guides.
created_date: 2026-12-10
updated_date: 2026-12-13
---

# canon documentation

Start with [Using canon](usage.md) for the day-to-day workflow, or pick a subject below.

## Setting canon up

- [Using canon](usage.md): day-to-day workflows, what to ask agents for and where decisions come back to you.
- [Install](reference/install.md): release binaries, building from source and version output.
- [Plugins](reference/plugins.md): `canon setup` for Claude Code, Codex and Antigravity, plus the Orbit plugin overview.
- [MCP server](reference/mcp.md): serving canon commands as MCP tools and the tool access table.
- [Settings](reference/settings.md): environment variables, the data directory, the audit log and troubleshooting.
- [Orbit adapter](../plugin/.orbit-plugin/README.md): configuration, grants, sync staging, inbox bridge and routines in an Orbit workspace.

## Adopting a canon

- [Adopt, fetch and sync](reference/adopt.md): declaring adopted standards, mirroring a canon and vendoring pinned copies.
- [Status](reference/status.md): auditing adopter pins, integrity, upkeep cadence, inbox counts and status reports offline.
- [Format](format.md): how a canon and an adopter's vendored copy lay out their files, rules, checks, lock and baselines.

## Checking a repository

- [Check](reference/check.md): running the vendored check script, integrity checks, baselines and pin distance.
- [Resolve](reference/resolve.md): finding which adopted standards, subgroups and rules bind a set of paths, tags or citations.
- [Certification ledger](reference/ledger.md): recording file reviews with `certify` and choosing due batches with `due`.

## Writing rules

- [Init and migrate](reference/start.md): starting a new canon or migrating a legacy standards directory to format 1.
- [Lint](reference/lint.md): checking a canon's structure, adopter declarations, generated indexes, baselines and foresight answers.
- [Amend and reindex](reference/amend.md): adding, changing, merging, retiring and renumbering rules, and regenerating format 2 indexes.
- [Upkeep, health and foresight](reference/upkeep.md): reviewing unused or overlapping rules, measuring canon health and tracking foresight questions.
- [Inbox](reference/inbox.md): filing gaps, misses and corrections, importing from Scribe and configuring a command backend.
- [Command reference](reference/README.md): every reference page in one list, with shared command-line output and error behaviour.

## For maintainers and agents

- [Architecture](../ARCHITECTURE.md): crate layering, allowed and forbidden dependencies and the component map.
- [Architecture overview](architecture/README.md): end-to-end invocation flow across `canon`, `canon-core` and `canon-store`.
- [Development rules](development.md): code, lint, boundary, auditing, output, error, contract and testing rules.
- [Design records](design/FEATURES.md): feature board by delivery stage, with links to each feature's overview, design and decisions.
- [Design conventions](design/CONVENTIONS.md): how feature folders, frontmatter and decision records under `docs/design/` are laid out.
- [Contributing](../CONTRIBUTING.md): local setup, required checks and agent workflow rules.
- [Releasing](../RELEASING.md): operator procedure for validating, tagging and publishing a release.
- [Documentation index](INDEX.md): generated list of every document in the repository with its one-line summary.
