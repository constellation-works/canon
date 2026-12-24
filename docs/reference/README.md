---
type: guide
summary: Subject index of canon's command reference pages, with shared command-line output and error behaviour.
created_date: 2026-12-10
updated_date: 2026-12-24
---

# Command reference

For day-to-day use start with the [guide](../usage.md), or browse all documentation from the [start page](../README.md).

## Setting canon up

- [Install](install.md): release binaries, building from source and `canon --version`.
- [Plugins](plugins.md): `canon setup` for Claude Code, Codex and Antigravity, and the Orbit plugin.
- [MCP server](mcp.md): `canon mcp`, tool annotations and the tools table.
- [Settings](settings.md): environment variables, the data directory, the audit log and troubleshooting.

## Adopting a canon

- [Adopt, fetch and sync](adopt.md): `canon adopt`, `canon fetch` and `canon sync`.
- [Status](status.md): `canon status`, adopter pins, integrity and unpublished pin audits.

## Checking a repository

- [Check](check.md): `canon check` (including `--by-rule`) and `canon baseline`, integrity checks, writing and ratcheting the baseline, findings per rule and pin distance.
- [Resolve](resolve.md): `canon resolve`, rule bindings, citations and renumbering history.
- [Certification ledger](ledger.md): `canon certify` and `canon due`.

## Writing rules

- [Init](start.md): `canon init`.
- [Lint](lint.md): `canon lint` for canons, adopter declarations, indexes, baselines and foresight answers.
- [Amend](amend.md): `canon amend` (format 1 and format 2), including repairing a stale `INDEX.md`.
- [Upkeep, health and foresight](upkeep.md): `canon upkeep`, `canon health` and `canon foresight`.
- [Inbox](inbox.md): `canon gap`, `canon inbox`, importing from Scribe and the command backend protocol.

## Command-line behaviour

Run `canon --help` for command groups and global flags, or add `--help`
after a command for its arguments and examples.

```sh
canon init my-rules team-canon
canon lint team-canon --json
```

The command line's behaviour is the cw-kit's (`cw-cli`), shared by every
constellation CLI. A command that prints a table displays it on a terminal
and tab-separated lines in a pipe. Commands whose human view is text write
that text on a terminal and in a pipe alike, with no table or tab-separated
rows: `check` without `--by-rule`, `sync --dry-run`, `resolve`, `due`,
`health`, `upkeep`, `gap`, and the `inbox` commands that print one item.
`completions` prints a shell script, and `mcp` speaks the MCP protocol. The
[output formats](../usage.md#looking-for-yourself) list in the guide says
which view each command has. Every command writes only its result to stdout;
notices, warnings and errors go to stderr. A failure is an `error:` line,
followed by a `hint:` line when there is a known fix. With `--json`, a
result is one JSON document on one line of stdout, and a failure is one
object on stderr: `{"error": ..., "code": ..., "hint": ...}`, with `hint`
`null` when there is none. An ESC or other terminal control character in
stored text, DEL and the C1 controls (U+0080 to U+009F) included, is shown
as an escape (`\u{1b}`; `\u001b` in JSON and MCP output), never sent to the
terminal raw. So are the line and paragraph separators (U+2028, U+2029) and
the characters that change the direction of text.
