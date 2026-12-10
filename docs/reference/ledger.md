---
type: guide
summary: Command reference for canon certify and canon due, recording file reviews in the certification ledger and selecting due batches.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Certification ledger

## Certify

```sh
canon certify --standard STD-01 --by <reader> src/main.rs src/cli.rs
canon certify --standard STD-01 --by <reader> --open R2 src/main.rs
```

`certify` records in the ledger `canon.certified/STD-nn.tsv`
([format.md](../format.md) §7) that a reader read each named file against an
adopted standard. It writes one row per file: the path, the git blob id of
the working tree's bytes as they are (`git hash-object --stdin`, with no
filter applied), the vendored version of the standard, the result, the UTC
date the command ran and the `--by` label. The result is `clean`, or
`open:R24,R25` with `--open R24,R25`, the rules found broken and left; the
same result goes on every row the call writes. `--standard` is read as a
citation's id is (`std-2` is `STD-02`). A path is relative to the root; a
leading `./` is dropped, and an absolute path beneath the root is read
relative to it. Nothing is committed.

A file's rule set is the live rules marked `check = "review"` or
`partial = true` in the index `canon resolve --paths file:<path>` gives the
standard, the whole index, never the headings form. Each `--open` rule
must be in the rule set of every file the call names.

The ledger is written whole: its rows sorted by the bytes of their paths,
a row written for each named file, replacing an earlier row for the same
path. An earlier row for any other path is dropped when git no longer tracks
that path as a regular file or the standard no longer binds it; the paths
dropped are listed in `dropped`. Every other earlier row keeps its bytes.
When the result is the bytes already there, the file is left untouched.

