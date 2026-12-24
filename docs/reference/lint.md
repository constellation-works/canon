---
type: guide
summary: Command reference for canon lint, checking a canon, adopter declaration, generated index, baseline and foresight answers.
reader: "Someone writing a canon, or keeping an adopter's canon.toml in order"
question: "How do I check that a canon or an adopter's declaration follows the format, and what does each row of the report mean?"
created_date: 2026-12-10
updated_date: 2026-12-24
---

# Lint

Run `canon lint` to check that a canon follows format 1 or 2 of the
[canon format](../format.md): it prints one row for each problem it finds, and exits 1 when
any problem is an error.

```sh
canon lint
canon lint ../my-canon
canon lint --rev HEAD
canon lint --json | jq '.problems[] | select(.severity == "error")'
```

`lint [DIR]` reads `canon.toml` in DIR (default `.`) and the standards under the directory its
`path` names. It only reads: it writes nothing and is not audited.

## The report

Each row is one problem, with four columns:

| Column | What it holds |
|---|---|
| `STANDARD` | The standard the problem is in, `canon` for the declaration, or a file name such as `foresight.toml` |
| `SEVERITY` | `error`, `warning` or `note` |
| `CODE` | A stable code from [format.md §8](../format.md#8-lint-codes) or [§9.9](../format.md#99-lint-codes-added) |
| `MESSAGE` | One line naming the file and what is wrong |

What `lint` prints, and how it exits, depends on the worst problem:

| Found | Output | Exit |
|---|---|---|
| No problem | Nothing on stdout, and a notice on stderr | 0 |
| Warnings or notes only | The rows | 0 |
| Any error | The rows, then a failure with `lint_failed` | 1 |

When nothing is wrong, the stderr notice says what `lint` read:

- For a canon (including one that also has `[adopt]`): `<dir>: no problems in <N> standard(s)`.
- For an adopter-only repository (`[adopt]` and no `[canon]`): `<dir>: no problems in the declaration of <N> adopted standard(s)`.
- For a format 1 adopter-only repository, the notice adds `(format 1: decision anchors were not checked)` because format 1 does not inspect the files beside `canon.toml`.

## What `lint` checks

`lint` checks every standard under `path` against the format. It also checks these files when
the repository has them:

| What | When | Reported under |
|---|---|---|
| `vocabulary.toml`, `principles/`, each standard's subgroups and `INDEX.md`, and where retired ids are forwarded | The canon is format 2 | The standard or file the problem is in |
| `foresight.toml`, beside the standards | The canon has one | `foresight.toml` |
| The `[adopt]` declaration | `canon.toml` has `[adopt]` | `adopt` |
| The files beside a format 2 `[adopt]` record | The record is format 2 | `adopt` |

A repository whose `canon.toml` has both `[canon]` and `[adopt]` gets one report that holds
both.

### The `[adopt]` declaration

`lint` validates each id the declaration names: in `standards`, in `[adopt.binds]`, and in the
keys of `[adopt.gates]` and `[[adopt.deviation]]` ([format.md §8](../format.md#8-lint-codes)).

A format 2 record is also checked against the files beside it:

- its profile keys against the vendored `vocabulary.toml`;
- when it names a `profile`, each profile whose `detect` globs match a file of the repository
  but that the record does not declare;
- each decision's path and anchor;
- the vendored `check.sh`'s record of the profile and declines
  ([format.md §9.7](../format.md#97-adopt));
- `canon.baseline`, for a malformed line, a repeated key and a rule with no deviation
  ([format.md §7.1](../format.md#71-canonbaseline));
- each ledger under `canon.certified/`
  ([format.md §7.2](../format.md#72-canoncertified)).

### `foresight.toml`

A canon's foresight answers live in `foresight.toml`, beside its standards
([format.md §6.1](../format.md#61-foresighttoml)). `lint` reports its problems under the
standard `foresight.toml`:

| Code | Cause |
|---|---|
| `foresight_invalid` | The file is malformed, is not UTF-8, or is a directory or a link rather than a regular file |
| `foresight_rule_unknown` | A `rule` answer names a rule the canon lacks |
| `foresight_rule_retired` | A `rule` answer names a retired rule |

### A stale `INDEX.md`

A format 2 standard's `INDEX.md` is generated from its rules. A copy that differs from a fresh
generation is an `index_stale` row. The row names the first line that differs: its number, the
line a fresh generation has, and the line found.

When the final newline is the only difference, the row names the last line and marks its line
break as present or missing. Run an editorial [`canon amend`](amend.md#repairing-a-stale-indexmd)
on that standard (restating an existing field such as `binds`) to rewrite the file.

## Lint a commit

`--rev <REV>` reads the canon at that commit from git objects, instead of the working tree.
DIR must then be a repository's root.

A revision that names no commit fails with `rev_unknown`. Its hint asks you to pass a revision
that exists, or to commit first.

## JSON output

With `--json`, the result is
`{"dir", "commit", "ok", "error_count", "warning_count", "standards", "problems"}`:

| Field | What it holds |
|---|---|
| `dir` | The directory, as given |
| `commit` | The full commit id read with `--rev`; `null` for the working tree |
| `ok` | `true` when no problem is an error |
| `error_count` | How many problems are errors |
| `warning_count` | How many problems are warnings. A note counts in neither count |
| `standards` | Each standard read, as `{"id", "directory", "version", "title", "live"}`; `live` is its count of live rules |
| `problems` | Each problem, as `{"standard", "code", "severity", "message"}` |

## As an MCP tool

As an MCP tool, `lint` reads the directory it is given, relative to the server's working
directory, with the access of the user running it.

## A canon `lint` cannot read

Some problems stop `lint` from reading the canon. One is a failure, and the rest are rows:

| Case | Result |
|---|---|
| DIR holds no `canon.toml` | Fails with `canon_not_found` |
| A well-formed `path` names no directory beneath DIR | A `layout_missing` row |
| An unsafe `path`: empty, absolute, with a `.`, `..` or `.git` segment, or with a control character | A `config_invalid` row |
| A `canon.toml` that is not UTF-8 | A `config_invalid` row; the standards are not read |
| A `.md` file or `rules.toml` that is not UTF-8 | A `utf8_invalid` row |
