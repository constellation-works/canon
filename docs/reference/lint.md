---
type: guide
summary: Command reference for canon lint, checking a canon, adopter declaration, generated index, baseline and foresight answers.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Lint

```sh
canon lint
canon lint ../my-canon
canon lint --rev HEAD
canon lint --json | jq '.problems[] | select(.severity == "error")'
```

`lint` checks that a canon follows format 1 or 2 ([format.md](../format.md)): it reads
`canon.toml` in the directory given (default `.`) and the standards under its
`path`, and prints one row per problem: the standard, `error`, `warning` or `note`, a
stable code (format.md §8, §9.9) and one line. A clean canon prints nothing on
stdout and a notice on stderr. Any error makes it exit 1 after the rows, with
`lint_failed`; a warning or a note does not. In format 2 it also lints `vocabulary.toml`,
`principles/`, each standard's subgroups and `INDEX.md`, and where retired ids are forwarded. In a repository whose `canon.toml` has `[adopt]`, `lint` also validates the declaration, under the standard `adopt`: each id in `standards`, `[adopt.binds]` and the keys of `[adopt.gates]` and `[[adopt.deviation]]` (format.md §8). A format 2 record is also checked against the files beside it: its profile keys against the vendored `vocabulary.toml`, each decision's path and anchor, and the vendored `check.sh`'s record of the profile and declines (format.md §9.7), and `canon.baseline` beside it for a malformed line, a repeated key and a rule with no deviation (format.md §7.1). With both tables, one report holds both. `--rev <REV>` reads the canon at that
commit from git objects instead of the working tree, so the directory must be
a repository's root; a revision that names no commit fails with `rev_unknown`
and a hint to pass one that exists or to commit first. With `--json`, the result is
`{"dir", "commit", "ok", "error_count", "warning_count", "standards", "problems"}`; a note counts in neither count.
A directory with no `canon.toml` fails with `canon_not_found`; a well-formed
`path` that names no directory beneath it is a `layout_missing` row, while an
unsafe `path` (a `.`, `..` or `.git` segment, an absolute path, empty, or a
control character) is a `config_invalid` row. A `canon.toml` that is not UTF-8 is a
`config_invalid` row and its standards are not read; a `.md` file or `rules.toml` that is not
UTF-8 is a `utf8_invalid` row. The canon's `foresight.toml`, beside its standards, is linted
too, under the standard `foresight.toml`: a malformed file is `foresight_invalid`, a `rule`
answer naming a rule the canon lacks is `foresight_rule_unknown` and one naming a retired rule
is `foresight_rule_retired` (format.md §6.1, §8). A stale `INDEX.md` is an `index_stale` row naming the first line that differs (its number, the line a fresh generation has and the line found; when the final newline is the only difference, the last line is named, with its line break marked as present or missing) and `canon reindex`, which rewrites it. `lint` reads only.
As an MCP tool, `lint` reads the directory it is given, relative to the
server's working directory, with the access of the user running it.
