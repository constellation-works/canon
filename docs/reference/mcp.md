---
type: guide
summary: Command reference for canon mcp, serving canon commands as Model Context Protocol tools with their access annotations.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# MCP server

`canon mcp` serves every command as a Model Context Protocol tool on
stdin and stdout, for an agent's MCP client, until the client closes its
input:

```sh
canon --root <DIR> mcp
```

Each tool is named after its command, with `_` between the words
(`lint`), takes the command's arguments as JSON fields, and returns what
the command prints with `--json`. When a successful call has a warning (an
outcome line that could not be written to the audit log), the tool result
carries it in a `warnings` field. A mutating command whose started line cannot be written to the audit
log runs nothing and fails with `audit_start_failed`. A failure is a
tool error carrying the same `code` the command line reports. A change made
through a tool is audited with the surface `mcp` and the client's name as
the actor.

Each tool is annotated as reading (`readOnlyHint: true`) or as one that
may write; a tool that runs a program, as `check` runs the vendored
`check.sh` and `inbox_import` runs scribe, counts as one that may write.
The `status` tool writes files only when its `report` argument is supplied.
The tools, in the order `tools/list` gives them:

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
| `due` | `canon due` | reads |
| `gap` | `canon gap` | writes |
| `inbox_list` | `canon inbox list` | reads |
| `inbox_show` | `canon inbox show` | reads |
| `inbox_draft` | `canon inbox draft` | writes |
| `inbox_import` | `canon inbox import` | writes |
| `inbox_resolve` | `canon inbox resolve` | writes |
<!-- end tools -->

A tool's parameters are its command's arguments, with three exceptions: a
tool reads no file of the client's, so `amend` and `inbox_draft` take the
change itself as `change` where the command line takes `--input FILE`;
`inbox_import` uses the server's local scribe program and store. Its parameters
exclude the CLI's `--scribe-source`, `--scribe-program` and `--scribe-root`.
`canon mcp` starts the server.
