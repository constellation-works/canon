---
type: guide
summary: Command reference for canon upkeep, canon health and canon foresight.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Upkeep, health and foresight

## Upkeep

```sh
canon upkeep
canon upkeep --clones .. --json
canon upkeep keep 'STD-01 §R2' --reason 'still argued in reviews'
canon upkeep close
```

`upkeep [DIR] [--rev <REV>] [--clones <DIR>]` lists the candidates of an
upkeep pass (design §8.2). It reads the canon from git objects at `--rev`
(default `HEAD`), as `status` does, and each `[[canon.adopter]]` from its
clone `<clones>/<name>` at `origin/<branch>`, also from git objects. It
writes nothing, is not audited and exits 0.

Each kind is listed in order:

- `unused`: `review` rules with no signal since the last pass.
- `unproven`: `seeded` or `unrecorded` rules with no signal ever.
- `contested`: deviations in two or more adopters, or two or more `open`
  or `drafted` gaps.
- `overlapping`: pairs of live rules that overlap in wording or are cited
  together.
- `missed`: `review` rules with a miss filed since the last pass and not
  rejected.

A kind is computed only when every source it reads is present: the inbox
for `missed`, and the inbox and the adopters for `unused`, `unproven` and
`contested`. Otherwise the kind is `not computed`, never empty. The inbox
is read as `inbox list --all` reads it: from the built-in store by default,
or from the command named in `config.toml`; a failed read fails the pass with
the same code as `inbox list`, such as `inbox_backend_failed`. The adopters
are absent without `--clones`.

A signal is evidence that a rule was used:

- a citation `STD-nn §Rn` in an adopter's tracked text, outside its
  vendored copy and its `canon.toml`, which counts whenever present;
- a citation in its commit messages, which counts when committed after the
  last pass;
- an inbox item naming the rule, a gap, miss or correction in any state,
  which counts when filed after the last pass;
- a declared deviation.

A rule kept with `upkeep keep` is left out of every kind while every signal
naming it is older than the day it was kept. A tree citation is dated by
its file's last change, and a deviation by the first commit whose
`canon.toml` holds it, at any version. A file whose date cannot be read
is undated, so old. An adopter that cannot be read is listed with its
reason, as in `status`, and the pass counts the others; an `[adopt] path`
that is no plain path beneath its root makes it `unreadable` with
`adopt_path_invalid`.

`overlapping` pairs live rules in two ways:

- **By wording.** The rules share at least a quarter of the words either
  holds, and at least 3 words. Words are compared lower-cased, without
  code spans, citations, words of two letters or fewer, or the
  requirement keywords and common function words.
- **By citation.** The rules are cited together in at least half the
  adopters' commit messages that cite either, and in at least 3. Without
  `--clones` these pairs are left out, and `missing` says `adopters`.

A pair found both ways is listed once, by wording.

The notice gives the commit, the count of candidates, the changes since
the last pass, the kinds not computed, and the inbox rows that could not
be read. With `--json`, the result is
`{"dir", "commit", "since", "changes", "unread", "inbox_bad", "kinds"}`:

- `since` and `changes` are `status`'s: the last commit that changed
  `<path>/UPKEEP.md` and the version bumps since it.
- Each unread adopter is `{"name", "reason", "error"}`.
- `inbox_bad` counts the inbox rows that could not be read, left out of
  the signals; `inbox list` shows them.
- Each kind is `{"kind", "computed", "missing", "candidates"}`. `missing`
  lists the absent sources: `adopters`.
- A rule candidate is `{"rule", "check", "origin"}`.
- A pair is `{"first", "second", "by", "shared", "union"}`. `by` is
  `wording`, counting words, or `citation`, counting commit messages.

`upkeep keep <RULE> [DIR] --reason <WHY>` writes `kept = { date, reason }`
on one live rule in the working tree's `rules.toml`, in the canon whose
`canon.toml` is in DIR. `RULE` is one argument, `STD-nn §Rn`, with the `§`
optional and the case ignored. It runs under `amend`'s lock, so the two
never interleave, commits nothing, changes no version and is audited.
Keeping a rule again replaces its `kept` (`replaced` in the result). It is
refused with:

