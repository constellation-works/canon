---
type: guide
summary: Command reference for canon upkeep, canon health and canon foresight.
reader: "The owner of a canon, keeping it small, governing and ready for what is coming"
question: "How do I find rules worth retiring or merging, see whether the canon is governing, and track the foresight questions it has answered?"
created_date: 2026-12-10
updated_date: 2026-12-25
---

# Upkeep, health and foresight

Run `canon upkeep` to list the rules worth a second look in an upkeep pass, `canon health` to
read whether the canon is governing, and `canon foresight` to see which foresight questions
the canon has answered.

An upkeep pass is the owner's review of a canon's rules, to keep it small
([design §8.2](../design/0-canon/2_design.md#82-the-upkeep-pass)). Each pass ends with a line
in `<path>/UPKEEP.md`, where `<path>` is the canon's standards directory. An adopter is a
repository that follows some of the canon's standards; the canon lists each one as a
`[[canon.adopter]]`.

## Contents

- [Upkeep](#upkeep): list the candidates of a pass, keep a rule, and close the pass.
- [Health](#health): the readings that say whether the canon is governing.
- [Foresight](#foresight): the foresight questions and the canon's answers.

## Upkeep

```sh
canon upkeep
canon upkeep --clones .. --json
canon upkeep keep 'STD-01 §R2' --reason 'still argued in reviews'
canon upkeep close
```

A pass has three steps:

1. `upkeep` lists the candidates: rules that may be unused, unproven, contested, overlapping or
   missed.
2. For each one, you retire, merge or gate it with [`canon amend`](amend.md#amend), or keep it
   with `upkeep keep`.
3. `upkeep close` appends the pass's line to `UPKEEP.md`. Commit it with the pass's amends.

### List the candidates

`upkeep [DIR] [--rev <REV>] [--clones <DIR>]` lists the candidates of a pass. It reads
the canon from git objects at `--rev` (default `HEAD`), as `status` does.

With `--clones`, it reads each `[[canon.adopter]]` from its clone `<clones>/<name>` at
`origin/<branch>`, also from git objects. Without it, the adopters are absent.

The list writes nothing, is not audited and exits 0.

Each kind is listed in this order:

| Kind | The candidates |
|---|---|
| `unused` | `review` rules with no signal since the last pass |
| `unproven` | `seeded` or `unrecorded` rules with no signal ever |
| `contested` | Rules with deviations in two or more adopters, or two or more `open` or `drafted` gaps |
| `overlapping` | Pairs of live rules that overlap in wording or are cited together |
| `missed` | `review` rules with a miss filed since the last pass and not rejected |

A signal is evidence that a rule was used; see [Signals](#signals).

### Kinds not computed

A kind is computed only when every source it reads is present: the inbox for `missed`, and
the inbox and the adopters for `unused`, `unproven` and `contested`. Otherwise the kind is
`not computed`, never empty.

The inbox is always read, so in practice a kind is not computed only when `--clones` is
missing. The inbox is read as `inbox list --all` reads it: from the built-in store by default,
or from the command named in `config.toml`. A store that does not exist reads as an empty
inbox.

A failed inbox read fails the pass, with the same code as `inbox list`, such as
`inbox_backend_failed`.

### Keep a rule

`upkeep keep <RULE> [DIR] --reason <WHY>` writes `kept = { date, reason }` on one live rule in
the working tree's `rules.toml`. The canon is the one whose `canon.toml` is in DIR.

`RULE` is one argument, `STD-nn §Rn`. The `§` is optional, case is ignored, and a one-digit id
reads as two digits: `std-7 r4` is `STD-07 §R4`. The id and the rule need a space or a `§`
between them.

`keep` commits nothing, changes no version and is audited. Keeping a rule again replaces its
`kept`, and the result's `replaced` is `true`.

A kept rule is left out of every kind while every signal naming it is older than the day it
was kept.

With `--json`, the result is `{"dir", "rule", "date", "reason", "replaced", "file"}`.

### Close the pass

`upkeep close [DIR]` appends one line to `<path>/UPKEEP.md` in the working tree. It creates the
file under a `# Upkeep passes` heading when it is missing. It commits nothing and is audited.
The line is:

```text
- 2026-12-05 · 23 changes · retired 2 · merged 1 · gated 3 · kept 4
```

The line counts the changes between the last pass and the working tree. The last pass is the
last commit that changed `UPKEEP.md`. So you can commit the line with the pass's amends, and
that commit marks the pass.

| Count | What it counts |
|---|---|
| `changes` | The version bumps |
| `retired` | The rules retired since, without a merge |
| `merged` | The rules retired since with `merged_into` |
| `gated` | The `review` rules now `portable` or `local` |
| `kept` | The rules whose `kept` changed |

Closing again before that commit replaces the uncommitted line, so a pass gets one line. Any
other uncommitted change to `UPKEEP.md` is refused as `upkeep_uncommitted`.

With `--json`, the result is
`{"dir", "file", "line", "changes", "retired", "merged", "gated", "kept"}`.

### Writes and the MCP tools

`keep` and `close` write the working tree. They run under `amend`'s per-canon lock, whose
name hashes the resolved canon directory and whose lock file lives in the data directory
([Settings](settings.md#data-directory-and-permissions)). An `amend` and an upkeep write
contend only when they share both the resolved canon directory and the data directory,
and then they never interleave; writers with different data directories take different
lock files and do not exclude each other.

As MCP tools, the pass is `upkeep`, which reads only. The writes are `upkeep_keep` and
`upkeep_close`. Each takes the subcommand's arguments as JSON fields.

### Signals

A signal is evidence that a rule was used:

| Signal | When it counts | Dated by |
|---|---|---|
| A citation `STD-nn §Rn` in an adopter's tracked text, outside its vendored copy and its `canon.toml` | Whenever present | Its file's last change |
| A citation in an adopter's commit messages | When committed after the last pass | The commit |
| An inbox item naming the rule: a gap, miss or correction, in any state | When filed after the last pass | Its filing |
| A declared deviation | Whenever present | The first commit whose `canon.toml` holds it, at any version |

A file whose date cannot be read is undated, and so counts as old.

An adopter that cannot be read is listed with its reason, as in `status`, and the pass counts
the others. An `[adopt] path` that is no plain path beneath the adopter's root makes it
`unreadable`, with `adopt_path_invalid`.

### Overlapping rules

`overlapping` pairs live rules in two ways:

| Way | The rule |
|---|---|
| By wording | The rules share at least a quarter of the words either holds, and at least 3 words |
| By citation | The rules are cited together in at least half the adopters' commit messages that cite either, and in at least 3 |

Words are compared lower-cased. Code spans, citations, words of two letters or fewer, the
requirement keywords and common function words are left out.

Without `--clones`, the pairs by citation are left out, and `missing` says `adopters`. A pair
found both ways is listed once, by wording.

### Output of the pass

The notice gives the commit, the count of candidates and the count of changes since the last
pass. It adds the kinds not computed and the inbox rows that could not be read, when there are
any.

With `--json`, the result is
`{"dir", "commit", "since", "changes", "unread", "inbox_bad", "kinds"}`:

| Field | What it holds |
|---|---|
| `since` | The last commit that changed `<path>/UPKEEP.md`, as `status` gives it |
| `changes` | The version bumps since it, as `status` gives them; `null` in a shallow clone |
| `unread` | Each adopter not read, as `{"name", "reason", "error"}`; `error` is the reader's code for an unreadable one, else `null` |
| `inbox_bad` | How many inbox rows could not be read; they are left out of the signals, and `inbox list` shows them |
| `kinds` | Each kind, as `{"kind", "computed", "missing", "candidates"}`; `missing` lists the absent sources, `adopters` |

A rule candidate is `{"rule", "check", "origin"}`. A pair is
`{"first", "second", "by", "shared", "union"}`: `by` is `wording`, counting words, or
`citation`, counting commit messages.

### Why `upkeep` refuses

| Code | Command | Cause |
|---|---|---|
| `invalid_input` | `keep` | The reason is empty or holds an embedded line break (LF or CR), or `RULE` names no rule |
| `unknown_standard` or `unknown_rule` | `keep` | The canon lacks the standard or the rule |
| `rule_retired` | `keep` | The rule is retired |
| `rules_invalid` | `keep` | The standard's `rules.toml` does not parse |
| `upkeep_uncommitted` | `close` | `UPKEEP.md` holds an uncommitted change other than this pass's line |
| `shallow_clone` | `close` | The checkout is a shallow clone: its history stops at the graft, so the last pass cannot be found |
| `canon_not_found` | `keep`, `close` | DIR holds no `canon.toml` |
| `vendored_copy` | `keep`, `close` | DIR's `canon.toml` has no `[canon]` |
| `format_unsupported` | `keep`, `close` | The canon is format 2: the upkeep writes write format 1 only |
| `concurrent_edit` | `keep`, `close` | Another `amend` or upkeep write sharing both the resolved canon directory and the data directory holds the lock |

`invalid_input` exits 2. The other refusals of `keep`, and `upkeep_uncommitted` and
`canon_not_found`, exit 1.

In a shallow clone the pass itself does not refuse: its `changes` is `null`, and the notice says
the changes since the last pass are unknown.

## Health

```sh
canon health
canon health ../my-canon --rev HEAD --clones ..
canon health --json | jq '.readings[] | select(.available | not)'
```

`health [DIR] [--rev <REV>] [--clones <DIR>]` reports the readings that say whether the canon
is governing ([design §10](../design/0-canon/2_design.md#10-status-and-health)).

It reads the canon from git objects at `--rev` (default `HEAD`), as `status` does. It reads
the inbox from the command named in `config.toml`, or else from the local store. With
`--clones`, it reads each `[[canon.adopter]]` from its clone `<clones>/<name>` at
`origin/<branch>`.

`health` writes nothing, creates no store, is not audited and exits 0. Only a canon it cannot
read fails it, with `status`'s codes.

### The readings

The readings come in this order:

| Reading | What it gives |
|---|---|
| `rules` | Live and retired rules per standard, against its `[canon.budget]` line; `over` when the live rules pass it. A standard with no line has `budget: null` |
| `coverage` | Each standard's live rules by check: `portable`, `local`, `local` with `partial = true`, and `review`. Its part `per_adopter` is below |
| `origins` | The live rules by origin |
| `corrections` | Corrections per repository (the `repo` filed with), in every state: the total, and per ISO week (UTC) over the last 12 weeks |
| `inbox_by_rule` | Gaps and misses per rule and kind, by state, and how long applied items took; see below |
| `rule_changes` | Rules added, changed, merged and retired per month; see below |
| `upkeep` | `status`'s count of changes since the last pass, and its part `last`, the last line of `UPKEEP.md` parsed |
| `foresight` | The shipped questions, those `foresight.toml` answers, and the ids of the rest |

The `upkeep` reading holds `every` (changes between passes), `changes`, `since`, `due`,
`unknown` (why the changes cannot be counted) and `last`.

### Coverage per adopter

`coverage`'s part `per_adopter` gives, per adopter, its adopted standards' live rules:

- `portable` and `review` rules;
- `local` rules `gated` by a key in its `[adopt.gates]`, gated but `partial`, or `ungated`.

A gate that names no live rule is listed in `stale`. An adopter that cannot be read is listed
with `status`'s reason, and `error` gives the reader's code.

### Answer times in `inbox_by_rule`

For `applied` items, `inbox_by_rule` gives the days from filing to the date of the version that
answered. That date is the first `YYYY-MM-DD` in the standard's `CHANGELOG.md` entry for the
version, such as `- vN (YYYY-MM-DD)`.

| The item | Counted as |
|---|---|
| Its version has no dated entry | `undated` |
| Its version is dated before it was filed | `early` |
| Any other | `answered`, with its days in the median and the maximum |

For each kind, `answered`, `undated` and `early` add up to its `applied` items. The median of
an even count is the lower middle.

### Months in `rule_changes`

Every month that holds an event is listed. The months from the earliest event through the
current month are listed even when empty. They start 119 months before the current one when
the earliest event is older, so a date far from today keeps its count without a run of empty
months.

- A change is each distinct version of a rule's `changed` across the history of its
  `rules.toml`. So a rule changed twice counts twice.
- The history walks both sides of every merge. It does not follow renames: a standard's history
  starts at its directory's current name.
- A merged rule is not also counted as retired.
- A rule added on an unknown date is counted in `unknown_added`. A date that is not a calendar
  `YYYY-MM-DD` is counted in `undated`. Neither is in any month.

### Unavailable readings

A reading whose source is missing is unavailable, with a reason, and carries no values: never
a zero.

| Reading | Reason | Source missing |
|---|---|---|
| `coverage.per_adopter` | `no_clones` | No `--clones` |
| `corrections`, `inbox_by_rule` | `inbox_unused` | No inbox: no `[inbox]` command and no store in the data directory |
| `corrections`, `inbox_by_rule` | The store's or the command's code | An inbox that cannot be read |
| `rule_changes` | `shallow_clone` | A history that stops at a graft |
| `rule_changes` | Git's code | A history git cannot read |
| `upkeep.last` | `no_pass` | No `UPKEEP.md` at the commit |
| `upkeep.last` | `upkeep_line_invalid` | A last line that is not a pass |
| `foresight` | `no_foresight` | No `foresight.toml` at the commit |
| `foresight` | `foresight_invalid` | A `foresight.toml` that does not parse |

An inbox that exists but holds no item for this canon is read: its readings are a measured
zero. With an `[inbox]` command configured, the items are the command's.

### JSON output of `health`

With `--json`, the result is `{"dir", "commit", "inbox_bad", "readings"}`:

| Field | What it holds |
|---|---|
| `readings` | Each reading, as `{"reading", "available", "reason", ...values}` |
| `inbox_bad` | How many inbox rows could not be read; `null` when the inbox was not read |

Each part (`coverage.per_adopter`, `upkeep.last`) is `{"available", "reason", ...values}`.

As an MCP tool, `health` reads only and takes `{dir, rev, clones}`.

## Foresight

```sh
canon foresight
canon foresight ../my-canon
canon foresight --json | jq '.questions[] | select(.answer == "unanswered")'
```

`foresight [DIR]` lists every foresight question the tool asks, with the canon's answer. A
foresight question asks what the canon's owner has decided about one way a project can fail.
It offers no rule text.

The answers live in `foresight.toml`, beside the canon's standards
([format.md §6.1](../format.md#61-foresighttoml)). A canon with no `foresight.toml` answers
nothing.

The questions come in topic order, and a question merged into another is not listed. Each row
gives the question's id, the answer, the rules or the reason, and the question:

| Answer | Meaning |
|---|---|
| `rule` | Live rules of the canon cover the question |
| `not_applicable` | The reason given says why the project cannot fail this way |
| `accepted` | The owner knows of the risk and takes it, for the reason given |
| `unanswered` | `foresight.toml` does not answer it |

A notice on stderr counts the unanswered questions, or says every question is answered. The
command exits 0 whatever is answered. It reads the working tree only.

That a `rule` answer names a live rule is `canon lint`'s check, not this command's.

With `--json`, the result is `{"dir", "questions", "answered", "unanswered"}`. Each question is
`{"id", "topic", "text", "answer", "rules", "reason"}`, with `rules` empty and `reason` `null`
where the answer has none.

As an MCP tool, `foresight` reads the directory it is given, relative to the server's working
directory, with the access of the user running it.

### Why `foresight` fails

Each failure lists nothing.

| Code | Cause |
|---|---|
| `foresight_invalid` | `foresight.toml` is malformed, or is a directory or a link |
| `canon_not_found` | DIR holds no `canon.toml`, or its `canon.toml` declares no `[canon]` |
| `config_invalid` or `format_unsupported` | `canon.toml` is not UTF-8 or does not parse: the code `lint` reports for it |
| `layout_missing` | `path` names no directory, so a mistyped path is not read as a canon that answers nothing |
| `file_too_large` | `foresight.toml` is past the read cap, as in `lint` |
