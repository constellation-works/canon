---
type: guide
reader: Developers and operators connecting an MCP client to canon.
question: How do you run canon as an MCP server, which tools does it expose, and how do they differ from the CLI?
summary: Command reference for canon mcp, serving canon commands as Model Context Protocol tools with their access annotations.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# MCP server

Run `canon mcp` to serve every `canon` command except `setup` (and `mcp` itself) as a Model Context Protocol tool over stdin and stdout until the client closes its input; this page lists each tool's access annotation and the three parameters that differ from the CLI.

```sh
canon --root <DIR> mcp
```

Run `canon mcp` without `--root` to use the default data directory (`CANON_ROOT`, else `$HOME/.canon`). Point your MCP client at that command.

## Tools and access annotations

Each tool is named after its command, with `_` between words (for example `lint` or `inbox_list`).

Each tool carries `readOnlyHint: true` (`reads`) or `readOnlyHint: false` (`writes`). A tool that runs an external program counts as `writes`: `check` and `audit` run vendored `check.sh` and `inbox_import` runs `scribe`.

The `status` tool writes files only when its `report` argument is supplied, so it is annotated as `writes`.

The tools, in the order `tools/list` returns them:

<!-- tools: checked against tools/list -->
| Tool | Command | Access |
|---|---|---|
| `init` | `canon init` | writes |
| `lint` | `canon lint` | reads |
| `migrate` | `canon migrate` | writes |
| `status` | `canon status` | writes |
| `upkeep` | `canon upkeep` | reads |
| `upkeep_keep` | `canon upkeep keep` | writes |
| `upkeep_close` | `canon upkeep close` | writes |
| `health` | `canon health` | reads |
| `adopt` | `canon adopt` | writes |
| `amend` | `canon amend` | writes |
| `reindex` | `canon reindex` | writes |
| `fetch` | `canon fetch` | writes |
| `sync` | `canon sync` | writes |
| `foresight` | `canon foresight` | reads |
| `check` | `canon check` | writes |
| `resolve` | `canon resolve` | reads |
| `certify` | `canon certify` | writes |
| `audit` | `canon audit` | writes |
| `baseline` | `canon baseline` | writes |
| `due` | `canon due` | reads |
| `gap` | `canon gap` | writes |
| `inbox_list` | `canon inbox list` | reads |
| `inbox_show` | `canon inbox show` | reads |
| `inbox_draft` | `canon inbox draft` | writes |
| `inbox_import` | `canon inbox import` | writes |
| `inbox_resolve` | `canon inbox resolve` | writes |
<!-- end tools -->

## Parameters and responses

Each tool accepts its command's arguments as JSON fields and returns the same JSON object that `--json` prints. Three tools differ from the CLI so a client cannot point the server at arbitrary local files or programs:

| Tool | Difference from CLI |
|---|---|
| `amend` | Takes the change inline as `change` instead of `--input FILE`. |
| `inbox_draft` | Takes the change inline as `change` instead of `--input FILE`. |
| `inbox_import` | Uses the server's local `scribe` program and store; omits `--scribe-source`, `--scribe-program`, and `--scribe-root`. |

## Errors, warnings and auditing

The `writes` annotation says a tool may change state, including through external scripts the client cannot see. It does not decide whether Canon appends an audit record: each command decides that itself ([Audit log](settings.md#audit-log)). A `writes` tool appends an audit record, a `started` line before it runs and an `outcome` line after it finishes, with `surface` set to `mcp` and the client's name as `self_reported_actor`, except `check`, `audit`, and `status` without `report`:

- **`check` and `audit`** run vendored `check.sh` scripts, so both are annotated `writes`. Canon writes nothing for either and appends no audit line.
- **`status`** is annotated `writes` because its `report` argument writes files. Without `report` it appends no audit line; with `report` it is audited as `status`.

A `reads` tool appends nothing. The two audit failures below apply only to audited calls:

- **Audit start failure:** if an audited call's `started` line cannot be written to `audit.jsonl`, the tool runs nothing and fails with `audit_start_failed`. `check`, `audit`, and `status` without `report` never write that line, so they cannot fail this way.
- **Audit outcome warning:** if an audited call succeeds but its `outcome` line cannot be written, the tool result includes the warning in a `warnings` array.
- **Tool errors:** a failed call returns an MCP tool error carrying the same `code` the CLI reports, along with `message`, `kind`, and `retryable` (`true` only for `busy` errors).