- `invalid_input` (exit 2) for an empty reason or one holding an
  embedded line break (LF or CR), or a `RULE` that names no rule;
- `unknown_standard` or `unknown_rule` (exit 1);
- `rule_retired` (exit 1) for a retired rule;
- `rules_invalid` (exit 1) for a `rules.toml` that does not parse.

With `--json`: `{"dir", "rule", "date", "reason", "replaced", "file"}`.

`upkeep close [DIR]` appends one line to `<path>/UPKEEP.md` in the working
tree, creating the file under a `# Upkeep passes` heading. It commits
nothing and is audited. The line is:

```text
- 2026-12-05 · 23 changes · retired 2 · merged 1 · gated 3 · kept 4
```

It counts the changes between the last pass, the last commit that changed
`UPKEEP.md`, and the working tree, so the line can be committed with the
pass's amends; that commit marks the pass. Closing again before that
commit replaces the uncommitted line, so a pass gets one line; any other
uncommitted change to `UPKEEP.md` is refused (`upkeep_uncommitted`, exit
1).

- `changes` is the version bumps.
- `retired` and `merged` are the rules retired since, with `merged_into`
  for `merged`.
- `gated` is the `review` rules now `portable` or `local`.
- `kept` is the rules whose `kept` changed.

With `--json`: `{"dir", "file", "line", "changes", "retired", "merged",
"gated", "kept"}`.

A shallow clone is refused (`shallow_clone`): its history stops at the
graft, so the last pass cannot be found. Both writes refuse a directory
with no `canon.toml` (`canon_not_found`), and another amend or upkeep write
of the same canon running (`concurrent_edit`). As MCP tools, the pass is
`upkeep`, which reads only, and the writes are `upkeep_keep` and
`upkeep_close`, each taking the subcommand's arguments as JSON fields.

## Health

```sh
canon health
canon health ../my-canon --rev HEAD --clones ..
canon health --json | jq '.readings[] | select(.available | not)'
```

`health [DIR] [--rev <REV>] [--clones <DIR>]` reports the readings that
say whether the canon is governing (design §10). It reads the canon from
git objects at `--rev` (default `HEAD`), as `status` does, the inbox from
the local store, and each `[[canon.adopter]]` from its clone
`<clones>/<name>` at `origin/<branch>`. It writes nothing, creates no
store, is not audited and exits 0. Only a canon it cannot read fails it,
with `status`'s codes.

The readings, in order:

- `rules`: live and retired rules per standard, against its
  `[canon.budget]` line; `over` when the live rules pass it. A standard
  with no line has `budget: null`.
- `coverage`: each standard's live rules by check: `portable`, `local`,
  `local` with `partial = true`, and `review`. Its part `per_adopter`
  gives, per adopter, its adopted standards' live rules: `portable`,
  `review`, and `local` rules `gated` by a key in its `[adopt.gates]`,
  gated but `partial`, or `ungated`. A gate that names no live rule is
  listed in `stale`. An adopter that cannot be read is listed with
  `status`'s reason.
- `origins`: the live rules by origin.
- `corrections`: corrections per repository (the `repo` filed with), in
  every state: the total, and per ISO week (UTC) over the last 12 weeks.
- `inbox_by_rule`: gaps and misses per rule and kind, by state; and for
  `applied` items, the days from filing to the date of the version that
  answered, from the standard's `CHANGELOG.md` entry `- vN (YYYY-MM-DD)`.
  An item whose version has no dated entry is counted as `undated`, and
  one whose version is dated before it was filed as `early`; neither is in
  the median or the maximum. For each kind, `answered`, `undated` and
  `early` add up to its `applied` items. The median is the lower middle of an even
  count.