`certify` takes the worktree lock `canon sync` takes before it reads the
declaration, the vendored copy, the index or the ledger, and holds it
through the write; it replaces the ledger only while the file still holds
the bytes it read, and creates a new one (with `canon.certified/`) only
while none exists, else it fails with `concurrent_edit`. It is audited as
`certify` ([Audit log](settings.md#audit-log)).

It checks every file before writing anything, and refuses, writing
nothing for any path given, when:

- no path is given (`paths_missing`), `--by` is empty, blank or holds a
  control character (`reader_invalid`), an `--open` entry is not `Rn`
  (`rule_invalid`), or `--standard` is no id (`standard_id_invalid`);
- a path has a `..`, `.`, `.git` or empty segment, a backslash or a
  control character, or is absolute outside the root (`path_invalid`);
- another canon command holds the lock (`concurrent_edit`);
- the declaration is one `canon lint` rejects (its code), or nothing is
  vendored at `[adopt] path` (`not_synced`);
- the standard is not adopted (`standard_not_adopted`), or its vendored
  copy has a problem `resolve` reports for it: `standard_not_vendored`,
  `standard_ambiguous`, `standard_invalid`, `binds_invalid` or
  `rules_invalid`;
- a path is the vendored directory or inside it (`path_vendored`), is not
  in git's index (`path_not_tracked`), is tracked but is not a regular
  file, such as a symlink or a submodule (`path_not_regular`), or is not
  bound by the standard (`path_not_bound`);
- an `--open` rule is not in a file's rule set (`rule_not_in_set`, naming
  the file and its rule set);
- the ledger is not valid UTF-8 or has a problem `canon lint` reports for
  a ledger ([format.md](../format.md) §7.2); the refusal gives the first
  problem's message (`ledger_invalid`).

With `--json`, the result is `{"root", "standard", "file", "version",
"result", "date", "reader", "rows", "dropped"}`, each row `{"path",
"blob"}`. The table lists `PATH`, `BLOB`, `VERSION` and `RESULT`, one line
per file written, and a notice on stderr gives the count of rows written
and dropped.

## Due

```sh
canon due
canon due --standard STD-01 --limit 6 --lines 1500 --skip 'src/store/**' --json
```

`due` reads how much of the repository each standard's ledger
`canon.certified/STD-nn.tsv` ([format.md](../format.md) §7) covers, and picks
the batch of files a reader still owes. It reads every adopted standard,
or only those `--standard` names (a comma separates them; `std-2` is
`STD-02`). It writes nothing, takes no lock and is not audited.

A standard **binds** a file for `due` when git's index tracks it as a
regular file outside the vendored directory and its rule set, as
[Certify](#certify) defines it, is not empty; a file whose rule set is
empty has nothing for a reader and is not counted. A row **holds** while
all of these are true:

1. the git blob id of the file's bytes in the working tree, hashed as
   `certify` hashes them (`git hash-object --no-filters`), is the row's;
2. the standard still binds the path;
3. the row's version is not above the vendored version;
4. no rule of the file's rule set has an `added` or `changed` version in
   its `rules.toml` above the row's version. An `added` of `"unknown"`
   counts as no version, so it never makes a file due; a known `changed`
   still does.

A file is **due** when it has no row (`no_row`), its blob id differs or it
is no longer a regular file in the working tree (`content`), or the row's
version is above the pin (`version`): it owes its whole rule set. When
only the fourth condition fails (`rules`), it owes the rules added or
changed since the row's version. A row never expires by date, and a row
for a path the standard does not bind is not counted.

For each standard `due` prints the files bound, the rows that hold and are
`clean`, the rows that hold and are `open:`, and the files due. `--skip`
leaves paths out of the batch, never out of these totals.

The **batch** takes the due files, less those a `--skip` glob matches
(repeatable; [format.md](../format.md) §3.1's glob grammar), in this order:
coldest first by the UTC day of the newest commit reachable from `HEAD`
that changed the path (one `git log` walk with renames not followed; a
merge's own diff is not read), a file no commit changed last, ties by
path bytes; then grouped so each directory's due files come together, the
directories in the order of their coldest file. In a shallow clone no date
is read: a warning says the clone is shallow and the order is by path,
still grouped by directory.

It takes files in that order until the batch holds `--limit` files
(default 6) or `--lines` lines (default 1500), never more of either; a file
that does not fit the lines left is passed over and the next one tried. The
first file, when it alone is longer than `--lines`, is returned alone. A
due file that cannot be read from the working tree (missing, not a regular
file, behind a link or larger than the file cap) is passed over. A line is
ended by a line feed, and text after the last line feed is one more line.

Each file of the batch gives its path, its line count, the day it last
changed (`null` in a shallow clone or when no commit changed it) and, for
each standard it is due for, the reason and the rules to read. Each
standard gives its rule set for the batch's files, the rules by number with
their summary, `check`, `partial` and the adopter's deviation on each
(`kind`, `scope`, `decision`) as `canon resolve` shows it, which is read
from a format 2 declaration only.

It refuses, reading no ledger further, when:

- `--limit` or `--lines` is 0 (`limit_invalid`, `lines_invalid`), a
  `--skip` glob is empty (`skip_invalid`), or a `--standard` is no id
  (`standard_id_invalid`);
- the declaration is one `canon lint` rejects (its code), or nothing is
  vendored at `[adopt] path` (`not_synced`);
- a named standard is not adopted (`standard_not_adopted`), or a standard
  it reads has a problem `resolve` reports for it: `standard_not_vendored`,
  `standard_ambiguous`, `standard_invalid`, `binds_invalid` or
  `rules_invalid`;
- a ledger is not valid UTF-8 or has a problem `canon lint` reports for a
  ledger; the refusal gives the first problem's message, which names the
  file and the line (`ledger_invalid`);
- git cannot list the index, hash a file or walk the history (its code).

With `--json`, the result is `{"root", "shallow", "limit", "lines",
"standards", "batch"}`: each standard `{"id", "version", "bound", "clean",
"open", "due", "rules"}`, each rule `{"id", "text", "check", "partial"}`
with `"deviation"` when one applies; each file `{"path", "lines",
"changed", "standards"}`, each entry `{"standard", "reason", "all",
"rules"}`, where `all` is `false` only for `rules`. The text view prints
the totals, the batch and each standard's rules; a notice on stderr says
when no file is due outside the skipped paths.
