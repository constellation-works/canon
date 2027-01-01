---
type: guide
summary: Command reference for canon init, starting a new canon.
reader: "Someone starting a canon"
question: "How do I start a new canon?"
created_date: 2026-12-10
updated_date: 2027-01-01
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

A new canon has no standards, and `canon lint` passes on it. `canon amend` requires a git
checkout with a commit at `HEAD`, so initialize and commit the new canon before adding the
first standard with [`canon amend`](amend.md#amend) (`op: create`):

```sh
cd my-canon
git init && git add . && git commit -m "chore: init canon"
```

### Names and paths `init` accepts

A name or path the format does not accept is refused as `config_invalid`, and nothing is
written.

- **The name** is 1 to 64 lowercase letters, digits and single hyphens.
- **The path** is relative and names a directory beneath DIR. It is not empty, and it holds no
  control character, no `"` and no `\`.
- **Each segment of the path** is not empty, and is not `.`, `..` or `.git`, in any case.

### How `init` writes

`init` checks the name, the path and every target before it writes any file. It stages the
template in a new temporary directory beneath the standards directory and renames it into
place. Staging creates `.canon-init-<process id>.tmp` exclusively, before any template file is
written into it. A file or directory that is not a link already at that name makes `init`
report `canon_exists` and keeps what is there. A symbolic link at that name, dangling or not,
makes `init` report `path_link`: `init` does not follow it, and the link and what it points at
are left as they were.

On Unix, `init` claims `_template/` by creating it empty and exclusively, then renames the
staged template over that empty directory. Whatever another writer placed there first, an empty
directory included, makes `init` report `canon_exists` and is kept, and so is anything added to
the claimed directory before the rename. One case is not protected: a writer that removes the
claimed directory and creates its own empty one in its place before the rename can lose it. A
crash between the claim and the rename leaves an empty `_template/` and the staging directory
behind, without `canon.toml`; remove both before you retry. Off Unix, `init` checks that the
name is free and then renames, and no test covers a collision between the two.

Then it publishes `canon.toml`, last, without replacing anything that is
there: a declaration another writer placed after the check is kept byte-for-byte and `init`
reports `canon_exists`.

If a write fails, `init` undoes what it created, after either rename as well as before.
It removes only unchanged files it created. It prunes the staging or template directory, the
standards directories and DIR only where it created them and they are still empty. Any parents
created above DIR are kept.

What you do next depends on what the undo left behind:

| After the undo | What `init` reports | Before you retry |
|---|---|---|
| Nothing is in the way | The failure that stopped the write, under its own code | Fix that cause |
| The template directory holds entries another writer added, changed or replaced, or `canon.toml` was edited or replaced after it was linked | The same failure and code, with the paths to review | Move or remove what the message names |
| An entry could not be checked, removed or synced | `rollback_failed` (exit 1), with the first failure, each rollback failure and any paths to review | Look at each path, and move or remove what `init` left there |

Added files, edited files and replacement entries are kept. Off Unix, an entry replaced by an
identical one may be removed. The identity check and the removal are separate filesystem
operations, so avoid concurrent writes during the undo.

### Why `init` refuses

An existing target found during the initial check is kept. A collision during publication
also keeps the existing entry, within the limits [above](#how-init-writes), and triggers the
undo described there.

| Code | Cause |
|---|---|
| `canon_exists` | A target such as `canon.toml` or `_template/` already exists when `init` checks or publishes it, or the staging directory's name holds a file or directory that is not a link |
| `config_invalid` | The name or the path is not one the format accepts ([above](#names-and-paths-init-accepts)) |
| `path_not_directory` | DIR is a file |
| `path_link` | DIR, the template directory or a directory on the way to a target is a link, a dangling link included, or the staging directory's name is a link, a dangling link included |
| `rollback_failed` | A write failed, and `init` could not check, remove or sync everything it had created ([above](#how-init-writes)) |
| `audit_start_failed` | The `started` audit line could not be written ([below](#the-audit-log)) |

## The audit log

Each `init` writes two lines to `audit.jsonl` in the data directory
([Settings](settings.md#audit-log)). A `started` line comes before the command runs and an
`outcome` line after it finishes. The two lines share one id.

| The line that cannot be written | What happens |
|---|---|
| `started` | The command runs nothing and fails with `audit_start_failed` |
| `outcome` | The command has already run, and succeeds or fails on its own. It then prints a warning on stderr, after its output |