- `rule_changes`: rules added, changed, merged and retired per month.
  Every month that holds an event is listed. The months from the earliest
  event, or 119 months before the current one if that is later, through
  the current month are listed even when empty, so a date far from today
  keeps its count without a run of empty months. A change is each
  distinct version of a rule's `changed` across the history of its
  `rules.toml`, so a rule changed twice counts twice. The history walks
  both sides of every merge. It does not follow renames: a standard's
  history starts at its directory's current name. A merged rule is not
  also counted as retired. A rule added on an unknown date is counted in
  `unknown_added`, and a date that is not a calendar `YYYY-MM-DD` in
  `undated`, in no month.
- `upkeep`: `status`'s count of changes since the last pass, and its part
  `last`, the last line of `UPKEEP.md` parsed.
- `foresight`: the shipped questions, those `foresight.toml` answers, and
  the ids of the rest.

A reading whose source is missing is unavailable, with a reason, and
carries no values: never a zero.

| Reading | Reason | Source missing |
|---|---|---|
| `coverage.per_adopter` | `no_clones` | no `--clones` |
| `corrections`, `inbox_by_rule` | `inbox_unused` | no inbox: no `[inbox]` command and no store in the data directory |
| `corrections`, `inbox_by_rule` | the store's or the command's code | an inbox that cannot be read |
| `rule_changes` | `shallow_clone` | a history that stops at a graft |
| `rule_changes` | git's code | a history git cannot read |
| `upkeep.last` | `no_pass` | no `UPKEEP.md` at the commit |
| `upkeep.last` | `upkeep_line_invalid` | a last line that is not a pass |
| `foresight` | `no_foresight` | no `foresight.toml` at the commit |
| `foresight` | `foresight_invalid` | a `foresight.toml` that does not parse |

An inbox that exists but holds no item for this canon is read: its
readings are a measured zero. With an `[inbox]` command configured, the
items are the command's.

With `--json`, the result is `{"dir", "commit", "inbox_bad", "readings"}`.
Each reading is `{"reading", "available", "reason", ...values}`, and each
part (`coverage.per_adopter`, `upkeep.last`) is `{"available", "reason",
...values}`;
`inbox_bad` counts the inbox rows that could not be read, and is `null`
when the inbox was not. As an MCP tool, `health` reads only and takes
`{dir, rev, clones}`.

## Foresight

```sh
canon foresight
canon foresight ../my-canon
canon foresight --json | jq '.questions[] | select(.answer == "unanswered")'
```

`foresight [DIR]` lists every foresight question the tool asks, in topic order (a question
merged into another is not listed), with the
canon's answer from the `foresight.toml` beside its standards (format.md §6.1): one row per
question with its id, the answer (`rule`, `not_applicable`, `accepted` or `unanswered`), the
rules or the reason, and the question. A notice on stderr counts the unanswered questions. It
exits 0 whatever is answered; a canon with no `foresight.toml` answers nothing. With `--json`,
the result is `{"dir", "questions", "answered", "unanswered"}`, each question
`{"id", "topic", "text", "answer", "rules", "reason"}`, with `rules` empty and `reason` `null`
where the answer has none. It reads the working tree only. A malformed `foresight.toml`, or
one that is a directory or a link, fails with `foresight_invalid` and lists nothing; a directory
with no `canon.toml`, or one whose `canon.toml` declares no `[canon]`, fails with
`canon_not_found`; a `canon.toml` that is not UTF-8 or does not parse fails with the code `lint`
reports for it (`config_invalid` or `format_unsupported`); and a `path` that names no directory
fails with `layout_missing`, so a mistyped path is not read as a canon that answers nothing. A
`foresight.toml` past the read cap fails with `file_too_large`, as in `lint`. That a rule answer
names a live rule is `canon lint`'s check, not this command's. Each question asks what the owner
has decided and offers no rule text. As an MCP tool, `foresight` reads the directory it is
given, relative to the server's working directory, with the access of the user running it.
