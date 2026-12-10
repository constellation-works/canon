---
type: guide
summary: Command reference for canon resolve, finding which adopted standards, subgroups and rules bind a set of paths, tags or citations.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Resolve

```sh
canon resolve --paths src/cli/main.rs,docs/usage.md
canon resolve --paths dir:crates/web --tags ui
canon resolve --text 'per STD-01 §R12' --json
canon resolve --tags big --standard STD-02
```

`resolve` says which adopted standards bind a change, and lists each one's
rule index. It reads the adopter's declaration and vendored copy. Format 2 also checks
repository file names for profile detection. Resolution works offline. A standard
binds when:

- a tag in its `binds` is one of `--tags`, matched ignoring case (the
  reason keeps your spelling);
- a glob in its `binds`, or in `[adopt.binds]` for it, matches one of
  `--paths`. A path is a bare path from the repository's root (a
  directory when it ends in `/`), or `file:<path>`, `dir:<path>` (binds
  when the glob could match a file under it; `dir:.` is the root) or
  `symbol:<path>#<name>` (its file). An absolute path beneath the root is
  read relative to it. A path outside the root, one holding a `..`
  segment, and an empty `file:` or `dir:` are error entries
  (`path_invalid`), never read as the root.
  Globs are anchored at the root: `*` and `?` stay in one segment, `[...]`
  is a class, and a whole segment `**` spans any number of segments.
  `[adopt.binds]` only adds globs;
- `--text` cites it, as `STD-nn §Rn` (also `STD-07@3 §R4, R9`,
  `§R1 and §R2`, any case).

Format 2 binds the common part of each matching active or deprecated standard. An active
or deprecated subgroup in the effective profile binds when its own tags, path globs, a
glob from `[adopt.binds]`, or a citation matches. A subgroup with no binds follows its
standard. A declined subgroup is skipped. With no `profile` key all subgroups are eligible.
A detected but undeclared key adds a `profile_undeclared` error and its rules still bind.
`--topic <key>` lists the parts tagged with that keyword. The JSON includes binding
`parts`, the `subgroup` of each subgroup cluster and the `deviation` on each affected rule.
Cited live canon principles appear in `principles`. Retired citations appear in `forwarded` with their live successors and relocated text.
For a versioned retired citation, consult the canon history for its original text.

Each index lists the standard's live rules by cluster: the number, the
first sentence and the check kind from `rules.toml` (`null` without one).
Whether a rule is retired is read from `rules.toml` when it has the rule,
and from its bullet otherwise. When the binding standards have more than
60 live rules together, each index is its cluster headings with a count
and ranges (`R1–R3, R7`); `--standard <id>` answers for that standard
alone, with its whole index. The id is read as a citation's is (`std-2`
is `STD-02`); one not adopted is `standard_not_adopted`, and one that is
no id `standard_id_invalid`, each with an empty answer.

A cited rule comes back as cited, with the vendored version. A retired one
also gives the version that retired it and, when merged, the live rule it
ended in (`merged_into`, following a chain of merges). A rule the vendored
copy lacks, a number too large to be a rule included (`rule_not_defined`,
with `pin`), a standard not adopted (`standard_not_adopted`), a declared
standard not vendored (`standard_not_vendored`) or vendored twice
(`standard_ambiguous`), a vendored version that is not a canonical positive
`u32` decimal (`standard_invalid`; ASCII digits from `1` through `4294967295`,
with no sign or leading zero, so `03`, `+3`, `-1`, `0`, non-digits and values
above `u32::MAX` are rejected), a `binds` the format rejects
(`binds_invalid`) and a `rules.toml` that does not parse (`rules_invalid`; the standard still
answers, its rules with no check kind) are error entries, each also a
warning on stderr; `standard_invalid` rejects that standard, while the rest are still
answered and the command exits 0.
A malformed range in `--text`, such as `STD-03 §R14 to R11` (its end below its
start, more than 1000 rules, or a number too large to count), names no rule and is
an error entry too (`citation_range_invalid`, with no `rule`); the citations beside
it are still answered, and the warning on stderr names the range.
`resolve` prints text in the table and auto modes, and JSON with
`--json`. In the MCP tool, `paths` and `tags` are arrays whose elements
are one value each; only the command line splits on commas. With `--json`, the result
is `{"standards", "citations", "errors", "bound"}`: each standard
`{"id", "version", "reasons", "index"}`, a reason `{"kind": "tag",
"tag"}`, `{"kind": "glob", "glob", "path", "source"}` (`canon` or
`adopter`) or `{"kind": "citation", "rules"}`, an index `{"form": "full",
"clusters": [{"name", "rules": [{"id", "text", "check"}]}]}` or
`{"form": "headings", "clusters": [{"name", "count", "ranges"}]}`, each
citation `{"standard", "rule", "version", "source", "retired",
"retired_in", "merged_into"}`, each error `{"code", "standard", "rule",
"pin", "message"}` (`standard` `null` for a path or an invalid id), and `bound` `{"limit", "rules", "reduced"}`.

After a canon's renumbering ([format.md](../format.md) §9.6), the lock
carries its date and map. A citation of a moved standard's old number is an
error entry (`standard_renumbered`, naming the new number); a citation of a
reissued number pinned at or below the last version its retired holder
carried, such as `STD-08@4 §R1`, is read as the retired standard and comes
back in `forwarded`. `--as-of <DATE>` (`YYYY-MM-DD`; the tool's `as_of`)
reads every citation as written on that date: before the renumbering's
date, an old number is the moved standard and an unversioned reissued
number the retired one. A value that is no date is refused as
`as_of_invalid`.

`resolve` refuses a declaration `canon lint` rejects (its code) and an
adopter with nothing vendored at `[adopt] path` (`not_synced`).
