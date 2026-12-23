---
type: guide
reader: Reviewers and agents recording file reviews in an adopting repository and selecting the next batch of files to read.
question: How do you record reviewed files in the certification ledger with canon certify and pick the next batch with canon due?
summary: Command reference for canon certify and canon due, recording file reviews in the certification ledger and selecting due batches.
created_date: 2026-12-10
updated_date: 2026-12-23
---

# Certification ledger

Record reviewed files in `canon.certified/STD-nn.tsv` ([format.md](../format.md) §7) with `canon certify`, and calculate coverage and pick the next batch of files to review with `canon due`.

Contents:

- [Certify](#certify)
- [Due](#due)
- [Output formats](#output-formats)
- [Refusal codes](#refusal-codes)

## Certify

```sh
canon certify --standard STD-01 --by <reader> src/main.rs src/cli.rs
canon certify --standard STD-01 --by <reader> --open R2 src/main.rs
```

`canon certify` records in `canon.certified/STD-nn.tsv` that a reader reviewed each named file against one adopted standard. It commits nothing.

Each file gets one row containing six fields: the path, the git blob id of the working tree's raw bytes (`git hash-object --stdin`, no filters), the standard's vendored version, the result, today's UTC date, and the `--by` label.

### Certify flags

| Flag | Meaning | Default |
|---|---|---|
| `PATH...` | One or more files beneath the repository root. Leading `./` is stripped; absolute paths under the root are made relative. | Required |
| `--standard <STD-nn>` | Adopted standard read against; parsed like a citation id (`std-2` reads as `STD-02`). | Required |
| `--by <READER>` | Reader label (model, crew, or person); non-blank with no control characters. | Required |
| `--open <RULES>` | Broken rules left open (`Rn`, comma-separated on CLI or array over MCP); writes `open:R24,R25` on every row in the call. | None (`clean`) |
| `--dir <DIR>` | Adopting repository root holding `canon.toml`. | `.` |

### Rule sets, merging and locks

A file's **rule set** is the live rules marked `check = "review"` or `partial = true` in the full index that `canon resolve --paths file:<path>` gives the standard (never the headings form). Every `--open` rule must be in every named file's rule set.

The ledger is rewritten whole with rows sorted by path bytes. Each named path replaces any earlier row for that path.

Earlier rows for other paths are dropped if git no longer tracks them as regular files or the standard no longer binds them; those paths are reported in `dropped`. All other earlier rows keep their exact bytes. If the rendered ledger matches the existing file byte for byte, the file is left untouched.

`canon certify` validates `--by`, `--open`, `--standard`, and the path syntax first, before locking. It then stamps and reads `canon.toml`, the vendored copy, git's index, each named file, and the ledger without a lock, and runs `git` for each file's blob id the same way. It takes the same worktree lock as `canon sync` only at the end, to compare each stamp again and write, so a `canon check`, `canon sync`, `canon adopt`, or `canon certify` can run while it reads.

It replaces an existing ledger only if the bytes still match what it read, and creates a new ledger (with `canon.certified/`) only if none exists. Otherwise it fails with `concurrent_edit`, as it does when the worktree lock is held at the write or `canon.toml`, the vendored directory, or a named file has changed since it was stamped; run it again. Every run checks every file before writing anything, and is audited as `certify` ([Audit log](settings.md#audit-log)).

## Due

```sh
canon due
canon due --standard STD-01 --limit 6 --lines 1500 --skip 'src/store/**' --json
```

`canon due` measures how much of the repository each standard's ledger covers and selects the next batch of files for a reader. It writes nothing, takes no lock, and is not audited.

### Due flags

| Flag | Meaning | Default |
|---|---|---|
| `--standard <STD-nn>` | Limit to these adopted standards (comma-separated on CLI, array over MCP; `std-2` reads as `STD-02`). | Every adopted standard |
| `--limit <FILES>` | Maximum number of files in the batch (at least 1). | `6` |
| `--lines <LINES>` | Maximum total lines in the batch (at least 1). | `1500` |
| `--skip <GLOB>` | Exclude matching paths from the batch, never from totals (repeatable on CLI, one glob per array element over MCP; [format.md](../format.md) §3.1 glob grammar). | None |
| `--dir <DIR>` | Adopting repository root holding `canon.toml`. | `.` |

### When a row holds and why a file is due

For `due`, a standard **binds** a file when git's index tracks it as a regular file outside the vendored directory and its rule set (as defined under [Certify](#certify)) is not empty. Files with an empty rule set have nothing for a reader and are not counted.

A ledger row **holds** while all four conditions are true:

1. The git blob id of the file's working-tree bytes (`git hash-object --no-filters`) matches the row.
2. The standard still binds the path.
3. The row's version is not above the standard's vendored version.
4. No rule in the file's rule set has an `added` or `changed` version in `rules.toml` above the row's version (`added = "unknown"` counts as no version; a known `changed` still makes the file due).

A row never expires by date, and rows for unbound paths are not counted. When a row does not hold, the file is **due** for one of four reasons:

| Reason | Cause | Rules owed |
|---|---|---|
| `no_row` | The ledger has no row for the path. | Whole rule set |
| `content` | The working-tree blob id differs, or the path is no longer a regular file in the working tree. | Whole rule set |
| `version` | The row's version is above the vendored pin. | Whole rule set |
| `rules` | Only condition 4 failed (rules added or changed since the row's version). | Only the added or changed rules |

For each standard, `due` totals the files bound, rows that hold and are `clean`, rows that hold and are `open:`, and files due. `--skip` never changes these totals.

### Batch ordering and sizing

`due` excludes paths matched by `--skip`, then orders due files coldest first by the UTC day of the newest commit reachable from `HEAD` that changed each path. It uses one `git log` walk without rename detection, comparing each merge commit against its first parent.

Files that no commit has changed come last. Ties break by path bytes. Files are then grouped by directory, with directories ordered by their coldest file.

In a shallow clone, no commit dates are read: `due` emits a warning on stderr and orders files by path, still grouped by directory.

`due` fills the batch in that order up to `--limit` files and `--lines` lines, never exceeding either. A file that does not fit the remaining line budget is passed over and the next file is tried.

If the first readable file alone exceeds `--lines`, it is returned alone. Any due file that cannot be read from the working tree (missing, not a regular file, behind a symbolic link, or larger than the 4 MiB file cap) is passed over.

Line counts count line feeds (`\n`), plus one extra line if there is text after the last line feed.

Each batch file lists its path, line count, last-changed UTC day (`null` in a shallow clone or with no commit), and the standards it owes with each reason and rule list. Each standard lists the batch's rule set by number with each rule's summary, `check`, `partial`, and adopter deviation (`kind`, `scope`, `decision`, read when a format 2 declaration and format 2 `canon.lock` are present).

## Output formats

### Certify output

With `--json`, `canon certify` returns `{"root", "standard", "file", "version", "result", "date", "reader", "rows", "dropped"}`, where each entry in `rows` is `{"path", "blob"}`.

In table mode, it prints `PATH`, `BLOB`, `VERSION`, and `RESULT`, one line per file written, plus a notice on stderr giving the counts of rows written and dropped.

### Due output

With `--json`, `canon due` returns `{"root", "shallow", "limit", "lines", "standards", "batch"}`:

- Each `standards` entry is `{"id", "version", "bound", "clean", "open", "due", "rules"}`.
- Each `rules` entry is `{"id", "text", "check", "partial"}`, plus `"deviation"` (`{"kind", "scope", "decision"}`) when one applies.
- Each `batch` entry is `{"path", "lines", "changed", "standards"}`, where each owed entry is `{"standard", "reason", "all", "rules"}` (`all` is `false` only when `reason` is `rules`).

In text mode, `canon due` prints each standard's totals, the batch, and each standard's rules, plus a notice on stderr when no file is due outside skipped paths.

## Refusal codes

`canon certify` writes nothing on any refusal. `canon due` stops reading further ledgers on any refusal.

### Argument and path refusals

| Code | Command | Cause |
|---|---|---|
| `paths_missing` | `certify` | No file path was given (checked before locking). |
| `reader_invalid` | `certify` | `--by` is empty, blank, or contains a control character (checked before locking). |
| `rule_invalid` | `certify` | An `--open` entry is not `Rn` (checked before locking). |
| `standard_id_invalid` | Both | `--standard` is not a valid `STD-nn` id (checked before locking). |
| `path_invalid` | `certify` | Path has `..`, `.`, `.git`, an empty segment, a backslash, a control character, or is absolute outside the root (before locking). |
| `limit_invalid` | `due` | `--limit` is `0`. |
| `lines_invalid` | `due` | `--lines` is `0`. |
| `skip_invalid` | `due` | A `--skip` glob is empty or blank. |

### Repository, standard and ledger refusals

| Code | Command | Cause |
|---|---|---|
| `concurrent_edit` | `certify` | Another `canon` command holds the worktree lock, or the ledger changed or appeared between read and write. |
| `not_synced` | Both | Nothing is vendored at `[adopt] path`. |
| `standard_not_adopted` | Both | A named standard is not in `[adopt] standards`. |
| `standard_not_vendored`, `standard_ambiguous`, `standard_invalid`, `binds_invalid`, `rules_invalid` | Both | A vendored standard has a problem that `canon resolve` reports. |
| `path_vendored` | `certify` | A path is the vendored directory or inside it. |
| `path_not_tracked` | `certify` | A path is not in git's index. |
| `path_not_regular` | `certify` | A path is tracked as a non-regular file (such as a symbolic link or submodule). |
| `path_not_bound` | `certify` | The standard does not bind the path. |
| `rule_not_in_set` | `certify` | An `--open` rule is not in a named file's rule set (error names the file and its rule set). |
| `ledger_invalid` | Both | A ledger is not valid UTF-8 or fails `canon lint`'s ledger checks ([format.md](../format.md) §7.2); names the file, line, and first problem. |

Declaration errors return `canon lint`'s code (such as `config_invalid` or `format_unsupported`). Git failures (listing the index, hashing a file, or walking history) and working-tree read errors return their own codes.
