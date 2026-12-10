---
type: guide
summary: Command reference for canon init and canon migrate, starting a new canon or migrating a legacy standards directory to format 1.
reader: "Someone starting a canon, or turning an older standards directory into one"
question: "How do I start a new canon, or move an older standards directory to format 1?"
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Init and migrate

Run `canon init` to start a new, empty canon, or run `canon migrate` once to turn a standards
directory in the older layout into a format 1 canon.

A canon is a git repository that keeps versioned engineering rules, grouped into standards.
Format 1 is the first version of the layout `canon` reads; [format.md](../format.md) gives it
file by file.

## Contents

- [Init](#init): start a new canon.
- [Migrate](#migrate): give an older standards directory its format 1 files.
- [The audit log](#the-audit-log): the two lines each command writes.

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
template in a temporary directory and renames it into place. Then it writes `canon.toml`,
last.

If a write fails on the way, `init` removes everything that run created, DIR included when it
created DIR. So you can simply run `init` again.

### Why `init` refuses

In each case below, `init` writes nothing.

| Code | Cause |
|---|---|
| `canon_exists` | `canon.toml`, the `_template/` directory or one of its files is already there |
| `config_invalid` | The name or the path is not one the format accepts ([above](#names-and-paths-init-accepts)) |
| `path_not_directory` | DIR is a file |
| `path_link` | DIR, the template directory or a directory on the way to a target is a link, a dangling link included |
| `audit_start_failed` | The `started` audit line could not be written ([below](#the-audit-log)) |

## Migrate

```sh canon migrate my-rules legacy-canon
```

`migrate <NAME> [DIR]` turns a canon in the layout that predates format 1 into a format 1
canon. You run it once. It writes two kinds of file:

- `canon.toml`, with a `[canon]` table, in DIR (default `.`);
- one `rules.toml` in each `STD-nn-<slug>/` directory under `--path` (default
  `docs/standards`).

A `rules.toml` is a standard's facts index: one table per rule, with the facts a machine needs
([format.md §4](../format.md#4-rulestoml)). `migrate` reads those facts from the prose the
standard already has, as the next section shows.

Review the result as one editorial change per standard, with no version bump.

`migrate` builds everything in memory and lints the result before it writes. When the
migrated canon would not pass `canon lint`, `migrate` prints the lint's rows, writes nothing and
exits 1 with `migrate_unclean`. The audit outcome line records that failure.

### What `migrate` reads from the prose

`migrate` takes each rule's facts from the standard's own files
([design](../design/0-canon/2_design.md#14-migration-of-the-constellation-setup) §14, step 1):

| Fact | Read from |
|---|---|
| `state` and `cluster` | The rule bullet |
| `check` | The rule's `checks.md` row, as the next table shows |
| `origin` and `refs` | The rule's `why.md` entry, as the table after it shows |
| `added` and `changed` | The `CHANGELOG.md` version entries that name the rule |

The `checks.md` cell gives `check`:

| The cell | `check` |
|---|---|
| Empty, `review-only`, or starts with `review-only` | `review` |
| Names a gate and also says review-only | `local`, with `partial` |
| Anything else | `local` |

A rule with no `checks.md` row is `review`, and the lint reports the missing row.

The `why.md` entry gives `origin`, and `refs` lists the records it cites:

| The entry cites | `origin` |
|---|---|
| A scribe `standard-N` reference | `direction` |
| Any other record: an id such as `PREFIX-N` or `F2026-09-203`, a pull request as `repo#N`, `owner/repo#N` or `#N`, or `commit <hex>` | `incident` |
| No record | `unrecorded` |

`added` is the earliest dated changelog entry that names the rule, when that entry is the
first version or its clause says it adds the rule ("adds R4", "R4 added", "new rule").
Otherwise `added` is `"unknown"`. `changed` is the latest dated entry after the addition that
names the rule.

A rule named after another standard's id, as in `STD-02 R5`, is that standard's rule.

### How `migrate` writes

`migrate` writes the indexes first and `canon.toml` last. It creates each file new, so a file
that appears meanwhile is refused, never replaced.

A failure on the way removes what that run wrote. When a removal fails too, the error reports
each rollback failure with the write failure and names the files that may remain. Its code is
then the first rollback failure's.

### Why `migrate` refuses

In each case below, `migrate` writes nothing.

| Code | Cause |
|---|---|
| `canon_exists` | `canon.toml` or any `rules.toml` is already there |
| `standards_missing` | `--path` holds no standard |
| `config_invalid` | The name or the path is not one the format accepts, as for [`init`](#names-and-paths-init-accepts) |
| `migrate_unclean` | The migrated canon would not pass `canon lint`; exits 1 after the lint's rows |
| `audit_start_failed` | The `started` audit line could not be written ([below](#the-audit-log)) |

## The audit log

Each `init` and each `migrate` writes two lines to `audit.jsonl` in the data directory
([Settings](settings.md#audit-log)). A `started` line comes before the command runs and an
`outcome` line after it finishes. The two lines share one id.

| The line that cannot be written | What happens |
|---|---|
| `started` | The command runs nothing and fails with `audit_start_failed` |
| `outcome` | The command has already run, and succeeds or fails on its own. It then prints a warning on stderr, after its output |
