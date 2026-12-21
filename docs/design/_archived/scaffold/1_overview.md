---
title: scaffold — Overview
id: DS-01
owner: claude
created_date: 2026-09-26
updated_date: 2026-12-21
last_validated: 2026-11-25
status: Deprecated
feature: scaffold
doc_role: overview
stage: shipped
next: —
type: design
summary: A small note-keeping CLI whose real job is to be the working example of the constellation CLI, Rust-architecture, process-safety, testing and security standards.
tags: [canon, cli, standards]
paths: ["crates/**"]
related_features: [canon]
---

# canon — Overview

**Archived:** canon removed the template's example domain (`note` and the store's `status`); canon's own design is [canon](../../0-canon/1_overview.md). The decisions on the kept store, audit and output layering still describe the code.

canon keeps short notes — a title, optional body, tags and a priority — in
the SQLite database `store.db` under a data directory, through `note add`,
`note list` and `note show`. The domain is deliberately trivial. What matters
is the shape around it: every rule of the constellation standards STD-01 (CLI surface),
STD-02 (Rust architecture and errors), STD-03 (concurrency and process
safety), STD-04 (testing and verification) and STD-05 (security boundaries)
that applies to a small CLI is demonstrated here in code, a test or a gate,
so a project created from this template starts compliant and its agents copy
compliant code. The rules it does not exercise are listed in
[the kit's decisions](../../kit/4_decisions.md#standard-rules-this-template-does-not-exercise).

## 1. Motivation

Agents imitate the code around them. A new repository that starts empty gets
whatever structure the first task happens to produce, and the standards
arrive later as review findings against code already written. Starting from a
working, standard-shaped example turns the standards into the path of least
resistance: the next command is a copy of `note list`, the next error a new
variant next to the existing ones, the next test a sibling of the ones already
there.

## 2. Core Concepts

- **Data directory** — where the store and the audit log live; resolved
  once by the kit from the environment `main` captured (`--root` >
  `CANON_ROOT` > `~/.canon`) and handed to the domain.
- **Chokepoint** — the kit's `cw_app::exec`: every command of every app runs
  through it, which starts the audit record of a mutating command and
  translates the app's error once; the surface renders, then settles.
- **Store** — the SQLite database `store.db` (with its `-wal` and `-shm`)
  in an owner-only data directory; read through one strict read-only connection (creating no file),
  written in one transaction, its schema an append-only list of steps.
- **Payload** — the typed record every output mode renders from; its JSON
  form is the machine contract.
- **Sink** — the kit's (`cw_cli::Sink`) path for CLI output to stdout and
  stderr, rendering as the one terminal decision (output mode, color, width)
  said.

## 3. At a Glance

| Concern | File |
|---------|------|
| Root command, global flags, parsing, root help groups | [crates/canon/src/cli.rs](../../../../crates/canon/src/cli.rs) |
| Environment capture (the one read of the process environment) | [crates/canon-core/src/environment.rs](../../../../crates/canon-core/src/environment.rs) |
| The one read of the arguments | [crates/canon/src/main.rs](../../../../crates/canon/src/main.rs) |
| The runtime: data directory, store, clock, audit log | [crates/canon-core/src/composition.rs](../../../../crates/canon-core/src/composition.rs) |
| Noun dispatch | [crates/canon/src/command/mod.rs](../../../../crates/canon/src/command/mod.rs) |
| `note` subcommands, flags, help, mapping to the app, empty-result notice | `crates/canon/src/command/note.rs` |
| One terminal decision, logging, dispatch | [crates/canon/src/lib.rs](../../../../crates/canon/src/lib.rs) |
| The MCP surface: one tool per command over the same handlers | [crates/canon/src/mcp/](../../../../crates/canon/src/mcp/) |
| Payloads, each command's view, error and usage reporting through the kit | [crates/canon/src/output/](../../../../crates/canon/src/output/) |
| The `note` app: `exec`, its `cw_app::App` impl, audited-command table, flows | `crates/canon-core/src/app/note/` |
| Next-id rule, list selection (filter, count, limit) | `crates/canon-core/src/app/note/rule.rs` |
| The chokepoint, `Env`, the audit log and its line format | `cw-app` in [constellation-works/satellites](https://github.com/constellation-works/satellites/tree/99619ff5476e2ac78d5519eb5ac7bba3ca2375c7/crates/cw-app) |
| Note record shapes, validation | [crates/canon-store/src/contract/](../../../../crates/canon-store/src/contract/) |
| The one error type and its classification | `cw-base` in [constellation-works/satellites](https://github.com/constellation-works/satellites/tree/99619ff5476e2ac78d5519eb5ac7bba3ca2375c7/crates/cw-base) |
| The store's codes for the kit's errors | [crates/canon-store/src/error.rs](../../../../crates/canon-store/src/error.rs) |
| Store facade: read, write transaction | [crates/canon-store/src/store.rs](../../../../crates/canon-store/src/store.rs) |
| The notes database: file, lock wait; schema steps per table in `schema/` | [crates/canon-store/src/driver/sqlite/](../../../../crates/canon-store/src/driver/sqlite/) |
| Repositories: the notes' SQL and row mapping | [crates/canon-store/src/repository/](../../../../crates/canon-store/src/repository/) |
| Private SQLite database: WAL, one write transaction, read-only reader, migrations | `cw-sqlite` in [constellation-works/satellites](https://github.com/constellation-works/satellites/tree/99619ff5476e2ac78d5519eb5ac7bba3ca2375c7/crates/cw-sqlite) |
| Append, lock, private state | `cw-fs` in [constellation-works/satellites](https://github.com/constellation-works/satellites/tree/99619ff5476e2ac78d5519eb5ac7bba3ca2375c7/crates/cw-fs) |
| Goldens of help and output | [crates/canon/tests/golden.rs](../../../../crates/canon/tests/golden.rs) |
