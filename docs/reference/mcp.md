---
type: guide
reader: Developers and operators connecting an MCP client to canon.
question: How do you run canon as an MCP server, which tools does it expose, and how do they differ from the CLI?
summary: Command reference for canon mcp, serving canon commands as Model Context Protocol tools with their access annotations.
created_date: 2026-12-10
updated_date: 2027-01-01
---

# MCP server

Run `canon mcp` to serve every `canon` command except `setup` and `completions` (and `mcp` itself) as a Model Context Protocol tool over stdin and stdout until the client closes its input; this page lists each tool's access annotation and the three parameters that differ from the CLI. `completions` is CLI-only: it prints a script for your shell, which no MCP client runs ([Shell completions](install.md#shell-completions)).

```sh
canon --root <DIR> mcp
```

Run `canon mcp` without `--root` to use the default data directory (`CANON_ROOT`, else `$HOME/.canon`). Point your MCP client at that command.

## Tools and access annotations

Each tool is named after its command, with `_` between words (for example `lint` or `inbox_list`).

Each tool carries `readOnlyHint: true` (`reads`) or `readOnlyHint: false` (`writes`). The hint says whether the tool may change something, not whether it starts a program:

- `check` and `inbox_import` are `writes`. `check` runs the vendored `check.sh`, whose effects `canon` does not control, and `inbox_import` files items and runs `scribe`.
- `inbox_list` and `inbox_show` are `reads`, yet they run the [command backend](inbox.md#a-command-backend) when one is configured, to read the items.

The `status` tool only reads data, so it is annotated as `reads`.

The tools, in the order `tools/list` returns them:

<!-- tools: checked against tools/list -->
| Tool | Command | Access |
|---|---|---|
| `init` | `canon init` | writes |
| `lint` | `canon lint` | reads |
| `status` | `canon status` | reads |
| `adopt` | `canon adopt` | writes |
| `amend` | `canon amend` | writes |
| `fetch` | `canon fetch` | writes |
| `sync` | `canon sync` | writes |
| `check` | `canon check` | writes |
| `resolve` | `canon resolve` | reads |
| `baseline` | `canon baseline` | writes |
| `gap` | `canon gap` | writes |
| `inbox_list` | `canon inbox list` | reads |
| `inbox_show` | `canon inbox show` | reads |
| `inbox_draft` | `canon inbox draft` | writes |
| `inbox_import` | `canon inbox import` | writes |
| `inbox_resolve` | `canon inbox resolve` | writes |
<!-- end tools -->

## Parameters and responses

Each tool accepts its command's arguments as JSON fields and returns the same JSON object that `--json` prints. Repeatable CLI flags take JSON arrays under their plural field name (for example, `status` accepts `adopters` for `--adopter` and `closed_tasks` for `--closed-task`), except `check`, which takes the singular `standard` (not `standards`) for its repeatable `--standard` flag. For a call without arguments, leave `arguments` out or send `{}`: `null` is refused with the protocol error `-32602`, and no tool runs. Three tools differ from the CLI so a client cannot point the server at arbitrary local files or programs:

| Tool | Difference from CLI |
|---|---|
| `amend` | Takes the change inline as `change` instead of `--input FILE`. |
| `inbox_draft` | Takes the change inline as `change` instead of `--input FILE`. |
| `inbox_import` | Uses the server's local `scribe` program and store; omits `--scribe-source`, `--scribe-program`, and `--scribe-root`. |

## Errors, warnings and auditing

The `writes` annotation says a tool may change state, including through external scripts the client cannot see. It does not decide whether Canon appends an audit record: each command decides that itself ([Audit log](settings.md#audit-log)). A `writes` tool appends an audit record, a `started` line before it runs and an `outcome` line after it finishes, with `surface` set to `mcp` and the client's name as `self_reported_actor`, except for the calls listed below:

- **`check`** runs vendored `check.sh` scripts, so it is annotated `writes`. Canon writes nothing for it and appends no audit line.
- **`sync` with `dry_run: true`** is a `writes` call that previews a sync. It writes nothing in the repository (it may add objects to the mirror or `--canon` clone), runs no script of the canon, and appends no audit line, so it never fails with `audit_start_failed` ([Previewing a sync](adopt.md#previewing-a-sync)).
- **`adopt` with `list: true`** is a `writes` call that lists the standards a canon offers. It takes no lock, works when the data directory is read-only, and appends no audit line, so it never fails with `audit_start_failed` ([Adopt locking and concurrent edits](adopt.md#adopt-locking-and-concurrent-edits)).
- **`status`** is a read-only tool and appends no audit line.

A `reads` tool appends nothing. The two audit failures below apply only to audited calls:

- **Audit start failure:** if an audited call's `started` line cannot be written to `audit.jsonl`, the tool runs nothing and fails with `audit_start_failed`. `check`, `sync` with `dry_run`, `adopt` with `list`, and every `reads` tool never write that line, so they cannot fail this way.
- **Audit outcome warning:** if an audited call succeeds but its `outcome` line cannot be written, the tool result includes the warning string in an `audit_warnings` array, leaving any payload `warnings` field (such as `amend`'s typed warning objects) untouched. Command and payload warnings are logged only, preserving `--json` payload parity.
- **Tool errors:** a failed call returns an MCP tool error carrying the same `code` the CLI reports, along with `message`, `kind`, and `retryable` (`true` only for `busy` errors). The exception is a failure the payload itself reports, after which the CLI exits non-zero: the tool returns the payload alone, as a result. For an [`inbox_import` that stopped part-way](inbox.md#a-failed-store-or-backend), read `stopped`; its audit outcome line still records the failure.
