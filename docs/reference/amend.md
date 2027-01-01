---
type: guide
summary: Command reference for canon amend (format 1 and format 2 operations), including repairing a stale INDEX.md.
reader: "Someone adding, changing or retiring the rules of a canon"
question: "How do I write a change to a canon's rules, what does each change need, and why might amend refuse it?"
created_date: 2026-12-10
updated_date: 2026-12-31
---

# Amend

To change a canon's rules, write the change as a JSON object and pass it to `canon amend`: it
writes the change into every file it touches, for you to review and commit.

A canon is a git repository of versioned rules, grouped into standards; each standard has a
version and a changelog. In a format 2 canon, an `amend` that edits a standard also regenerates
its `INDEX.md`. A canon principle change edits no standard, `retire-standard` moves the retired
standard's index as it is, and `renumber` regenerates only the indexes that exist.

## Contents

- [Amend](#amend-1): write one change to a canon.
- [In a format 2 canon](#in-a-format-2-canon): the ops format 2 adds, and repairing a stale `INDEX.md`.
- [The audit log](#the-audit-log): the two lines each `amend` records.

## Amend

```sh
canon amend --input change.json
canon amend ../my-canon --input add-rule.json --json
cat change.json | canon amend --input -
```

`amend [DIR] --input <FILE>` writes one change to the canon in DIR (default `.`), usually to one
standard. `transfer`, `retire-standard` and `renumber` can write several, and `principle` writes
the canon principles. The change is a JSON object in FILE, or on standard input when FILE is `-`.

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
| `add` | A new rule, numbered one past the standard-wide high-water mark (see [Rule numbering](#rule-numbering)) | `standard`, `expect_version`, `cluster` (when the standard has clusters; in format 2, the part the rule joins), `text`, `why`, `check`, `kind`, `origin`, `changelog` |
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

### Rule numbering

Rule numbers are one standard-wide sequence, not numbered per cluster or per part. The
high-water mark is the highest `Rn` among:

- every rule bullet in the Markdown of every part in the working tree (in format 2, the common
  part and each subgroup);
- the same bullets at `HEAD`; and
- every `[Rn]` table of the standard's `rules.toml` index.

A retired bullet keeps its number in the mark. A `rules.toml` entry with no bullet counts too:
it reserves its number even though `lint` reports it (`index_extra`). The generated `INDEX.md`
is not a source: the mark reads `rules.toml`, not the listing.

An `add` that names no `rule` takes one past the mark. The `cluster` (and, in format 2, the
part) the change names is used only to place the rule after that allocation, so numbers inside
a cluster need not be sequential. When the mark is `R4294967295`, from any of those sources, an
`add` with no `rule` — like a `split`, or a `transfer` into the standard — is refused as
`rule_number_exhausted`.

An explicit `rule` on `add` is judged against the same mark, retired first:

| The named number | Result |
|---|---|
| A retired bullet holds it, in the working tree or at `HEAD` | Refused as `rule_retired` |
| A live bullet holds it, in the working tree or at `HEAD` | Refused as `rule_exists` |
| No bullet holds it, but it is at or below the mark — an index-only reservation in `rules.toml`, or a gap below the highest used | Refused as `rule_number_used` |
| Above the mark | Taken |

The retired check runs first. A retired bullet in either place is refused as `rule_retired`
even when a live bullet holds the same number in the other place. So an uncommitted `retire`
of a rule still live at `HEAD` already makes an explicit `add` of that number `rule_retired`.

At the limit an explicit add keeps its refusal from the table, with no next-free hint: a live
`R1` is `rule_exists`, a retired number is `rule_retired` even if a live bullet also holds it,
and an index-only number at or below `R4294967295` is `rule_number_used`. Below the limit an
index-only number is refused the same way, never `rule_exists`: only a bullet makes a rule exist.

### Versions and pending changes

A normative change is `add`, `change`, `retire` or `merge`. It bumps the standard's version
once per commit. Some format 2 ops bump versions too ([In a format 2
canon](#in-a-format-2-canon)).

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

Once the change lands, `inbox resolve <ID> --applied STD-nn@version` records it. These item
states are refused:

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
| `rules` | The rules or principles written: `Rn`, `Pn` or `CP-n`. Empty for an `editorial` change of `binds` alone, a `convert` that moves no rule, and `subgroup`, `status`, `retire-standard` and `renumber`. A `transfer` lists only the old number |
| `directory` | The standard's directory, relative to the root. For a canon principle it is the principles' directory, for `retire-standard` the directory under `retired/`, and for `renumber` the standards path |
| `from_version` | The version at `HEAD`; `0` for a standard not committed yet, and for `renumber` |
| `to_version` | The version the working tree now holds; `0` for `renumber` |
| `pending` | Whether the change joined an uncommitted version |
| `files` | Every file written or removed, relative to the root |
| `warnings` | Each warning the change was still written with, as `{"code", "live", "line"}` |
| `follow_up` | What is owed once the change is reviewed |
| `others` | Each further standard the change wrote, as `{"standard", "directory", "from_version", "to_version"}`; empty for a change to one standard |

The one warning is `over_budget`: the standard's live rules pass its line in
`[canon.budget]`. `live` is the count of live rules and `line` the budget. The change is still
written. Only the standard the result names is checked, so a `transfer` does not warn for the
standard that takes the rule.

### Refs

On `add`, `change`, `merge` and `editorial`, `refs` are cited in the changelog entry and in the
rule's `why.md` entry:

- `add` cites them in the new reason;
- the other ops cite them in the first line of the entry already there, and also in any reason the
  change gives.

A rewording's reason also keeps the refs the rule already records, so you need not restate
them.

The `refs` of a rule in `rules` (`create` and `split`) are cited in its `why.md` entry, not in
the changelog.

### Kind, script and partial

The kind decides which other facts a rule can hold. `script` needs `portable`, and `partial`
needs `local`. The kind is the change's `kind`, or the rule's current one when the change gives
none. A `portable` rule must also name a `script` under the standard's `checks/`, or the change
is refused as `canon_invalid`. `amend` takes no script content, so the file must already be
there, except where `create` with `from` or `transfer` copies it.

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
refused as `merge_invalid`. So is one that absorbs nothing, or, in format 2, a rule from
another part than `rule`.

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

`create` works differently. It writes the new standard into a `.STD-nn-<slug>.amend` directory
beside the others, then renames it into place. A failure removes that directory, or the renamed
one, and is `rollback_failed` when the removal fails. A directory already at the staging name is
refused as `path_exists` and left as it is. The rest of this section describes the other ops.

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

A post-link cleanup failure inside file creation can instead produce `create_undo_failed`.
The batch rollback then removes the new file if it still holds this run's bytes, but a staged
`.canon-*.tmp` file holding them may stay behind even when that rollback succeeds.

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
| `cluster_required` | An `add` gives no `cluster`, and the standard (in format 2, the part) has clusters |
| `rule_incomplete` | A new rule has no `why` or no `check` |
| `origin_required` | A new rule has no `origin` |
| `check_required` | A new rule has no `kind` |
| `rule_retired` | An `add` names a `rule` a retired bullet holds, in the working tree or at `HEAD` (checked before `rule_exists`); also, another op names a retired rule |
| `rule_exists` | An `add` names a `rule` a live bullet holds, in the working tree or at `HEAD`, with no retired bullet holding it |
| `rule_number_used` | An `add` names a `rule` at or below the standard-wide high-water mark that no bullet holds — held only in the `rules.toml` index, or a gap below the highest used (see [Rule numbering](#rule-numbering)) |
| `rule_number_exhausted` | An `add` without a `rule`, a `split`, or a `transfer` into the standard needs a new number after `R4294967295` is used, retired, at `HEAD`, or held only in the `rules.toml` index |
| `merge_invalid` | A merge's rule or absorbed rules are not live rules of the standard, each named once; it absorbs nothing; or they are in different parts |

#### Standards and their ids

| Code | Cause |
|---|---|
| `standard_exists` | A `create` names an id that is taken |
| `standard_retired` | The change names a retired standard id |
| `standard_ids_exhausted` | A `create` omits `standard`, and the largest id is used or retired |
| `slug_exists` | A `create`'s slug is taken |
| `source_not_found` | A `from` canon, revision or standard is not there, or the source is not format 1 |
| `file_too_large` | A file read is past the read cap, or a created file would pass a cap |

`source_not_found` covers a `from` canon that is not a repository's root. It also covers a
source that is not format 1: a canon whose `canon.toml` says `format = 2`, or a standard with a
file missing or a `rules.toml` that cannot be read. Any other failure reading the source keeps
its own code, such as `file_too_large` or `git_failed`.

`file_too_large` is also the refusal for a created or seeded file, the wrapper included, past
the per-file read cap. It also refuses a file that takes the standards directory past the tree
cap. That refusal names the standards root and its total byte limit; a per-file refusal names
the file.

#### Versions

| Code | Cause |
|---|---|
| `version_conflict` | `expect_version` is not the version at `HEAD` |
| `pending_version_invalid` | The working tree holds neither the committed version nor one uncommitted bump, or a standard `renumber` would move holds one uncommitted bump |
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

Lint findings outside the amended standard are not held against a change in a format 1
canon. In a format 2 canon, an edit is also refused for an error elsewhere that the canon did
not have before the change. One error inside the amended standard is excepted: once it holds
`P4294967295`, the `rule_gap` it already has among its principles does not refuse a `change`
or `retire` of one of them. Amend reads that from the lint's record of a principle-number gap,
not from the wording of the `rule_gap` sentence, and the code stays `rule_gap`. `lint` still
reports it. A rule-number gap, and a principle-number gap the edit itself introduces, still
refuse publication.

Its problems can also come from `amend`'s own checks: `rule_removed` (a rule at `HEAD` is
missing from the result), `rule_unretired` (a retired rule is live again) and
`text_not_verbatim` (the rule's text did not land word for word).

`format_unsupported` refuses an op the canon's format does not have ([In a format 2
canon](#in-a-format-2-canon)). It also refuses a change that gives `subgroup`, `realizes` or
`to` in a format 1 canon.

#### While writing

| Code | Cause |
|---|---|
| `concurrent_edit` | Another writer sharing both the resolved canon directory and the data directory holds the lock, a file it replaces changed while it ran, or a `create`'s target directory appeared |
| `path_exists` | A `create`'s staging directory is already there, or the hard-link attempt for a newly added file reported the destination as occupied; earlier writes roll back and the code is kept when that rollback succeeds, otherwise the outer error is `rollback_failed` |
| `create_undo_failed` | Cleaning up a linked new file failed; the error names the new file and any staged `.canon-*.tmp` file that may remain |
| `rollback_failed` | A write failed, and putting back the files failed too; the error carries the original write failure and names the root-relative paths that may differ |

## In a format 2 canon

A canon whose `canon.toml` says `format = 2` ([format.md §9](../format.md#9-format-2)) can
split a standard into parts: the common part, and at most one subgroup per profile key. A
profile key names a kind of repository, such as one that holds Rust source, and the canon's
`vocabulary.toml` lists the keys.

Such a canon takes `add`, `change`, `retire`, `merge` and `editorial` as above, on the part that
holds the rule. Each change also regenerates the standard's `INDEX.md`.

`create` still writes format 1, and is refused there as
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

Every op here also takes `source`, cited in the changelog entry. `retire-standard` writes its
entry, `source` included, only to the standards that take a version. When none does, neither is
recorded.

`convert`, `transfer`, `retire-standard` and `renumber` leave every existing `changed` as it
was. `place` sets it only when the part changes, and `split` on the rule it splits. `change` and
`merge` set it even when the text is restated as it was. A rule added in the version being
written is not marked. No op gives out a rule number or a principle id that was used before.
`renumber` alone can give a retired standard's number to another standard ([format.md
§9.6](../format.md#96-canon)).

### Format 2 fields on add, change and retire

- `add` takes `subgroup`, a profile key of the vocabulary that is a subgroup of the standard,
  to add the rule to that part. The default is the common part.
- `add` also takes `realizes`: the rules of the standard (`Rn`) the new rule carries out.
- A subgroup's part takes a `cluster` it does not have yet. In the common part, `add` takes only
  a cluster already there (`place` can create one).
- `retire` takes `to`, a live canon principle (`CP-n`), for a rule that gives way to it. The
  bullet reads `*Retired in vN.* Gave way to CP-n.`, and the rule's `rules.toml` table gains
  `moved_to`. `text` is then not needed; one given anyway replaces `Gave way to CP-n.` in the
  bullet.

### A standard's own principles

`add`, `change` and `retire` take `principle` in place of `rule` to write one of the
standard's own principles. Each takes a version and writes the `[Pn]` table.

| Op | `principle` | Also takes |
|---|---|---|
| `add` | `next`, or the next `Pn` | `text`, `refines`, and `subgroup` for the part |
| `change` | An existing `Pn` | `text` and `refines` |
| `retire` | An existing `Pn` | `text`, optional |

`refines` lists the canon principles the standard's principle narrows.

Once a standard has used `P4294967295`, an `add` is refused as `principle_number_exhausted`,
and writes nothing, even when it names a `principle`. `change` and `retire` take no new number
and still run.

### Convert

`convert` sets `status` and `concern` in the frontmatter. `status` is `active`, or `draft`
when the change says so.

It reads the standard's `## Applies to` section. A list item or paragraph that opens with a
backticked profile key, or an alias of one, names the rules that profile holds. It names them
as rule numbers, ranges or backticked cluster headings.

| What the profile names | Where it goes |
|---|---|
| Every rule, or none | The profile goes to the frontmatter's `applies` |
| A rule that only this profile names | The rule moves into this profile's subgroup, created from the vocabulary |

A rule moves with its `why.md` entry and its `checks.md` row. A rule also named by
`universal`, by a word that is no profile, or by a second profile stays in the common part.

With no such wording, no rule moves: `convert` writes the frontmatter, the changelog entry and
`INDEX.md`. The existing `exemplars.md` and the words of *Applies to* stay as written.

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
needs `why`, `check`, `kind` and `origin`, and records `split_from`. Its `topic` and `exemplar`
are accepted but not written.

The original is marked `changed`, unless it was added in the version being written.

When a rule is retired, absorbed or transferred, its live-only `split_from` and
`moved_from` are cleared. Any live rules split from it also lose that `split_from`
reference, since its source is no longer live.

### Subgroup

`subgroup` takes `action`: `create`, `activate`, `deprecate` or `retire`. A subgroup moves
only forward; a move back is refused as `status_backward`.

The `create` action also takes `title`, `status`, `tags` and `binds`:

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
| `status_backward` | The action would not move the subgroup forward |

### Status

`status` takes `status`, `active` or `deprecated`. With `deprecated` it also takes
`successor`, a standard (`STD-nn`).

| Code | Cause |
|---|---|
| `status_backward` | The move is not `draft` to `active` or `active` to `deprecated` |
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
| `retired_exists` | A file to be moved is already there under `retired/<directory>/`, or is not a regular file |

### Renumber

`renumber` takes these fields:

| Field | What it takes |
|---|---|
| `map` | Old id to new, such as `{"STD-11": "STD-08"}` |
| `until` | A map from a reissued number to the last version it carried (at least `1`), for a number whose last text is not under `retired/` |
| `clones` | The directory that holds the adopters' clones, relative to DIR unless absolute |

Without `clones`, no adopter is checked. With it, each declared adopter is read from
`<clones>/<name>`, at `origin/<branch>` or `origin/HEAD`, as `status --clones` reads them.

A moved standard must not hold an uncommitted version bump; commit or revert it before
renumbering, or `renumber` refuses as `pending_version_invalid`.

`renumber` does all of this:

- writes `[canon.renumbering]` with the date and the map;
- renames each directory and rules file;
- rewrites the citations of the moved standards in the Markdown files
  under the standards path (changelogs and `retired/` excepted), first pinning an unversioned
  citation of a reissued number to its last version;
- retargets `moved_to`, `moved_from` and the retired entries, and renames `[canon.budget]`
  lines;
- sets each moved standard's version above its old one and every version its new number
  carried, with a changelog entry;
- records `until` on the retired entry of each reissued number.

Commit the renumbering before you amend a moved standard again: until then its version is
refused as `pending_version_invalid`.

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

### Repairing a stale `INDEX.md`

When `lint` reports `index_stale` on a format 2 standard (after a hand edit or an older
generator), repair it with an `editorial` `canon amend` on that standard. It regenerates the
standard's `INDEX.md` from its current rules and `rules.toml`, with no version bump.

`editorial` requires at least one field to be supplied (otherwise it refuses with
`invalid_input`), so restate an existing field such as `binds` (or, with `rule`, that rule's
current `text`, `why`, `check` or `exemplar`):

```json
{
  "op": "editorial",
  "standard": "STD-02",
  "expect_version": 2,
  "binds": { "tags": [], "globs": ["src/**"] },
  "changelog": "Regenerate stale INDEX.md."
}
```

Run `canon amend --input change.json`. It rewrites `INDEX.md`, appends an editorial bullet to
`CHANGELOG.md`, and commits nothing. It leaves the standard's version unchanged and normalizes
any restated field (for example, omitting an empty `tags: []` line under `binds`). Run
`canon lint` afterward, review `git diff`, and commit only when approved.

## The audit log

Each `amend` writes two lines to `audit.jsonl` in the data directory
([Settings](settings.md#audit-log)). A `started` line comes before it runs and an `outcome`
line after it finishes. The two lines share one id. A command line refused before `amend`
starts, such as one with neither `--input` nor `--item`, writes neither.

| The line that cannot be written | What happens |
|---|---|
| `started` | `amend` runs nothing and fails with `audit_start_failed` |
| `outcome` | `amend` has already run, and succeeds or fails on its own. The CLI then prints a warning on stderr, after its output. The MCP tool adds it to a successful result's `audit_warnings` (leaving `warnings` strictly typed warning objects) and only logs it on a failure |
