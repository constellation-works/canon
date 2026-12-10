---
type: guide
summary: Reference for canon environment variables, the data directory, the audit log format and troubleshooting.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Settings

## Configuration

Every variable the CLI reads, generated from their declarations (the
kit's, then the CLI's own); `make goldens UPDATE=1` rewrites it:

<!-- generated: environment table -->
| Variable | Meaning | Default | Flag |
|---|---|---|---|
| `CANON_ROOT` | The data directory. | `$HOME/.<app>` | `--root` |
| `CANON_FORMAT` | The output format. | — | — |
| `CANON_LOG` | The log filter. | — | — |
| `NO_COLOR` | Any non-empty value turns color off. | — | — |
| `CLICOLOR_FORCE` | Any non-empty value turns color on for a terminal, even a `dumb` one; `NO_COLOR` still wins. | — | — |
| `TERM` | The terminal type, such as `dumb`. | — | — |
| `COLUMNS` | The width in columns that a table must fit, when it is a positive number. | — | — |
| `HOME` | The home directory; the default data directory is under it. | — | — |
| `USER` | The user the environment claims, recorded as the self-reported actor; a claim, not an identity. | — | — |
| `USERNAME` | The claimed user when the one above is unset, empty or not UTF-8, on every platform. | — | — |
| `CLAUDE_CONFIG_DIR` | Claude Code's configuration directory, where `setup` installs the skill. | `$HOME/.claude` | — |
| `CODEX_HOME` | Codex's home; `setup` installs for Codex when it exists. | `$HOME/.codex` | — |
<!-- end generated -->

Unset, the output format is `auto` (`--format auto|table|json`, `--json`),
logging is at `warn` (try `debug`), color is on for a terminal, tables fit
the terminal's width (`COLUMNS`, else the size the terminal reports), and
the audit log records no actor. A `CANON_LOG` that does not parse is
reported once as a warning and logging stays at `warn`.

The environment is read once at start. An empty variable counts as unset
(`CANON_LOG=` logs at `warn`).

The data directory holds the audit log, `audit.jsonl`; a mutating command
appends a `started` line before it runs and an `outcome` line after it
finishes. `.audit.lock` is its lock file. Every file is `0600` and the
directory `0700` on Unix. Reading commands (`lint`, `status` without `--report`, `inbox list`
and `inbox show`, and their MCP tools) create and change no file there
(STD-01 R31). The directory's built-in SQLite inbox store, `store.db`, with
its `-wal` and `-shm`, holds the [inbox](inbox.md). The operator's own
`config.toml` is never written by canon and can name a
[command backend](inbox.md#a-command-backend) for the inbox instead.

## Audit log

`audit.jsonl` holds two JSON lines per command that changes a record, with
one `id`: a `started` line written before the command runs and an `outcome`
line after (`phase`). A line records when (`at`), the surface (`cli` or
`mcp`), the actor the environment claims (`self_reported_actor`: `USER`,
else `USERNAME`, on the command line; the client's name through a tool;
written as `<invalid>` when it is not a plain identifier), the effective
user id (`euid`), the command, and on the outcome line its `status`, the
record it acted on (`target`), the error `code` on failure and
`duration_ms`. It never holds an argument value or an error message. Lines
are written in `format` 6, the cw-kit's audit format; lines an earlier build
wrote in an earlier format stay readable.

If the started line cannot be written, the command runs nothing and fails
with `audit_start_failed`. If the outcome line cannot be written, the
command has already run: it succeeds or fails on its own and prints
`warning: the audit line for `<command>` was not written: <reason>` on
stderr after its output.

## Troubleshooting

Exit status is 0 on success, 1 when a command fails and 2 on a usage error;
the kit maps each kind of failure to its code.
The data directory is `--root <DIR>`, else `CANON_ROOT`, else
`$HOME/.canon`. If the CLI refuses a file's permissions, follow the remedy
in the error. The CLI creates its own directories and files with owner-only
modes on Unix.
