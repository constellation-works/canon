---
type: guide
summary: Command reference for canon amend (format 1 and format 2 operations) and canon reindex.
reader: "Someone adding, changing or retiring the rules of a canon"
question: "How do I write a change to a canon's rules, what does each change need, and why might amend refuse it?"
created_date: 2026-12-10
updated_date: 2026-12-19
---

# Amend and reindex

To change a canon's rules, write the change as a JSON object and pass it to `canon amend`: it
writes the change into every file it touches, for you to review and commit.

A canon is a git repository of versioned rules, grouped into standards; each standard has a
version and a changelog. This page also covers `canon reindex`, which regenerates the
`INDEX.md` files of a format 2 canon.

## Contents

- [Amend](#amend): write one change to a standard.
- [In a format 2 canon](#in-a-format-2-canon): the ops format 2 adds.
- [Reindex](#reindex): rewrite the generated `INDEX.md` files.
- [The audit log](#the-audit-log): the two lines each write records.

## Amend

```sh
canon amend --input change.json
canon amend ../my-canon --input add-rule.json --json
cat change.json | canon amend --input -
```

`amend [DIR] --input <FILE>` writes one change to one standard of the canon in DIR (default
`.`). The change is a JSON object in FILE, or on standard input when FILE is `-`.

Run it at the canon's root in a git checkout: `amend` compares the canon with the commit at
`HEAD`. It writes every file the change touches in the working tree, in one call, and commits
nothing. Review the diff, then commit it.

A change that adds a rule looks like this:

```json
{
  "op": "add",
  "standard": "STD-03",
  "expect_version": 4,
  "cluster": "Output",
  "text": "A command writes only its result to stdout.",
  "why": "Scripts read stdout, so a notice there breaks them.",
  "check": "review-only",
  "kind": "review",
  "origin": "incident",
  "refs": ["#42"],
  "changelog": "adds R9: only the result on stdout"
}
```

`op` names the operation, and the other fields are what that op needs.

### The ops

Both formats take `add`, `change`, `retire`, `merge` and `editorial`. `create` writes format 1
only, and is refused in format 2 as `format_unsupported`. [In a format 2
canon](#in-a-format-2-canon) lists the ops format 2 adds.

| `op` | Does | Needs |
|---|---|---|
| `create` | Format 1 only: a new standard from `_template/` at version 1, or with `from` a copy of another canon's format 1 standard | `slug`, `title`, `summary`, `changelog`, `rules`; with `from`, `changelog` |
| `add` | A new rule, numbered after every number the standard has used | `standard`, `expect_version`, `cluster` (when the standard has clusters), `text`, `why`, `check`, `kind`, `origin`, `changelog` |
| `change` | A rule's normative text, and any other part given | `standard`, `expect_version`, `rule`, `text`, `changelog` |
| `retire` | Retires a rule; its number is never reused | `standard`, `expect_version`, `rule`, `text` (the retired bullet's text), `changelog` |
| `merge` | `rule` takes new text; each rule in `absorbs` is retired into it, with `merged_into` | `standard`, `expect_version`, `rule`, `absorbs`, `text`, `changelog` |
| `editorial` | Wording, reasons, gates, exemplars, `binds` or `rules.toml` facts other than `kind` and `script`, without a version bump | `standard`, `expect_version`, `changelog`, and `rule` for a rule's part |

### The fields

| Field | What it takes |
|---|---|
| `standard` | The standard, `STD-nn`. For `create`, the id to take; see [Create a standard](#create-a-standard) |
| `rule` | The rule, `Rn` |
| `expect_version` | The standard's version at `HEAD`. Any other version is refused as `version_conflict` |
| `text` | The rule bullet's text |
| `why` | The rule's `why.md` reason: a new one for `add`, an addendum for `change`, a rewording for `editorial` |
| `check` | The rule's gate cell in `checks.md` |
| `exemplar` | The rule's pointer in `exemplars.md` |
| `kind` | `portable`, `local` or `review`, written to `rules.toml` as `check`; see [Kind, script and partial](#kind-script-and-partial) |
| `script`, `partial` | The `rules.toml` facts of those names; see [Kind, script and partial](#kind-script-and-partial) |
| `origin` | Why the rule exists. A new rule needs one, or is refused as `origin_required` |
| `refs` | The records behind the origin; see [Refs](#refs) |
| `changelog` | The changelog entry's text |
| `source` | When given, cited in the changelog entry as `(source: <source>)` |
| `binds` | `{"tags": [...], "globs": [...]}`: sets the frontmatter `binds` |
| `absorbs` | For `merge`; see [Merge](#merge) |
| `from` | For `create`; see [Copy a standard from another canon](#copy-a-standard-from-another-canon) |

`kind`, `script`, `partial`, `origin` and `refs` are the rule's `rules.toml` facts
([format.md §4](../format.md#4-rulestoml)). A new rule needs a `kind`, or is refused as
`check_required`.

`retire` takes none of these facts. It keeps the rule's existing facts and refuses any
explicit `kind`, `script`, `partial`, `origin` or `refs` as `invalid_input`, writing nothing.

### Versions and pending changes

A normative change is `add`, `change`, `retire` or `merge`. It bumps the standard's version
once per commit.

A second normative change before the first is committed joins the uncommitted version. It
adds to that version's one changelog entry, and the output's `pending` is `true`. The working
tree may hold the committed version or one uncommitted bump; any other version there is
refused as `pending_version_invalid`.

Versions are positive 32-bit unsigned integers. A change requiring a bump at the maximum
version, 4294967295, is refused as `version_exhausted`; changes that need no bump can still run.

`editorial` bumps no version and adds an editorial changelog bullet. On a standard that holds
an uncommitted bump, it keeps that uncommitted version, and `pending` is `true`.

### Take a change from the inbox

With `--item <ID>` in place of `--input`, `amend` writes the change drafted on that inbox item
([Inbox](inbox.md)). You pass one of the two, never both. The draft is checked again against
the canon, and the item stays drafted.

Once the change lands, `inbox resolve <ID> --applied` records it. These item states are
refused:

| Code | The item |
|---|---|
| `item_not_drafted` | Has no draft |
| `item_closed` | Is resolved |
| `item_other_canon` | Is for a canon other than DIR's |
| `item_quote_in_draft` | Has a draft that holds a correction's quote |

### The MCP tool

The MCP tool `amend` takes `dir`, the change inline as `change`, and an inbox item's id as
`item`.

### JSON output of `amend`

With `--json`, the result is one object:

| Field | What it holds |
|---|---|
| `dir` | The canon's root, as given |
| `standard` | The standard written, `STD-nn`; `principles` for a canon principle, `canon` for a renumbering |
| `op` | The op's name |
| `rules` | The rules or principles written: `Rn`, `Pn` or `CP-n` |
| `directory` | The standard's directory, relative to the root |
| `from_version` | The version at `HEAD`; `0` for a standard not committed yet |
| `to_version` | The version the working tree now holds |
| `pending` | Whether the change joined an uncommitted version |
| `files` | Every file written, relative to the root |
| `warnings` | Each warning the change was still written with, as `{"code", "live", "line"}` |
| `follow_up` | What is owed once the change is reviewed |
| `others` | Each further standard the change wrote, as `{"standard", "directory", "from_version", "to_version"}`; empty for a change to one standard |

The one warning is `over_budget`: the standard's live rules pass its line in
`[canon.budget]`. `live` is the count of live rules and `line` the budget. The change is still
written.

### Refs

`refs` are cited in the changelog entry and in the rule's `why.md` entry. They go in the new
reason when the change gives one, and in the entry already there otherwise.

A rewording's reason also keeps the refs the rule already records, so you need not restate
them.

### Kind, script and partial

The kind decides which other facts a rule can hold. `script` needs `portable`, and `partial`
needs `local`. The kind is the change's `kind`, or the rule's current one when the change gives
none.

| On `add`, `change` or `merge` | Effect |
|---|---|
| A `kind` is given, changed or restated | Drops the field that kind cannot hold: `script` unless it is `portable`, `partial` unless it is `local` |
| A `script` or `partial` the kind can hold is omitted | Kept as it is |
| A `script` or `partial` the kind can hold is given | Replaces what is there |

Some changes leave facts that lint rejects as incompatible. `amend` then refuses the change as
`canon_invalid`, with the lint's problem, and writes nothing:

- an explicit `script` on a kind other than `portable`, on `add`, `change` or `merge`;
- an explicit `partial` of `true` on a kind other than `local`.

An `editorial` change cannot set `kind` or `script` at all, because it does not bump the
version. It is refused as `invalid_input`; use `op: change` for a versioned amend.

### Merge

`absorbs` lists the rules, each an `Rn` of the same standard, that are retired into `rule`.
The surviving rule is changed as by `change`. Each absorbed rule:

- has its bullet read `*Retired in vN.* Merged into Rn.`;
- has its `checks.md` row read `merged into Rn in vN`;
- gains `merged_into` in its `rules.toml` entry;
- keeps its `why.md` entry.

A merge whose rule or absorbed rules are not live rules of the standard, each named once, is
refused as `merge_invalid`.

### Create a standard

`create` writes a new format 1 standard from `_template/`, at version 1. It takes no
`expect_version`, or `0`; any other value is refused as `invalid_input`.

It needs `slug`, `title` and `summary`. It also takes `intro`, `applies_to`, `tags`, `related`
and `binds`. `rules` is a list of objects, one per rule, with these fields: `cluster`, `text`,
`why`, `topic`, `check`, `kind`, `script`, `partial`, `origin`, `refs` and `exemplar`.

When you omit `standard`, the new id is one above the highest id the canon has used or
retired. A lower id that was never used is not taken for you, but you can name it.

When you give `standard`, it must be a canonical positive id, up to `STD-4294967295`:

| The id | Result |
|---|---|
| Larger than `STD-4294967295` | Refused as `invalid_input` |
| A retired id | Refused as `standard_retired` |
| An id already taken | Refused as `standard_exists` |

Once the largest id is used or retired, a `create` that omits `standard` is refused as
`standard_ids_exhausted`. You can still name an unused lower id.

### Copy a standard from another canon

With `from`, `create` copies a format 1 standard from another canon. `from` is
`{"canon", "rev", "standard"}`:

| Field | What it takes |
|---|---|
| `canon` | The root of the other canon's git checkout, relative to DIR unless absolute |
| `rev` | A commit, branch or tag |
| `standard` | The standard there, `STD-nn` |

`create` reads that standard from git objects at `rev`. It copies the standard to the next
free id, or to the change's own `standard` when given, at version 1.

Only that standard's directory is read, so the read caps apply to it alone.

`slug` (default: the source's), `title` and `summary` override the source's. `rules`, `intro`,
`applies_to`, `tags`, `related` and `binds` are refused with `from` as `invalid_input`: a copy
keeps the source's.

#### What a copy keeps

Every rule keeps its number, its text and its check, literal standard ids and historical
citations included. Each rule becomes `seeded`, with one ref, `<name>@<commit>`: the source's
`[canon] name` and the commit's first 12 characters. The ref is cited in the rule's `why.md`
entry.

The changelog is one `v1` entry, ending `Seeded from <name>@<commit>.`

A rule retired in the source is copied retired. Its bullet and `checks.md` row are stamped
`v1`, and it keeps its number and `merged_into`.

#### Scripts in a copy

The scripts a portable rule names keep their executable bit and run their original program
unchanged. A wrapper, written in `sh`, remaps a source-id `STD-nn §R<digits>` prefix at the
start of a stdout line to the new id. So predicates and other literals in the script stay as
they are.

Such a line is treated as a finding, even when it was ordinary output. Finding labels in any
other form are not remapped, and need the author's review.

The wrapper wraps `.sh` scripts. A source script named `<name>.py` is refused as
`invalid_input`.

### Concurrent edits and foresight answers

A canon's foresight answers live in `foresight.toml` ([format.md
§6.1](../format.md#61-foresighttoml)). An answer can cite a rule. No amendment overwrites the
answers.

An edit (`add`, `change`, `retire`, `merge` or `editorial`) checks the citations in the answers
it uses before it writes the standard's files. When one of those answers changed while it ran,
the edit is refused as `concurrent_edit`.

A directory or a link at `foresight.toml` is not an answers file: it neither refuses an edit
nor is read.

A `create`, ordinary or with `from`, also checks its citations against the answers. It does
not check them again before writing, so a change to `foresight.toml` during it is not refused.
A later `lint` reports any citation it leaves broken.

### How `amend` writes

`amend` builds the result in memory and lints it before it writes. It takes the per-canon
lock whose name hashes the canon root after resolving links and spellings, stored as a
lock file in the data directory ([Settings](settings.md#data-directory-and-permissions)).
Only writers sharing both the resolved canon directory and the data directory contend, so
a second `amend` of the same canon under the same data directory meanwhile is refused as
`concurrent_edit`; writers with different data directories take different lock files and
do not exclude each other.

A refusal before the first write — validation, a version or lock check, or the recheck that
no file changed while the change was prepared — writes nothing.

A failure during a multi-file write rolls back newest first, putting back each file it had
written that still holds what it wrote. A file holding intervening bytes from another writer
holds nothing of this run and is left alone, so the foreign edits survive.

For a file that was missing at the pre-write check, another process can create the path
before `amend` links its new file; when the hard-link attempt itself reports the destination
as occupied, that collision fails with `path_exists`. When the earlier containment check
meets the new path as a link first, the same race fails with `path_link` instead.

When the batch rollback's re-read meets that link, the outer error is `rollback_failed`
with the link failure as its cause. Any of these write failures can follow earlier writes,
which `amend` then tries to roll back.

When this batch rollback succeeds, the original failure code is retained: for example,
`path_exists` when the hard-link attempt reports the new-file destination as occupied,
`concurrent_edit` when a file it replaces changed mid-write, or `io_failed`.

A post-link cleanup failure inside file creation can instead produce `create_undo_failed`;
its nested cleanup may leave the new file or a staged `.canon-*.tmp` file holding this
run's bytes behind even when the batch rollback succeeds.

`rollback_failed` is the outer error used when restoring the batch also fails; it carries
the original write error, cleanup failures, and root-relative paths that may still hold this
run's bytes. For example, cleanup errors on earlier entries can replace an outer
`path_exists` with `rollback_failed`.

### Why `amend` refuses

Each refusal before the first write writes nothing.

#### The change

| Code | Cause |
|---|---|
| `invalid_input` | The change cannot be read, or its fields do not fit the op |
| `unknown_standard`, `unknown_rule` or `unknown_cluster` | The change names a standard, rule or cluster the canon lacks |
| `cluster_required` | An `add` gives no `cluster`, and the standard has clusters |
| `rule_incomplete` | A new rule has no `why` or no `check` |
| `origin_required` | A new rule has no `origin` |
| `check_required` | A new rule has no `kind` |
| `rule_exists` | An `add` names a `rule` that exists |
| `rule_retired` | The rule is retired |
| `rule_number_used` | An `add` names a `rule` at or below the highest number the standard has used |
| `merge_invalid` | A merge's rule or absorbed rules are not live rules of the standard, each named once |

#### Standards and their ids

| Code | Cause |
|---|---|
| `standard_exists` | A `create` names an id that is taken |
| `standard_retired` | A `create` names a retired id |
| `standard_ids_exhausted` | A `create` omits `standard`, and the largest id is used or retired |
| `slug_exists` | A `create`'s slug is taken |
| `source_not_found` | A `from` canon, revision or standard is not there, or the source standard is not format 1 |
| `file_too_large` | A file read is past the read cap, or a created file would pass a cap |

`source_not_found` covers a `from` canon that is not a repository's root. It also covers a
source standard that is not format 1: a file missing, or a `rules.toml` that cannot be read.
Any other failure reading the source keeps its own code, such as `file_too_large` or
`git_failed`.

`file_too_large` is also the refusal for a created or seeded file, the wrapper included, past
the per-file read cap. It also refuses a file that takes the standards directory past the tree
cap. That refusal names the standards root and its total byte limit; a per-file refusal names
the file.

#### Versions

| Code | Cause |
|---|---|
| `version_conflict` | `expect_version` is not the version at `HEAD` |
| `pending_version_invalid` | The working tree holds neither the committed version nor one uncommitted bump |
| `version_exhausted` | The standard or canon principles are at the maximum version and the change requires a bump |

#### The canon

| Code | Cause |
|---|---|
| `canon_invalid` | The result would not lint clean, with each problem; see below |
| `canon_not_found` | DIR holds no `canon.toml` |
| `config_invalid` | DIR's `canon.toml` is not UTF-8, or does not parse |
| `vendored_copy` | DIR's `canon.toml` has no `[canon]`: it is an adopter's |
| `workspace_not_a_checkout` | DIR is not a git checkout with a commit at `HEAD` |
| `format_unsupported` | The canon's format is one this build does not know, or lacks the op; see below |

`canon_invalid` also refuses a change that would leave a `foresight.toml` answer citing a rule
of the amended standard that is retired or gone. The problem names the question and the rule.
A citation already broken before the change is not held against it.

Lint findings outside the amended standard are not held against a change in a format 1
canon. In a format 2 canon, an edit is also refused for an error elsewhere that the canon did
not have before the change.

Its problems can also come from `amend`'s own checks: `rule_removed` (a rule at `HEAD` is
missing from the result), `rule_unretired` (a retired rule is live again) and
`text_not_verbatim` (the rule's text did not land word for word).

`format_unsupported` refuses an op the canon's format does not have ([In a format 2
canon](#in-a-format-2-canon)). It also refuses a change that gives `subgroup`, `realizes` or
`to` in a format 1 canon.

#### While writing

| Code | Cause |
|---|---|
| `concurrent_edit` | Another `amend` sharing both the resolved canon directory and the data directory holds the lock, a file it replaces changed while it ran, or a foresight answer it used changed |
| `path_exists` | The hard-link attempt for a newly added file reported the destination as occupied; earlier writes roll back and the code is kept |
| `create_undo_failed` | Cleaning up a linked new file failed; the error names the new file and any staged `.canon-*.tmp` file that may remain |
| `rollback_failed` | A write failed, and putting back the files failed too; the error carries the original write failure and names the root-relative paths that may differ |

## In a format 2 canon

A canon whose `canon.toml` says `format = 2` ([format.md §9](../format.md#9-format-2)) can
split a standard into parts: the common part, and at most one subgroup per profile key. A
profile key names a kind of repository, such as one that holds Rust source, and the canon's
`vocabulary.toml` lists the keys.

Such a canon takes `add`, `change`, `retire`, `merge` and `editorial` as above, on the part that
holds the rule. Each change also regenerates the standard's `INDEX.md`.

`create`, and the `upkeep` writes, still write format 1, and are refused there as
`format_unsupported`. The ops below are refused the same way in a format 1 canon.

| `op` | Does | Needs | Version |
|---|---|---|---|
| `convert` | Makes a format 1 standard a format 2 one, split into parts along its own *Applies to* | `standard`, `expect_version`, `concern`, `changelog` | One bump |
| `place` | Moves a rule to another part or cluster of its standard | `standard`, `expect_version`, `rule`, `changelog`, and `subgroup` or `cluster` | A bump when the part changes |
| `transfer` | Retires a rule and adds it to another standard | `standard`, `expect_version`, `rule`, `to`, `changelog` | Both standards bump |
| `split` | `rule` keeps `text`; the rule in `rules` takes the rest under a new number | `standard`, `expect_version`, `rule`, `text`, `rules`, `changelog` | One bump |
| `subgroup` | Creates, activates, deprecates or retires a subgroup | `standard`, `expect_version`, `subgroup`, `action`, `changelog` | None |
| `status` | Moves a standard forward: `draft` to `active`, `active` to `deprecated` | `standard`, `expect_version`, `status`, `changelog` | None |
| `principle` | Adds, rewords, moves or retires a canon principle | `action`, `expect_version`, `changelog` | The principles bump |
| `retire-standard` | Retires a standard, recording where each of its rules went | `standard`, `expect_version`, `successors`, `changelog` | Each standard that receives a rule can bump; see [Retire a standard](#retire-a-standard) |
| `renumber` | Gives standards new numbers, once in a canon's life | `map`, `changelog` | Each moved standard bumps once |

Every op here also takes `source`, cited in the changelog entry.

No op marks a rule `changed` unless its words or its part changed. `convert`, `transfer`,
`retire-standard` and `renumber` leave every `changed` as it was. No op ever gives out a number
or an id that was used before.

### Format 2 fields on add, change and retire

- `add` takes `subgroup`, a profile key of the vocabulary that is a subgroup of the standard,
  to add the rule to that part. The default is the common part.
- `add` also takes `realizes`: the rules of the standard (`Rn`) the new rule carries out.
- A subgroup's part takes a `cluster` it does not have yet. The common part's clusters are the
  ones written by hand.
- `retire` takes `to`, a live canon principle (`CP-n`), for a rule that gives way to it. The
  bullet reads `*Retired in vN.* Gave way to CP-n.`, and the rule's `rules.toml` table gains
  `moved_to`. `text` is then not needed.

### A standard's own principles

`add`, `change` and `retire` take `principle` in place of `rule` to write one of the
standard's own principles. Each takes a version and writes the `[Pn]` table.

| Op | `principle` | Also takes |
|---|---|---|
| `add` | `next`, or the next `Pn` | `text`, `refines`, and `subgroup` for the part |
| `change` | An existing `Pn` | `text` and `refines` |
| `retire` | An existing `Pn` | `text`, optional |

`refines` lists the canon principles the standard's principle narrows.

### Convert

`convert` sets `status` and `concern` in the frontmatter. `status` is `active`, or `draft`
when the change says so.

It reads the standard's `## Applies to` section. A list item that opens with a backticked
profile key, or an alias of one, names the rules that profile holds. It names them as rule
numbers, ranges or backticked cluster headings.

| What the profile names | Where it goes |
|---|---|
| Every rule, or none | The profile goes to the frontmatter's `applies` |
| A rule that only this profile names | The rule moves into this profile's subgroup, created from the vocabulary |

A rule moves with its `why.md` entry and its `checks.md` row. A rule also named by
`universal`, by a word that is no profile, or by a second profile stays in the common part.

With no such wording, only the frontmatter changes. `exemplars.md` and the words of *Applies
to* stay as written.

| Code | Cause |
|---|---|
| `already_converted` | The standard has a `status` or an `INDEX.md` |
| `shared_entry` | A `why.md` entry or a `checks.md` row is shared by rules that part ways |

### Place

`place` takes `subgroup` (a subgroup of the standard, or `common`), `cluster` and `realizes`.

A move within one part is recorded as an editorial changelog bullet. A change that moves
nothing is refused as `no_change`.

### Transfer

`transfer` takes `to`, the receiving standard (`STD-nn`). For the receiving standard it also
takes `cluster`, `subgroup` and `realizes`. It takes `text`, `why` and `check` when the rule's
words, reason or gate cell change on the way.

The rule leaves as `*Retired in vN.* Moved to STD-mm §Rk.`, with `moved_to`. It arrives under
the next number of `to`, with `moved_from`, its origin, its refs and its check kind.

A portable rule's script goes with it. If `to` already holds a script of that name, identical
contents succeed, and different contents are refused as `script_conflict`. The result's
`others` holds `to`.

### Split

`split` takes the one new rule in `rules`, with the fields of a `create` rule. The new rule
needs `why`, `check`, `kind` and `origin`, and records `split_from`.

The original is marked `changed`, unless it was added in the version being written.

When a rule is retired, absorbed or transferred, its live-only `split_from` and
`moved_from` are cleared. Any live rules split from it also lose that `split_from`
reference, since its source is no longer live.

### Subgroup

`subgroup` takes `action`: `create`, `activate`, `deprecate` or `retire`. A subgroup moves
only forward; a move back is refused as `status_backward`.

`create` also takes `title`, `status`, `tags` and `binds`:

| Field | Default |
|---|---|
| `title` | The vocabulary profile's title |
| `status` | `active`; `create` takes `draft` or `active` |
| `tags` | The subgroup's key |
| `binds` | The profile's `detect` globs, with no tags |

| Code | Cause |
|---|---|
| `unknown_subgroup` | `create` names a key that is not a profile of the vocabulary; another action names no subgroup of the standard |
| `subgroup_exists` | `create` names a subgroup the standard has |
| `subgroup_not_empty` | `retire` names a subgroup that still holds a live rule |
| `status_backward` | The action would move the subgroup back |

### Status

`status` takes `status`, `active` or `deprecated`. With `deprecated` it also takes
`successor`, a standard (`STD-nn`).

| Code | Cause |
|---|---|
| `status_backward` | The move goes back |
| `status_invalid` | The standard has no `status` |

### Principle

`principle` writes the canon's own principles, in `principles/`. It takes `action`:

| `action` | Takes |
|---|---|
| `add` | `title` and `text`; optionally `before` |
| `reword` | `principle`, and `title` or `text` |
| `move` | `principle`; optionally `before` |
| `retire` | `principle`; optionally `replaced_by`, a list of live principles |

Every action also takes `why`, the reason written to `principles/why.md`.

`expect_version` is the version of `principles/principles.md` at `HEAD`. It is `0` for a canon
with none, whose first `add` creates the files.

The result's `standard` is `principles`, and its `rules` the id written. A new principle takes
the id after the highest ever used or retired.

An `add` is refused as `principle_ids_exhausted`, and writes nothing, when the highest
used or retired id is `CP-4294967295`. This holds even when the request names an explicit id.

| Code | Cause |
|---|---|
| `principle_number_used` | An `add` names an id other than the next one |
| `principle_ids_exhausted` | An `add` finds `CP-4294967295` used or retired, even when it names an explicit id |
| `unknown_principle` | The principle, `before` or a `replaced_by` entry is not there |
| `principle_retired` | The principle, or a `replaced_by` entry, is retired |

### Retire a standard

`retire-standard` takes these fields:

| Field | What it takes |
|---|---|
| `successors` | A map from every `Rn` and `Pn` the standard ever defined to the rules or principles that took it over; an empty list for one that ended |
| `relocated` | A map from a number to where its text went |
| `into` | The standard that takes over as a whole |

The standard's files move to `retired/<directory>/` under the standards path, and
`[canon] retired` gains the entry.

Each live rule named as a successor, by an unversioned citation, gains `moved_from`. Its
standard then takes a version, and `others` lists those standards. A standard that gains
nothing does not bump.

| Code | Cause |
|---|---|
| `rules_map_incomplete` | `successors` misses a number, or names one the standard never had |
| `retired_exists` | `retired/<directory>/` is taken |

### Renumber

`renumber` takes these fields:

| Field | What it takes |
|---|---|
| `map` | Old id to new, such as `{"STD-11": "STD-08"}` |
| `until` | A map from a reissued number to the last version it carried, for a number whose last text is not under `retired/` |
| `clones` | The directory that holds the adopters' clones, relative to DIR unless absolute |

Without `clones`, no adopter is checked. With it, each declared adopter is read from
`<clones>/<name>`, at `origin/<branch>` or `origin/HEAD`, as `status --clones` reads them.

`renumber` does all of this:

- writes `[canon.renumbering]` with the date and the map;
- renames each directory and rules file;
- rewrites the citations of the moved standards in the canon's own text, first pinning an
  unversioned citation of a reissued number to its last version;
- sets each moved standard's version above every version its new number carried, with a
  changelog entry;
- records `until` on the retired entry of each reissued number.

The result's `standard` is `canon`, and `others` lists the moved standards. Every adopter that
cannot be read is named in `follow_up`; without `clones`, that is every declared adopter.

| Code | Cause |
|---|---|
| `renumber_done` | The canon already has `[canon.renumbering]` |
| `renumber_taken` | A new number belongs to a live standard |
| `until_required` | A reissued number's last version is not known |
| `renumber_blocked` | A readable adopter cites a number about to be given out, without a version |

`renumber_blocked` names the first blocking adopter, the standard id and the file, with no line
number. It adds how many more adopter and standard pairs were found.

## Reindex

```sh
canon reindex
canon reindex ../my-canon
canon reindex --standard STD-01
canon reindex --json | jq '.standards[] | select(.status == "written")'
```

`reindex [DIR] [--standard STD-nn]` rewrites the generated `INDEX.md` of a format 2 canon from
its current rules, without an `amend`. Use it when `lint` reports `index_stale`.

It bumps no version, writes no changelog entry and commits nothing, since `INDEX.md` is outside
a standard's tree id ([format.md §9.5](../format.md#95-indexmd)).

DIR is the canon's root, default `.`: a git checkout with a commit at `HEAD`. `--standard`
takes one standard, and reads `std-2` as `STD-02`. Without it, every standard is looked at.

### What `reindex` writes

Each index carries the number of the generator that wrote it. A change to the generator takes
a new number, so `lint` does not report an index an older binary wrote; `reindex` brings it up
to date.

| The `INDEX.md` | What `reindex` does | Status |
|---|---|---|
| Missing, not opening with the generator line, or different from a fresh generation | Writes it | `written` |
| Written by an older generator number | Rewrites it | `written` |
| Already matches | Leaves it untouched | `current` |
| Written by a newer generator number | Leaves it as it is, as `lint` does not compare it | `left` |
| None, in a format 1 canon | Writes nothing: format 1 has no generated index | `none` |

With `--json`, the result is `{"dir", "standards", "files"}`. Each standard is
`{"id", "directory", "status"}`, with the status above. Its `directory` is relative to the
standards directory. `files` lists the paths written, relative to the root.

### How `reindex` writes

Before writing, `reindex` lints the canon as it would then be. It takes the shared per-canon
lock also held by `amend` and upkeep writes (`upkeep keep`, `upkeep close`). The lock name
hashes the canon root after resolving links and spellings, and the lock file lives in the
data directory ([Settings](settings.md#data-directory-and-permissions)).

So only writers sharing both the resolved canon directory and the data directory contend;
writers with different data directories take different lock files and do not exclude each
other. The lock serializes those writers but not independent edits to index files.

Validation refusals and pre-write contention listed under [Why `reindex` refuses](#why-reindex-refuses)
happen before publication, so they write no indexes. There, `concurrent_edit` has two
distinct pre-publication causes: a busy lock — another holder of the shared per-canon
lock, an `amend`, a `reindex`, or an upkeep write sharing both the resolved canon
directory and the data directory — or a local file check finding an index file changed
while the indexes were prepared.

The lock is taken before the format check, so under the same data directory a concurrent
upkeep write can refuse a `reindex` of a format 1 canon with `concurrent_edit` even though
format 1 otherwise writes nothing.

Publication has separate race failures. For an existing index, the guarded replacement
stages the new bytes and compares the current bytes with the version it read just before
renaming; if that comparison finds changed bytes while the path is still a regular file,
the replacement fails with `concurrent_edit`. The comparison and rename are separate
calls, so an edit after the last comparison can still be overwritten.

For an index that
was missing at preflight, another process can create the path before `reindex` links its
new file; when the hard-link attempt itself reports the destination as occupied, that
collision fails with `path_exists`. When the earlier path check meets the new path as a
link first, the same race fails with `path_link` instead.

When the batch rollback's
re-read meets that link, the outer error is `rollback_failed` with the link failure as
its cause. Any of these publication failures can follow earlier
published indexes, which `reindex` then tries to roll back.

A failure while writing makes `reindex` try to roll back this run's writes, newest first.
For a replaced index, rollback restores the prior bytes only when its checks still find
the bytes this run wrote; if a check observes a missing path or different bytes, it does
not write the prior bytes over that state. For a newly created index, it removes the file
only while it still holds this run's bytes.

Edits observed by these checks are therefore
preserved, but the compare and rename are not atomic: an edit after the last comparison
can still be overwritten, including during restoration. The failed file is part of the
rollback when its publish landed before the failure: a rename for a replaced index, a
hard link for a created one.

When this batch rollback succeeds, the original failure code
is retained: for example, `path_exists` when the hard-link attempt reports the new-index
destination as occupied, `concurrent_edit` for a replacement conflict, or `io_failed`.

A post-link cleanup failure inside creation can
instead produce `create_undo_failed`; its nested cleanup may leave a staged file containing
this run's bytes even when the batch rollback succeeds. `rollback_failed` is the outer
error used when restoring the batch also fails; it carries the original write error,
cleanup failures, and root-relative paths that may still hold this run's bytes.

`reindex` is audited as `reindex`. As an MCP tool, `reindex` writes the directory it is given,
relative to the server's working directory, with the access of the user running it.

### Why `reindex` refuses

Each refusal writes nothing.

| Code | Cause |
|---|---|
| `canon_invalid` | A standard it looked at would have an error the canon does not have now |
| `index_invalid` | A standard's `rules.toml` is missing or invalid |
| `layout_invalid` | An `INDEX.md` is not a regular file |
| `unknown_standard` | `--standard` names a standard the canon lacks |
| `concurrent_edit` | Before publication: a busy shared per-canon lock held by another `amend`, `reindex` or upkeep write sharing the canon and data directories, or a pre-write check finding a file changed; publication can also use this code for a replacement conflict |

#### While writing

| Code | Cause |
|---|---|
| `rollback_failed` | A write failed, and putting back the files failed too; the error carries the original write failure and names the root-relative paths that may differ |

## The audit log

Each `amend` writes two lines to `audit.jsonl` in the data directory
([Settings](settings.md#audit-log)). A `started` line comes before it runs and an `outcome`
line after it finishes. The two lines share one id.

| The line that cannot be written | What happens |
|---|---|
| `started` | `amend` runs nothing and fails with `audit_start_failed` |
| `outcome` | `amend` has already run, and succeeds or fails on its own. It then prints a warning on stderr, after its output |
