---
type: guide
summary: Command reference for canon resolve, finding which adopted standards, subgroups and rules bind a set of paths, tags or citations.
reader: "Someone checking which adopted standards, subgroups and rules bind a change, task or citation"
question: "How does canon resolve determine which adopted standards and rules bind your paths, tags, text or topic?"
created_date: 2026-12-10
updated_date: 2027-01-01
---

# Resolve

Run `canon resolve` to find which adopted standards, format 2 subgroups and rules bind a set of paths, tags, citations or topics in your repository.

`resolve` reads only your adopter declaration, vendored copy and — in format 2 — repository file names for profile detection. It works offline, writes nothing and is not audited.

## Contents

- [Finding binding standards](#finding-binding-standards)
- [Matching paths, tags and citations](#matching-paths-tags-and-citations)
- [Format 2 parts, profiles and topics](#format-2-parts-profiles-and-topics)
- [Rule indexes and the 60-rule bound](#rule-indexes-and-the-60-rule-bound)
- [Citations, retired rules and renumbering history](#citations-retired-rules-and-renumbering-history)
- [Output, error entries and refusals](#output-error-entries-and-refusals)

## Finding binding standards

Pass any combination of changed paths, tags, prose with citations, or a single standard id:

```sh
canon resolve --paths src/cli/main.rs,docs/usage.md
canon resolve --paths dir:crates/web --tags ui
canon resolve --text 'per STD-01 §R12' --json
canon resolve --tags big --standard STD-02
```

| Flag | Default | Effect |
|---|---|---|
| `--paths <PATHS>` | none | Paths touched; comma-separated on CLI, one array element per path in MCP |
| `--tags <TAGS>` | none | Change tags, matched ignoring case; comma-separated on CLI, array in MCP |
| `--text <WORDS>` | none | Text scanned for citations such as `STD-01 §R12` |
| `--standard <STD-nn>` | all binding | Answer for one standard alone with its whole index (`std-2` reads as `STD-02`) |
| `--topic <KEY>` | none | Format 2: list adopted parts tagged with this keyword |
| `--as-of <DATE>` | today | Read citations as written on `YYYY-MM-DD` (MCP parameter: `as_of`) |
| `--dir <DIR>` | `.` | Repository root containing `canon.toml` |

## Matching paths, tags and citations

An adopted standard binds a change when any of three conditions matches:

- **Tags:** a tag in its `binds` matches one of `--tags`, ignoring case (the returned reason keeps your spelling).
- **Paths:** a glob in its `binds` or in `[adopt.binds]` matches one of `--paths` (`[adopt.binds]` only adds globs).
- **Citations:** `--text` cites it as `STD-nn §Rn` (also `STD-07@3 §R4, R9`, `§R1 and §R2`, in any case).

### Path selectors and globs

| Selector form | How `resolve` reads it |
|---|---|
| Bare path (e.g. `src/main.rs`) | File from the repository root, or a directory if it ends in `/` |
| `file:<path>` | File from the repository root |
| `dir:<path>` | Directory; binds when a glob could match a file under it (`dir:.` is the root) |
| `symbol:<path>#<name>` | Matched by its file `<path>` |
| Absolute path beneath root | Converted to a path relative to the repository root |
| Outside root, `..` segment, or empty `file:` / `dir:` | Reported as a `path_invalid` error entry; never read as the root |

Globs are anchored at the repository root. `*` and `?` stay inside one path segment, `[...]` is a character class (`[!...]` negated), and a whole segment `**` spans any number of segments (none included, except as the last segment where at least one must remain).

## Format 2 parts, profiles and topics

In format 2, `resolve` binds the common part of each matching active or deprecated standard. An active or deprecated subgroup in the effective profile binds when its own tags, path globs, a glob from `[adopt.binds]` or a citation matches.

A subgroup with no binds follows its standard, and a declined subgroup is skipped. When `canon.toml` has no `profile` key, all subgroups are eligible; a detected but undeclared profile key adds a `profile_undeclared` error entry and its rules still bind.

Pass `--topic <key>` to list adopted parts tagged with that keyword.

In `--json` output, format 2 adds binding `parts` on each standard, `subgroup` on each subgroup cluster, `deviation` on each affected rule, cited live canon principles in `principles`, and retired citations in `forwarded` with their live successors and relocated text. For a versioned retired citation, consult canon history for its original text.

## Rule indexes and the 60-rule bound

Each binding standard's index lists its live rules by cluster: rule number, first sentence and check kind from `rules.toml` (`"portable"`, `"local"`, `"review"`, or `null` without one). Whether a rule is retired comes from `rules.toml` when it lists the rule, and from its Markdown bullet otherwise.

When all binding standards together have more than 60 live rules, each index collapses to its cluster headings with a rule count and ranges (such as `R1–R3, R7`).

Pass `--standard <id>` to inspect that standard alone with its whole index. The id is parsed like a citation (`std-2` becomes `STD-02`). An unadopted id returns `standard_not_adopted` and a malformed id returns `standard_id_invalid`, each as an error entry with an empty answer.

## Citations, retired rules and renumbering history

Every cited rule in `--text` comes back with its vendored version. A retired rule also carries the version that retired it (`retired_in`) and, when merged, the live rule it ended in (`merged_into`, following a chain of merges).

After a canon renumbering ([format.md §9.6](../format.md#96-canon)), `canon.lock` stores the renumbering date and map:

- **Moved standard:** an unversioned citation of the old number (without a pre-renumbering `--as-of`) is a `standard_renumbered` error entry naming the new number; a versioned citation of that old number resolves directly to the new number.
- **Reissued number:** a citation pinned at or below the last version its retired holder carried (such as `STD-08@4 §R1`) is read as the retired standard and returned in `forwarded`.
- **`--as-of <DATE>` (`YYYY-MM-DD`, MCP `as_of`):** reads every citation as written on that date; before the renumbering date, an old number resolves to the moved standard and an unversioned reissued number resolves to the retired one.

A `--as-of` value that is not a valid date is refused with `as_of_invalid` (exit 2).

## Output, error entries and refusals

`resolve` prints text in table and auto modes, and one JSON document with `--json`. On the command line `--paths` and `--tags` split on commas; in the [MCP](mcp.md) tool, `paths` and `tags` are JSON arrays where each element is one value.

| JSON field | Shape |
|---|---|
| `standards` | Array of `{"parts" (omitted if empty), "id", "version", "reasons", "index"}` |
| `reasons` item | `{"kind": "tag", "tag"}`, `{"kind": "glob", "glob", "path", "source"}` (`"canon"` or `"adopter"`), or `{"kind": "citation", "rules"}` |
| `index` (full) | `{"form": "full", "clusters": [{"subgroup" (optional), "name", "rules": [{"deviation" (optional), "id", "text", "check"}]}]}` |
| `index` (reduced) | `{"form": "headings", "clusters": [{"subgroup" (optional), "name", "count", "ranges"}]}` |
| `citations` | Array of `{"standard", "rule", "version", "source", "retired", "retired_in", "merged_into"}` |
| `forwarded` | Retired citations resolved via `canon.lock`; omitted when empty |
| `principles` | Cited live canon principles; omitted when empty |
| `errors` | Array of `{"code", "standard", "rule", "pin", "message"}` (`standard` is `null` for a path or invalid id) |
| `bound` | `{"limit", "rules", "reduced"}` |

### Error entries (exit 0)

Each problem below adds an entry to `errors` and prints a warning on stderr while `resolve` still answers the rest and exits 0:

| Code | Meaning |
|---|---|
| `path_invalid` | Selector is outside root, holds `..`, or is an empty `file:` or `dir:` |
| `standard_id_invalid` | `--standard` is not a valid standard id (returns an empty answer) |
| `standard_not_adopted` | Cited standard or `--standard` is not adopted (in format 2, advises `canon sync` for newer forwarding) |
| `standard_not_vendored` | Declared standard is missing from the vendored directory |
| `standard_ambiguous` | Declared standard matches more than one vendored directory |
| `standard_invalid` | Vendored version is not a canonical positive `u32` (`1`–`4294967295`, no sign or leading zero: rejects `03`, `+3`, `-1`, `0`, non-digits, `> u32::MAX`); drops that standard |
| `binds_invalid` | Vendored standard or subgroup `binds` is rejected by the format |
| `rules_invalid` | `rules.toml` does not parse; standard still answers with `check: null` |
| `rule_not_defined` | Cited rule is absent from the vendored copy, including oversized rule numbers (includes `pin`) |
| `citation_range_invalid` | Malformed range in `--text` (e.g. `STD-03 §R14 to R11`: end below start, >1000 rules, or uncountable number); `rule` is `null`, stderr names range, other citations still answer |
| `standard_renumbered` | Unversioned citation of a moved standard's old number without pre-renumbering `--as-of`; names the new number |
| `profile_undeclared` | Format 2: detected profile key is not declared in `[adopt] profile`; its rules still bind |

### Command refusal codes

`resolve` refuses the whole command (non-zero exit) when:

| Code | Exit | Cause |
|---|---|---|
| Lint code (`adopt_not_declared`, `config_invalid`, etc.) | 1 | `[adopt]` declaration is missing or rejected by `canon lint` |
| `not_synced` | 1 | Nothing is vendored at `[adopt] path` |
| `path_not_directory` | 1 | DIR, `[adopt] path` or a directory above it is a file; the message names that file |
| `format_unsupported` | 1 | Vendored `canon.lock` uses a format this tool does not read |
| `as_of_invalid` | 2 | `--as-of` is not a valid `YYYY-MM-DD` date |
