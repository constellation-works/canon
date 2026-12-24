---
type: guide
reader: Operators and developers configuring canon or reading its audit log.
question: Which environment variables does canon read, what lives in its data directory, and how do the audit log and exit statuses work?
summary: Reference for canon environment variables, the data directory, the audit log format and troubleshooting.
created_date: 2026-12-10
updated_date: 2026-12-24
---

# Settings

This page lists every environment variable `canon` reads, the files in its data directory, the `audit.jsonl` record format, and common exit statuses.

## Configuration

Set `--root <DIR>`, `CANON_ROOT`, or `HOME` to control where `canon` keeps its data, and set `--format` or `CANON_FORMAT` to control output.

`canon` reads the process environment once at start. An empty variable counts as unset, so `CANON_LOG=` logs at `warn`.

Every variable the CLI reads, generated from their declarations (the kit's, then the CLI's own); `make goldens UPDATE=1` rewrites this table:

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

### Defaults when unset

| Setting | Default when unset | Notes |
|---|---|---|
| Data directory | `$HOME/.canon` | Precedence: `--root <DIR>`, else `CANON_ROOT`, else `$HOME/.canon`. Missing all three fails with `no_data_dir`. |
| Output format | `auto` | Set with `--format auto\|table\|json`, `--json`, or `CANON_FORMAT`. Unrecognized `CANON_FORMAT` falls back to `auto`. |
| Log filter | `warn` | Try `CANON_LOG=debug`. A `CANON_LOG` that does not parse prints one warning on stderr and stays at `warn`. |
| Color | On for a terminal | Off on pipes, when `TERM=dumb`, or when `NO_COLOR` is non-empty. `CLICOLOR_FORCE` overrides `TERM=dumb` on a terminal only. |
| Table width | Terminal width | Uses positive `COLUMNS`, else the terminal's reported width. Off a terminal, tables are never truncated. |
| Audit actor | None (`null`) | Set from `USER`, else `USERNAME` on the CLI, or the client name over MCP. |

Passing `--json` together with a `--format` other than `json` is a usage error (exit 2).

### Data directory

`canon` creates its data directory with mode `0700` on Unix. The SQLite database, audit log, and lock files it creates use mode `0600`; `canons/` holds Git mirrors whose internal files use Git's modes. Reading commands create and change no file there, even when they fail.

| Path | Role |
|---|---|
| `audit.jsonl` | Append-only audit log of mutating commands (`started` and `outcome` lines). |
| `.audit.lock` | Advisory lock file serializing appends to `audit.jsonl`. |
| `store.db` | Built-in SQLite store for the [inbox](inbox.md) and `setup` receipts, with its `-wal` and `-shm` files. |
| `config.toml` | Operator-owned settings file; `canon` never writes it. Can configure an inbox [command backend](inbox.md#a-command-backend). |
| `canons/` | Git mirrors of canons, created by `canon fetch` or the first `canon adopt`. |
| `setup.lock` | Advisory lock file serializing `canon setup` runs. |

Reading commands (`lint`, `status`, `upkeep` without a subcommand, `health`, `foresight`, `check`, `check --by-rule`, `resolve`, `due`, `inbox list`, `inbox show`, and their MCP tools) touch nothing in the data directory (STD-01 R31). `adopt --list` is not one of them: it is audited and [may fetch the canon's mirror](adopt.md#which-canon-adopt-reads). This holds when they fail: a reading command whose [inbox command backend](inbox.md#backend-and-scribe-diagnostics) fails saves no diagnostic, takes no lock there, and works when the directory is read-only. When it shortens the backend's stderr, its error says the rest was not saved.

## Audit log

When both audit writes succeed, a mutating command appends two JSON lines to `audit.jsonl` paired by one `id`: a `started` line before it runs, and an `outcome` line after it finishes.

Lines are written in `format` 6, the cw-kit audit format. Lines written by earlier builds in older formats stay readable. An audit line never records an argument value or an error message.

| Field | Phase | Value |
|---|---|---|
| `format` | Both | Format version (`6`). |
| `phase` | Both | `started` or `outcome` (older logs may hold `standalone`). |
| `id` | Both | 32 lowercase hex digits pairing one command's `started` and `outcome` lines. |
| `at` | Both | RFC 3339 UTC timestamp when the command started. |
| `surface` | Both | `cli` or `mcp`. |
| `self_reported_actor` | Both | Claimed user (`USER`, else `USERNAME`) or MCP client name; `<invalid>` if not a plain identifier, or `null` when unset. |
| `euid` | Both | Host process effective user id on Unix, or `null` on Windows. |
| `command` | Both | Command name (such as `certify`, `gap`, or `inbox resolve`). |
| `status` | Both | `unknown` on `started`; `success` or `failure` on `outcome`. |
| `target` | Both | Record id acted on when known, else `null`. |
| `error_code` | Outcome | Stable error code when `status` is `failure`, else `null`. |
| `duration_ms` | Outcome | Wall time from start to finish in milliseconds, or `null` on `started`. |
| `instruction_session`, `instruction_message` | Both | Reserved kit fields (`null` in `canon`). |

A plain identifier for `self_reported_actor` is 1 to 64 bytes of ASCII letters, digits, `.`, `_`, `-`, `@`, `+`, `:`, and `/`.

### When an audit write fails

- **Before the command runs (`started` line):** the command runs nothing and fails with `audit_start_failed` (or `audit_id_failed` if a random id cannot be generated).
- **After the command runs (`outcome` line):** the command keeps its own success or failure and prints ``warning: the audit outcome for `<command>` was not written: <reason>`` on stderr after its output.

## Troubleshooting

### Exit statuses

| Status | Meaning |
|---|---|
| `0` | Command succeeded. |
| `1` | Command failed (refused, not found, busy, corrupt, incompatible, config, I/O, or internal failure). |
| `2` | Usage error (bad flags or arguments, or an adopter's `check.sh` could not run). |

The kit maps each failure kind to its exit code.

### Data directory and permissions

`canon` resolves the data directory from `--root <DIR>`, else `CANON_ROOT`, else `$HOME/.canon`. If none is set, it fails with `no_data_dir`.

On Unix, the data directory is created with mode `0700`, and the SQLite database, audit log, and lock files use mode `0600`. Store operations refuse their data directory or store-managed files they read or write if a path is a symbolic link, owned by another user, or open to group or other users.

If the CLI refuses a file's permissions, follow the remedy printed in the error message. If a strict read fails with `store_wal_unavailable` because `-wal` or `-shm` is missing beside `store.db`, run a writing command with the same `--root` to recreate them.
