---
type: guide
summary: "How to run canon: its commands, output modes, data directory, environment variables and exit status."
created_date: 2026-11-22
updated_date: 2026-11-29
---

# Using canon

Run `canon --help` for command groups and global flags, or add `--help`
after a command for its arguments and examples.

```sh
canon status
canon status --json
```

`status` shows the data directory and the store's format (`-` in a pipe and
`null` with `--json` until a command has created the database). It reads
only: it creates no file and changes no file or record. When the database
exists but its `store.db-wal` or `store.db-shm` is missing, it fails with
`store_wal_unavailable` (see [Configuration](#configuration)).

The command line's behaviour is the cw-kit's (`cw-cli`), shared by every
constellation CLI. A command displays a table on a terminal and
tab-separated lines in a pipe, and writes only its result to stdout;
notices, warnings and errors go to stderr. A failure is an `error:` line,
followed by a `hint:` line when there is a known fix. With `--json`, a
result is one JSON document on one line of stdout, and a failure is one
object on stderr: `{"error": ..., "code": ..., "hint": ...}`, with `hint`
`null` when there is none. An ESC or other terminal control character in
stored text, DEL and the C1 controls (U+0080 to U+009F) included, is shown
as an escape (`\u{1b}`; `\u001b` in JSON and MCP output), never sent to the
terminal raw.

## Init

```sh
canon init my-rules my-canon
canon init my-rules rules-canon --path standards
```

`init <NAME> [DIR]` starts a canon: it writes `canon.toml` with `[canon]`
(format 1, the name, and `path`, default `docs/standards`) in DIR (default
`.`, created when missing), and `<path>/_template/` with the five files a new
standard starts from. It writes nothing else. It checks everything first and
writes nothing when `canon.toml`, the template or any of its files is already
there (`canon_exists`), or when the name or path is not one the format accepts
(`config_invalid`: a path must be relative, with no `.`, `..` or `.git`
segment and no control character), or when DIR is a file
(`path_not_directory`). A link as DIR, at the template directory, or on the way
to a target is refused (`path_link`), including a dangling link.
The template is staged and renamed into place before `canon.toml` is written,
and a failure on the way removes everything that run created, so `init` can
simply be run again. Each `init` appends one line to `audit.jsonl` in the data
directory. A started canon has no standards, and `canon lint` passes on it.

## Lint

```sh
canon lint
canon lint ../my-canon
canon lint --rev HEAD
canon lint --json | jq '.problems[] | select(.severity == "error")'
```

`lint` checks that a canon follows format 1 ([format.md](format.md)): it reads
`canon.toml` in the directory given (default `.`) and the standards under its
`path`, and prints one row per problem: the standard, `error` or `warning`, a
stable code (format.md §8) and one line. A clean canon prints nothing on
stdout and a notice on stderr. Any error makes it exit 1 after the rows, with
`lint_failed`; a warning does not. `--rev <REV>` reads the canon at that
commit from git objects instead of the working tree, so the directory must be
a repository's root; a revision that names no commit fails with `rev_unknown`
and a hint to pass one that exists or to commit first. With `--json`, the result is
`{"dir", "commit", "ok", "error_count", "warning_count", "standards", "problems"}`.
A directory with no `canon.toml` fails with `canon_not_found`; a well-formed
`path` that names no directory beneath it is a `layout_missing` row, while an
unsafe `path` (a `.`, `..` or `.git` segment, an absolute path, empty, or a
control character) is a `config_invalid` row. A `canon.toml` that is not UTF-8 is a
`config_invalid` row and its standards are not read; a `.md` file or `rules.toml` that is not
UTF-8 is a `utf8_invalid` row. `lint` reads only.
As an MCP tool, `lint` reads the directory it is given, relative to the
server's working directory, with the access of the user running it.

## Migrate

```sh
canon migrate my-rules legacy-canon
```

`migrate <NAME> [DIR]` turns a canon in the layout that predates format 1
into a format 1 canon, once: it writes `canon.toml` with `[canon]` in DIR
(default `.`), and one `rules.toml` in each `STD-nn-<slug>/` under `--path`
(default `docs/standards`). It reads each rule's facts from the prose
([design](design/canon/2_design.md) §14, step 1):

- `state` and `cluster` from the rule bullet;
- `check` from the rule's `checks.md` row: a cell that is `review-only`, or
  starts with it, is `review`; one that names a gate and also says
  review-only is `local` with `partial`; any other is `local`;
- `origin` and `refs` from the rule's `why.md` entry: a scribe
  `standard-N` reference is `direction`, any other record (an id such as
  `PREFIX-N` or `F2026-09-203`, a pull request as `repo#N`, `owner/repo#N`
  or `#N`, or `commit <hex>`) `incident`, none `unrecorded`;
- `added` and `changed` from the `CHANGELOG.md` version entries that name
  the rule. The earliest added it when it is the first version or its clause
  says it adds the rule ("adds R4", "R4 added", "new rule"); otherwise `added` is `"unknown"`. A rule named after
  another standard's id, as in `STD-02 R5`, is that standard's.

It builds everything in memory and lints the result first. When the
migrated canon would not pass `canon lint`, it prints the lint's rows,
writes nothing and exits 1 with `migrate_unclean`, which the audit line
records. It refuses, writing
nothing, when `canon.toml` or any `rules.toml` is already there
(`canon_exists`), when `--path` holds no standard (`standards_missing`), or
when the name or path is not one the format accepts (`config_invalid`). The
indexes are written first and `canon.toml` last, each created new so a file
that appears meanwhile is refused, never replaced; a failure on the way
removes what that run wrote, and any rollback failures are reported with the
write failure. Each `migrate` appends one line to
`audit.jsonl` in the data directory. Review the result as one editorial
change per standard, with no version bump.

## Notes

Run `canon note --help` for the verbs.

```sh
canon note add "Call the plumber" --tag home
canon note list --tag home
canon note list --json | jq '.notes[].title'
canon note show <id>
```

Use an ID from `note list` with `note show`. By default, `note list` returns
at most 20 notes without bodies; pass `--limit <N>`, `--all`, or
`--include-body` for more. With `--json`, a list is
`{"notes": [...], "total": N, "truncated": false, "warnings": [...]}` and
one note is an object. In a pipe, `note show` and `note add` print the list's
tab-separated line for that note, with its body as the last column. Each
`note add` appends one event to `audit.jsonl` with the note ID and outcome.

## MCP server

`canon mcp` serves every command as a Model Context Protocol tool on
stdin and stdout, for an agent's MCP client, until the client closes its
input:

```sh
canon --root <DIR> mcp
```

Each tool is named after its command, with `_` between the words
(`status`), takes the command's arguments as JSON fields, and returns what
the command prints with `--json`. When a successful call has warnings (an
outcome line that could not be written to the audit log, or unreadable store
records skipped on a read), the tool result carries them in a `warnings`
field. A mutating command whose started line cannot be written to the audit
log runs nothing and fails with `audit_start_failed`. A failure is a
tool error carrying the same `code` the command line reports. A change made
through a tool is audited with the surface `mcp` and the client's name as
the actor.
The note tools are `note_add`, `note_list` and `note_show`.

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
<!-- end generated -->

Unset, the output format is `auto` (`--format auto|table|json`, `--json`),
logging is at `warn` (try `debug`), color is on for a terminal, tables fit
the terminal's width (`COLUMNS`, else the size the terminal reports), and
the audit log records no actor. A `CANON_LOG` that does not parse is
reported once as a warning and logging stays at `warn`.

The environment is read once at start. An empty variable counts as unset
(`CANON_LOG=` logs at `warn`).

Records live in a SQLite database, `store.db`, under the data directory,
with SQLite's `store.db-wal` and `store.db-shm` beside it. A mutating
command appends one line with the record ID and outcome to the audit log,
`audit.jsonl`; `.audit.lock` is its lock file. Every file is `0600` and the
directory `0700` on Unix. Reading commands (`status`, and the example's
list and show, and their MCP tools) create, rebuild and change no file
(STD-01 R31): not the audit log, not `store.db-wal` or `store.db-shm`, and
not their contents or modification times, in a directory you can write and
in one you cannot. A write keeps `store.db-wal` and `store.db-shm` after it
ends, so a store this CLI wrote is readable. When the database exists but
either file is missing (a copy of `store.db` alone, or a tool that removed
them), a read is refused with `store_wal_unavailable` and the hint that the
next write creates them, because a writer may exist and the main file alone
may lack committed records; it does not read around them and does not create
them. Run a command that writes, with the same `--root`, and read again.
`canon note add <title>` is that command here.
Within one process (`canon mcp`), a read ends before a later write
begins, so a write after reads succeeds.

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
If a file cannot be found, check the resolved data directory (`canon
status`) and use `--root <DIR>` to select a different one. If the CLI
refuses a file's permissions, follow the remedy in the error. The store
creates its own directories and files with owner-only modes on Unix. A read
that fails with `store_wal_unavailable` found `store.db` without its
`store.db-wal` or `store.db-shm`; a write creates them.
