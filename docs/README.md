---
type: guide
summary: Start page for canon's documentation, organized by subject from setup and adoption through checking, authoring and maintainer guides.
created_date: 2026-12-10
updated_date: 2026-12-28
---

# canon documentation

Start with [Using canon](usage.md) for the day-to-day workflow, or pick a subject below.

Documentation website: [canon.constellation-works.com](https://canon.constellation-works.com).

## Setting canon up

- [Using canon](usage.md): day-to-day workflows, what to ask agents for and where decisions come back to you.
- [Install](reference/install.md): release binaries, building from source and version output.
- [Plugins](reference/plugins.md): `canon setup` for Claude Code, Codex and Antigravity, plus the Orbit plugin overview.
- [MCP server](reference/mcp.md): serving canon commands as MCP tools and the tool access table.
- [Settings](reference/settings.md): environment variables, the data directory, the audit log and troubleshooting.
- [Orbit adapter](../plugin/.orbit-plugin/README.md): configuration, grants, sync staging, inbox bridge and routines in an Orbit workspace.

## Adopting a canon

- [Adopt, fetch and sync](reference/adopt.md): declaring adopted standards, mirroring a canon and vendoring pinned copies.
- [Status](reference/status.md): auditing adopter pins, integrity and inbox counts offline.
- [Format](format.md): how a canon and an adopter's vendored copy lay out their files, rules, checks, lock and baselines.

## Checking a repository

- [Check](reference/check.md): running the vendored check script, integrity checks, baselines and pin distance.
- [Resolve](reference/resolve.md): finding which adopted standards, subgroups and rules bind a set of paths, tags or citations.

## Writing rules

- [Init](reference/start.md): starting a new canon.
- [Lint](reference/lint.md): checking a canon's structure, adopter declarations, generated indexes and baselines.
- [Amend](reference/amend.md): adding, changing, merging, retiring and renumbering rules, and regenerating format 2 indexes.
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
- [Documentation index](INDEX.md): generated list, with one-line summaries, of the Markdown documents at the repository root and under `docs/`, except itself, the vendored standards, the root `README.md`, the agent instruction files and the individual documents in feature folders (`docs/design/<folder>/` where the folder name starts with neither `_` nor `.`), which are represented by the single feature-board entry; archived and template design pages are included.
