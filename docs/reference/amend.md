---
type: guide
summary: Command reference for canon amend (format 1 and format 2 operations) and canon reindex.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Amend and reindex

## Amend

```sh
canon amend --input change.json
canon amend ../my-canon --input add-rule.json --json
cat change.json | canon amend --input -
```

`amend [DIR] --input <FILE>` writes one change to one standard of the canon
in DIR (default `.`), which must be a git checkout's root. With
`--item <ID>` instead of `--input`, it writes the change drafted on that
inbox item ([Inbox](inbox.md)), checked again against the canon, and the item
stays drafted: once the change lands, `inbox resolve <ID> --applied`
records it. An item with no draft is refused as `item_not_drafted`, a
resolved one as `item_closed`, one for a canon other than DIR's as
`item_other_canon`, and a draft holding a correction's quote as
`item_quote_in_draft`. The MCP tool takes the id as `item`. The change is a
JSON object in FILE, or on standard input for `-`; the MCP tool takes it
inline as `change`. `amend` writes every file the change touches in the
working tree in one call and commits nothing: review the diff, then commit
it. Either format takes `add`, `change`, `retire`, `merge` and `editorial`;
`create` writes format 1 only and is refused in format 2
(`format_unsupported`), and [In a format 2 canon](#in-a-format-2-canon)
lists the operations format 2 adds:

| `op` | Does | Needs |
|---|---|---|
| `create` | Format 1 only: a new standard from `_template/` at version 1, or with `from` a copy of another canon's format 1 standard | `slug`, `title`, `summary`, `changelog`, `rules`; with `from`, `changelog` |
| `add` | A new rule, numbered after every number the standard has used | `standard`, `expect_version`, `cluster` (when the standard has clusters), `text`, `why`, `check`, `kind`, `origin`, `changelog` |
| `change` | A rule's normative text, and any other part given | `standard`, `expect_version`, `rule`, `text`, `changelog` |
| `retire` | Retires a rule; its number is never reused | `standard`, `expect_version`, `rule`, `text` (the retired bullet's text), `changelog` |
| `merge` | `rule` takes new text; each rule in `absorbs` is retired into it, with `merged_into` | `standard`, `expect_version`, `rule`, `absorbs`, `text`, `changelog` |
| `editorial` | Wording, reasons, gates, exemplars, `binds` or `rules.toml` facts other than `kind` and `script`, without a version bump | `standard`, `expect_version`, `changelog`, and `rule` for a rule's part |

The fields:

- `standard` is `STD-nn` (for `create`, the id to take; when omitted the
  next id never used); `rule` is `Rn`; `expect_version` is the version
  at `HEAD`, refused as `version_conflict` when it is not (`create` takes
  none, or `0`; any other value is refused as `invalid_input`).
- `text` is the rule bullet's text; `why` its `why.md` reason (a new one
  for `add`, an addendum for `change`, a rewording for `editorial`);
  `check` its `checks.md` gate cell; `exemplar` its `exemplars.md` pointer.
- The `rules.toml` facts ([format.md](../format.md) §4): `kind` (`portable`,
  `local` or `review`, written as `check`), `script`, `partial`, `origin`
  and `refs`. A new rule needs `origin` (`origin_required`) and `kind`
  (`check_required`); `refs` are cited in the changelog entry and in the
  rule's `why.md` entry: in a new reason when the change gives one, else in
  the entry already there. A rewording's reason also keeps the refs the rule
  already records, so it need not restate them. `retire` takes none of these
  facts: it keeps the rule's existing facts and refuses any explicit `kind`,
  `script`, `partial`, `origin` or `refs` as `invalid_input`, writing
  nothing. On `add`, `change` or `merge`, a `kind`, changed or restated,
  drops the field the kind cannot hold (`script` unless the kind is
  `portable`, `partial` unless it is `local`). A `script` or `partial` the
  kind can hold is kept when the change omits it, and replaces what is there
  when the change gives it. On `add`, `change` or `merge`, an explicit
  `script` the kind cannot hold, or a `partial` of `true` it cannot hold, is
  refused: the kind is the change's, or the rule's current one when the
  change gives none. An `editorial` change cannot set `kind` or `script` at
  all because it does not bump the version; use `op: change` for a versioned
  amend. When lint rejects a fact combination as incompatible, the amend
  fails as `canon_invalid`, with the lint's problem, and writes nothing.
- `changelog` is the entry's text; `source`, when given, is cited in it as
  `(source: <source>)`.
- `binds` (`{"tags": [...], "globs": [...]}`) sets the frontmatter `binds`.
- For `create`: `slug`, `title`, `summary`, and optionally `intro`,
  `applies_to`, `tags`, `related` and `binds`; `rules` is a list of objects
  with `cluster`, `text`, `why`, `topic`, `check`, `kind`, `script`,
  `partial`, `origin`, `refs` and `exemplar`. `standard`, when given, is a
  canonical positive id through `STD-4294967295` (a larger id is refused as
  `invalid_input`; a retired id is refused as `standard_retired`, a taken one
  as `standard_exists`); when omitted the id is the next one never used,
  and once the largest id is used or retired the create is refused as
  `standard_ids_exhausted` (an unused lower id can still be named).
  `create` takes no `expect_version` (or `0`); a new standard starts at
  version 1.
- `absorbs` (`merge`) lists the rules, each `Rn` of the same standard,
  retired into `rule`. Each absorbed bullet reads `*Retired in vN.* Merged
  into Rn.`, its `checks.md` row `merged into Rn in vN`, and its
  `rules.toml` entry gains `merged_into`; its `why.md` entry stays. The
  surviving rule is changed as by `change`.
- `from` (`create`) is `{"canon", "rev", "standard"}`: the root of another
  canon's git checkout (relative to DIR unless absolute), a commit, branch
  or tag, and `STD-nn` there. `create` reads that standard from git
  objects at `rev` and copies it under the next free id (or, when given, the
  change's explicit `standard`) at version 1:
  every rule keeps its number, text and check, including literal standard IDs and
  historical citations, and becomes `seeded`, its
  one ref `<name>@<commit>` (the source's `[canon] name` and the commit's
  first 12 characters), cited in its `why.md` entry; the changelog is one
  `v1` entry ending `Seeded from <name>@<commit>.`; scripts a portable rule
  names keep their executable bit and run their original program unchanged.
  A wrapper remaps a source-ID `STD-nn §R<digits>` prefix at the start of a
  stdout line to the new ID, so predicates and other script literals remain
  unchanged. Such a line is treated as a finding even if it was ordinary output;
  unconventional finding labels are not remapped and require author review.
  A source script named `<name>.py` is refused as `invalid_input`, since the
  wrapper is `sh` and wraps `.sh` scripts only.
  Only that
  standard's directory is read, so the read caps apply to it alone. A rule retired there is copied retired, its bullet and
  `checks.md` row stamped `v1`, keeping its number and `merged_into`. `slug` (default: the source's), `title` and `summary`
  override; `rules`, `intro`, `applies_to`, `tags`, `related` and `binds`
  do not apply.

A normative change (`add`, `change`, `retire`, `merge`) bumps the version once per
commit: a second one before the first is committed joins the uncommitted
version, with one changelog entry, and the output's `pending` is `true`.
`editorial` keeps the version and adds an editorial changelog bullet.

`amend` builds the result in memory and lints it first. It refuses,
writing nothing, with `invalid_input` for a change it cannot read or
whose fields do not fit the op; `unknown_standard`, `unknown_rule` or
`unknown_cluster`; `rule_exists`, `rule_retired`, `rule_number_used` (an
explicit `rule` on `add` at or below the highest number the standard has
used), `standard_exists`, `standard_retired`, `standard_ids_exhausted` or
`slug_exists`; `merge_invalid` for a merge whose
rule or absorbed rules are not live rules of the standard, each named
once; `source_not_found` for a `from` canon, revision or standard that is
not there (a `canon` that is not a repository's root included), or a source
standard that is not format 1 (a file missing, an unreadable `rules.toml`),
while any other failure reading the source keeps its own code
(`file_too_large`, `git_failed`, …); `file_too_large` also for a created or
seeded file, wrapper included, past the per-file read cap, or one that takes the
standards directory past the tree cap. The latter names the standards root and
its aggregate byte limit, and a per-file refusal names the file.
Other refusals include `cluster_required`,
`rule_incomplete`, `origin_required` or `check_required`;
`version_conflict` or `pending_version_invalid`; `canon_invalid` when the
result would not lint clean (with each problem), or when it would leave a
`foresight.toml` answer citing a rule of the amended standard that is retired
or gone, the problem naming the question and the rule (a citation already
broken before the change is not held against it, nor is any other lint
finding outside the amended standard); `canon_not_found`,
`config_invalid` or `vendored_copy` for DIR's `canon.toml`;
`workspace_not_a_checkout`; `format_unsupported` for a `canon.toml` of a
format this canon does not know, for an op the canon's format does not have
([In a format 2 canon](#in-a-format-2-canon)); and `concurrent_edit` when another `amend` holds the canon or a
file it writes changed while it ran. An edit (`add`, `change`, `retire`, `merge` or `editorial`) also
refuses with `concurrent_edit` when a foresight answer it used for citation validation changed while it
ran: those answers are checked before standard files are written. A directory or a link at
`foresight.toml` is not an answers file: it neither refuses an edit nor is read. A `create`,
ordinary or with `from`, validates its citations against the answers too but does not recheck them
before writing, so a change to `foresight.toml` during it is not refused; a later `lint` reports any
citation it leaves broken. No
amendment overwrites the answers. A failure while writing puts back
every file it had written, so the tree is as it was; only when putting
back also fails does it exit with `rollback_failed`, naming the files that
may hold some of the change. A standard whose live rules pass its line in
`[canon.budget]` gets an `over_budget` warning, and the change is still written.
With `--json`, the result is `{"dir", "standard", "op", "rules",
"directory", "from_version", "to_version", "pending", "files", "warnings",
"follow_up", "others"}`; `others` lists each further standard the change
wrote, as `{"standard", "directory", "from_version", "to_version"}`, and is
empty for a change to one standard. Each `amend` writes two audit lines to `audit.jsonl` in the
data directory: a `started` line before it runs and an `outcome` line after
it finishes, sharing one id. If the `started` line cannot be written,
`amend` runs nothing and fails with `audit_start_failed`. If the `outcome` line
cannot be written, `amend` has already run and succeeds or fails on its own,
then prints a warning on stderr after its output.

### In a format 2 canon

A canon whose `canon.toml` says `format = 2` ([format.md](../format.md) §9)
takes `add`, `change`, `retire`, `merge` and `editorial` as above, on the
part that holds the rule, and regenerates the standard's `INDEX.md` with
each change. `create`, and `upkeep`, still write format 1 and are refused
there as `format_unsupported`; the ops below are refused the same way in a
format 1 canon.

| `op` | Does | Needs | Version |
|---|---|---|---|
| `convert` | Makes a format 1 standard a format 2 one, split into parts along its own *Applies to* | `standard`, `expect_version`, `concern`, `changelog` | One bump |
| `place` | Moves a rule to another part or cluster of its standard | `standard`, `expect_version`, `rule`, `changelog`, and `subgroup` or `cluster` | A bump when the part changes |
| `transfer` | Retires a rule and adds it to another standard | `standard`, `expect_version`, `rule`, `to`, `changelog` | Both standards bump |
| `split` | `rule` keeps `text`; the rule in `rules` takes the rest under a new number | `standard`, `expect_version`, `rule`, `text`, `rules`, `changelog` | One bump |
| `subgroup` | Creates, activates, deprecates or retires a subgroup | `standard`, `expect_version`, `subgroup`, `action`, `changelog` | None |
| `status` | Moves a standard forward: `draft` to `active`, `active` to `deprecated` | `standard`, `expect_version`, `status`, `changelog` | None |
| `principle` | Adds, rewords, moves or retires a canon principle | `action`, `expect_version`, `changelog` | The principles bump |
| `retire-standard` | Retires a standard, recording where each of its rules went | `standard`, `expect_version`, `successors`, `changelog` | Each standard that receives a rule bumps |
| `renumber` | Gives standards new numbers, once in a canon's life | `map`, `changelog` | Each moved standard bumps once |

No op marks a rule `changed` unless its words or its part changed:
`convert`, `transfer`, `retire-standard` and `renumber` leave every
`changed` as it was, and no op ever gives out a number or an id that was
used before.

- `add` takes `subgroup`, a profile key of the vocabulary that is a
  subgroup of the standard, to add the rule to that part (default: the
  common part), and `realizes`, the rules of the standard (`Rn`) it carries
  out. A subgroup's part takes a `cluster` it does not have yet; the common
  part's clusters are the ones written by hand.
- `retire` takes `to`, a live canon principle (`CP-n`), for a rule that
  gives way to it: the bullet reads `*Retired in vN.* Gave way to CP-n.`
  and the rule's `rules.toml` table gains `moved_to`. `text` is then not
  needed.
- `add`, `change` and `retire` take `principle` in place of `rule` to write
  one of the standard's own principles: `next` or the next `Pn` on `add`, an
  existing `Pn` otherwise, with `text` (optional on `retire`) and, on `add`
  and `change`, `refines`, the canon principles it narrows. Each takes a
  version and writes the `[Pn]` table.
- `convert` sets `status` (`active`, or `draft` when the change says so) and
  `concern` in the frontmatter. It reads `## Applies to`: a list item that
  opens with a backticked profile key or alias of the vocabulary names the
  rules that profile holds, as rule numbers, ranges or backticked cluster
  headings. A profile that names every rule or none goes to `applies`; a
  rule one profile names moves, with its `why.md` entry and its `checks.md`
  row, into that profile's subgroup, created from the vocabulary. With no
  such wording only the frontmatter changes. `exemplars.md` and the words of
  *Applies to* stay as written. A standard that has a `status` or an
  `INDEX.md` is refused as `already_converted`; a `why.md` entry or a
  `checks.md` row shared by rules that part ways as `shared_entry`.
- `place` takes `subgroup` (a subgroup of the standard, or `common`),
  `cluster` and `realizes`. A move within one part is recorded as an
  editorial changelog bullet; a change that moves nothing is refused as
  `no_change`.
- `transfer` takes `to` (`STD-nn`) and, for the receiving standard,
  `cluster`, `subgroup` and `realizes`, and `text`, `why` and `check` when
  the rule's words, reason or gate cell change on the way. The rule leaves
  as `*Retired in vN.* Moved to STD-mm §Rk.` with `moved_to`, and arrives
  under the next number of `to` with `moved_from`, its origin, refs and
  check kind. A portable rule's script goes with it; if `to` already holds a
  script of that name, identical contents succeed while different contents
  are refused as `script_conflict`. `others` holds `to`.
- `split` takes the one new rule in `rules`, with the fields of a `create`
  rule; it needs `why`, `check`, `kind` and `origin`. The original is marked
  `changed`; the new rule records `split_from`.
- `subgroup` takes `action`: `create` (with optional `title`, `status`,
  `tags` and `binds`; the vocabulary's profile gives the defaults),
  `activate`, `deprecate` or `retire`. The key must be a profile of the
  vocabulary (`unknown_subgroup`); creating one that exists is
  `subgroup_exists`, retiring one that still holds a live rule
  `subgroup_not_empty`, and a move back `status_backward`.
- `status` takes `status` (`active` or `deprecated`) and, with
  `deprecated`, `successor` (`STD-nn`). A move back is `status_backward`;
  a standard without a `status` is `status_invalid`.
- `principle` takes `action`: `add` (`title`, `text`, optional `before` and
  `why`), `reword` (`principle`, and `title` or `text`), `move` (`principle`,
  optional `before`) or `retire` (`principle`, optional `replaced_by`, live
  principles). `expect_version` is the version of
  `principles/principles.md` at `HEAD`, `0` for a canon with none, whose
  first `add` creates the files. The result's `standard` is `principles`
  and its `rules` the id written. A new principle takes the id after the
  highest ever used (`principle_number_used` for any other); one that is not
  there is `unknown_principle`, a retired one `principle_retired`.
- `retire-standard` takes `successors`, a map from every `Rn` and `Pn` the
  standard ever defined to the rules or principles that took it over (an
  empty list for one that ended), `relocated`, a map from a number to where
  its text went, and `into`, the standard that takes over as a whole. A map
  that misses a number, or names one the standard never had, is refused as
  `rules_map_incomplete`. The standard's files move to
  `retired/<directory>/` under the standards path (`retired_exists` when
  that is taken), `[canon] retired` gains the entry, and each live rule
  named as a successor gains `moved_from`, its standard a version; `others`
  lists those standards.
- `renumber` takes `map`, old id to new (`{"STD-11": "STD-08"}`), `until`,
  a map from a reissued number to the last version it carried, for a number
  whose last text is not under `retired/`, and `clones`, the directory that
  holds the adopters' clones (relative to DIR unless absolute; default:
  none — omitting `clones` checks no adopters, and giving it reads each
  declared adopter from `<clones>/<name>` at `origin/<branch>` or
  `origin/HEAD`, as `status --clones` reads them). It writes
  `[canon.renumbering]` with the date and the map, renames each directory
  and rules file, rewrites the citations of the moved standards in the
  canon's own text (pinning an unversioned citation of a reissued number to
  its last version first), sets each moved standard's version above every
  version its new number carried, with a changelog entry, and records
  `until` on the retired entry of each reissued number. The result's
  `standard` is `canon`; `others` lists the moved standards. It is refused
  as `renumber_done` in a canon that has `[canon.renumbering]`,
  `renumber_taken` when a new number belongs to a live standard,
  `until_required` when a reissued number's last version is not known, and
  `renumber_blocked`, naming the first blocking adopter, standard id and file
  (no line number, plus how many more hits were found), while a readable
  adopter cites a number about to be given out without a version. Every
  adopter that cannot be read — including all declared adopters when
  `clones` is omitted — is named in `follow_up`.

## Reindex

```sh
canon reindex
canon reindex ../my-canon
canon reindex --standard STD-01
canon reindex --json | jq '.standards[] | select(.status == "written")'
```

`reindex [DIR] [--standard STD-nn]` rewrites the generated `INDEX.md` of a
format 2 canon from its current rules, without an `amend`: it bumps no
version, writes no changelog entry and commits nothing, since `INDEX.md`
is outside a standard's tree id (format.md §9.5). Use it when `lint`
reports `index_stale`. A change to the generator takes a new generator number,
so an index an older binary wrote is not reported; `reindex` brings it up to date. `DIR` is the canon's
root, default `.`, a git checkout with a commit at `HEAD`; `--standard`
takes one standard (`std-2` reads as `STD-02`), and without it every
standard is looked at. An `INDEX.md` is written when it is missing, does
not open with the generator line, or differs from a fresh generation; one
that already matches is not touched, one written by an older generator number
is rewritten, and one written by a newer number is left as it is, as `lint`
does not compare it. In a format 1
canon, which has no generated index, nothing is written.

Before writing, `reindex` lints the canon as it would then be and refuses
with `canon_invalid`, writing nothing, when a standard it looked at would
have an error the canon does not have now. A standard whose `rules.toml` is
missing or invalid is refused as `index_invalid`, an `INDEX.md` that is not a
regular file as `layout_invalid`, and a standard the canon lacks as
`unknown_standard`. It takes the lock `amend` takes, so a second `amend` or
`reindex` of the same canon meanwhile is refused as `concurrent_edit`; a file
that changed while the indexes were prepared is refused the same way, and a
failed write puts back what this run wrote. With `--json`, the result is
`{"dir", "standards", "files"}`: each standard as `{"id", "directory",
"status"}`, the status `written`, `current`, `left` (a newer generator's
file) or `none` (format 1), and `files` the paths written, relative to the
root. `reindex` is audited as `reindex`. As an MCP tool, `reindex` writes the
directory it is given, relative to the server's working directory, with the
access of the user running it.
