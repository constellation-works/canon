---
type: guide
summary: Command reference for canon init, starting a new canon.
reader: "Someone starting a canon"
question: "How do I start a new canon?"
created_date: 2026-12-10
updated_date: 2026-12-31
---

# Init

Run `canon init` to start a new, empty canon.

A canon is a git repository that keeps versioned engineering rules, grouped into standards.
Format 1 is the first version of the layout `canon` reads; [format.md](../format.md) gives it
file by file.

## Contents

- [Init](#init): start a new canon.
- [The audit log](#the-audit-log): the two lines `init` writes.

## Init

```sh
canon init my-rules my-canon
canon init my-rules rules-canon --path standards
```

`init <NAME> [DIR]` starts a canon named NAME in DIR. DIR defaults to `.`, and `init` creates
it when it is missing. It writes these files and nothing else:

| File | What it holds |
|---|---|
| `canon.toml` | A `[canon]` table with `format = 1`, the name, and `path`, the standards directory |
| `<path>/_template/` | The five files a new standard starts from: `STD-nn.md`, `why.md`, `checks.md`, `exemplars.md` and `CHANGELOG.md` |

`path` is `docs/standards` unless you pass `--path`.

A new canon has no standards, and `canon lint` passes on it. To add the first standard, use
[`canon amend`](amend.md#amend) with `op: create`.

### Names and paths `init` accepts

A name or path the format does not accept is refused as `config_invalid`, and nothing is
written.

- **The name** is 1 to 64 lowercase letters, digits and single hyphens.
- **The path** is relative and names a directory beneath DIR. It is not empty, and it holds no
  control character, no `"` and no `\`.
- **Each segment of the path** is not empty, and is not `.`, `..` or `.git`, in any case.

### How `init` writes

`init` checks the name, the path and every target before it writes any file. It stages the
template in a temporary directory and renames it into place. Then it publishes `canon.toml`,
last, without replacing anything that is there: a declaration another writer placed after
the check is kept byte-for-byte and `init` reports `canon_exists`.

If a write fails, `init` removes only unchanged files it created. It prunes the staging
or template directory, the standards directories and DIR only where it created them and they
are still empty. Added files, edited files and replacement entries are kept. Off Unix,
an entry replaced by an identical one may be removed on rollback. Any parents
created above DIR are also kept. If cleanup cannot verify or remove an entry, that entry
may remain. The identity check and removal are separate filesystem operations. Avoid
concurrent writes during cleanup and check any remaining entries before retrying.

### Why `init` refuses

An existing target found during the initial check is kept. A collision during publication
also keeps the existing entry and triggers the cleanup described above.

| Code | Cause |
|---|---|
| `canon_exists` | A target such as `canon.toml` or `_template/` already exists when `init` checks or publishes it |
| `config_invalid` | The name or the path is not one the format accepts ([above](#names-and-paths-init-accepts)) |
| `path_not_directory` | DIR is a file |
| `path_link` | DIR, the template directory or a directory on the way to a target is a link, a dangling link included |
| `audit_start_failed` | The `started` audit line could not be written ([below](#the-audit-log)) |

## The audit log

Each `init` writes two lines to `audit.jsonl` in the data directory
([Settings](settings.md#audit-log)). A `started` line comes before the command runs and an
`outcome` line after it finishes. The two lines share one id.

| The line that cannot be written | What happens |
|---|---|
| `started` | The command runs nothing and fails with `audit_start_failed` |
| `outcome` | The command has already run, and succeeds or fails on its own. It then prints a warning on stderr, after its output |
