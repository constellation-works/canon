---
type: reference
summary: "The canon format, versions 1 and 2: the files of a canon and of an adopter's vendored copy, their grammar, the facts index each standard carries, the check-script contract, format 2's subgroups, vocabulary and principles, and the codes lint reports."
reader: "Someone laying out a canon or adopting one, or writing a tool that reads either"
question: "What does the canon format require of each file, and what does lint report when a file breaks it?"
created_date: 2026-11-29
updated_date: 2026-12-24
---

# The canon format, versions 1 and 2

The format requires each file of a canon, and of the copy an adopter vendors, to have the name,
place and grammar its section below gives, and `canon lint` reports a file that breaks them with
a stable code from [section 8](#8-lint-codes) or [section 9.9](#99-lint-codes-added). For an
adopter, `canon check` also reports the `[adopt]` declaration and format 2 record-file codes
without changing its exit status (after refusing `[adopt]` errors — and, with a readable
format 2 `canon.lock`, `checks_stale` — before `check.sh` runs).

A canon is a git repository that keeps versioned engineering rules, grouped into standards. An
adopter is a repository that follows some of those standards. It keeps a pinned copy of them,
its vendored copy. This page is the contract between a canon, the repositories that adopt it
and the `canon` tool. The [design](design/0-canon/2_design.md#3-the-canon-format) gives the
reasons; this page gives the shapes.

Sections 1 to 8 give format 1, and section 9 what format 2 adds. The canon the tests lint,
[`crates/canon-core/tests/fixture/canon/`](../crates/canon-core/tests/fixture/canon/), follows
format 1, and
[`crates/canon-core/tests/fixture/canon-two/`](../crates/canon-core/tests/fixture/canon-two/)
follows format 2.

The keywords MUST, MUST NOT, SHOULD and MAY are normative. Paths are relative to the root of the
repository that holds the file, and every text file is UTF-8.

## Contents

- [1. Versions of the format](#1-versions-of-the-format)
- [2. `canon.toml`](#2-canontoml)
- [3. A standard](#3-a-standard)
- [4. `rules.toml`](#4-rulestoml)
- [5. `checks/`](#5-checks)
- [6. Other files at the canon root](#6-other-files-at-the-canon-root)
- [7. An adopter's vendored copy](#7-an-adopters-vendored-copy)
- [8. Lint codes](#8-lint-codes)
- [9. Format 2](#9-format-2)

## 1. Versions of the format

`format` in `canon.toml` names the version a canon follows, and `[adopt] format` the version an
adopter's declaration follows. An absent `[adopt] format` means 1. `canon.lock` carries the
format it was written in.

Format 2 is the latest. Section 9.1 says which commands read it and what a format 1 reader does
with it. A later format adds files and keys. A key or file this page defines keeps its name and
meaning in every later format.

### A format the tool does not know

Each table is read for its `format` before its other keys, so a combined file is judged table
by table, `[canon]` first.

The tool refuses a format it does not know with `format_unsupported`, naming the version found
and the version it needs, and writes nothing. It never reads a later file as an unknown key, a
malformed one or a missing one, and never takes the data from another place instead.

## 2. `canon.toml`

`canon.toml` is one file at the repository root, in TOML. The tables it holds depend on what the
repository does:

| The repository | Holds |
|---|---|
| Hosts a canon | `[canon]` |
| Adopts standards | `[adopt]` |
| Does both | Both tables |

A key this page does not define is an error (`config_invalid`), so a misspelt key never passes
silently.

### 2.1 `[canon]`

| Key | Type | Required | Meaning |
|---|---|---|---|
| `format` | integer | yes | The format version, `1` |
| `name` | string | yes | The canon's name: lowercase letters, digits and single hyphens, 1 to 64 characters |
| `path` | string | no, default `"docs/standards"` | The directory holding the standards: relative, with no empty, `.`, `..` or `.git` segment (`.git` in any case) and no control character |
| `retired` | array of tables | no | Standard ids that are never reused: `{ id = "STD-10", into = "STD-11" }`; `into` is optional |

Three more tables are optional. A live rule is one that is not retired (section 3.2). An upkeep
pass is the periodic review of whether each rule still earns its place
([Upkeep](reference/upkeep.md#upkeep)).

| Table | Holds |
|---|---|
| `[canon.budget]` | A map from a standard id to `{ rules = <n> }`: the number of live rules past which `amend` and `lint` warn (`over_budget`). It never refuses |
| `[canon.upkeep]` | `every = <n>`: the number of normative changes between upkeep passes |
| `[[canon.adopter]]` | The repositories that adopt the canon, each with `name` (required), `url` (required) and `branch` (optional). `status` reads them; nothing else depends on the list |

### 2.2 `[adopt]`

| Key | Type | Required | Meaning |
|---|---|---|---|
| `format` | integer | no, default `1` | The format version the declaration follows. An integer the tool does not read is refused with `format_unsupported` before the other keys are read; a value that is not an integer is `config_invalid` |
| `canon` | string | yes | The canon's repository URL |
| `standards` | array of strings | yes | The adopted standard ids, `STD-nn` |
| `path` | string | no, default `"docs/standards"` | Where the vendored copy lives |
| `instruction_file` | string | no, default `"AGENTS.md"` | The file that carries the managed block (section 7); a symlink is followed |

Three more tables are optional. A standard binds a path when its rules apply to changes there. A
deviation is a recorded decision not to follow one rule here.

| Table | Holds |
|---|---|
| `[adopt.binds]` | A map from a standard id to a list of path globs that bind the standard in this repository, in addition to its own (section 3.1) |
| `[adopt.gates]` | A map from a citation `STD-nn §Rn` to the command or CI job that enforces that `local` rule here (section 4) |
| `[[adopt.deviation]]` | One table per deviation, with `rule` (`STD-nn@<version> §Rn`) and `decision` (a path, optionally with an `#anchor`, to the decision in this repository's design docs) |

`canon adopt` edits `standards` and nothing else; it writes the other keys only in a table it
starts ([reference/adopt.md](reference/adopt.md#a-new-table)).

#### What `lint` and `check` report for `[adopt]`

`canon lint` reports these problems under the standard `adopt`, and `canon check` reports them
too (refusing `[adopt]` errors — and, with a readable format 2 `canon.lock`, `checks_stale` —
before `check.sh` runs, and reporting warnings such as `not_adopted` — along with the
format 2 record-file problems found by the post-script declaration check — as
`warning: <code>: <message>` on stderr and in `--json`'s `declaration` array without changing
its exit status; [Check](reference/check.md#declaration-checks)):

| Code | Reported when |
|---|---|
| `standard_invalid` | An id in `standards`, or a key of `[adopt.binds]`, is not `STD-nn` |
| `standard_duplicate` | An id is listed twice |
| `gate_invalid` | An `[adopt.gates]` key is not `STD-nn §Rn`, or a gate has no command |
| `deviation_invalid` | A deviation `rule` is not `STD-nn@<version> §Rn`, or a `decision` is not a path beneath the root |
| `config_invalid` | An unsafe `path` or `instruction_file`, an empty `canon`, or an empty glob |
| `not_adopted` | A warning: a bind, gate or deviation names a standard `standards` does not list |

## 3. A standard

A standard is a directory `<path>/STD-nn-<slug>/`, where `<path>` is the canon's `path`. The id
is `STD-nn`. `nn` is two or more decimal digits, and `<slug>` is lowercase letters, digits and
hyphens. Two directories never share an id, and an id listed in `retired` has no directory.

The directory holds exactly these entries:

| Entry | Required | Holds |
|---|---|---|
| `STD-nn.md` | yes | The frontmatter and the rules (3.1, 3.2) |
| `why.md` | yes | The reason for each rule (3.3) |
| `checks.md` | yes | What enforces each rule, in words (3.3) |
| `exemplars.md` | yes | Worked examples; free prose |
| `CHANGELOG.md` | yes | One entry per version (3.4) |
| `rules.toml` | yes | The facts index, written by the tool (4) |
| `checks/` | no | Check scripts the canon ships (5) |

Every Markdown file in a canon keeps each paragraph, list item and table row on one source line,
outside frontmatter, fences and HTML comments (`line_wrapped`). A deliberate hard break, a line
ending in two spaces or in an unescaped backslash, is allowed.

### Large ids and entries that are not directories

The format places no upper bound on the number. `canon amend` accepts explicitly named canonical
positive ids through `STD-4294967295`. A canonical id writes its number with at least two
digits and no further leading zero (`STD-07`, not `STD-7` or `STD-007`). A larger id is refused with `invalid_input` naming that ceiling.

Automatic assignment also stops at `4294967295`. It reports `standard_ids_exhausted` when the
ceiling is used or retired; an unused lower id may still be named.

An entry at the top of `<path>` named `STD-nn-<slug>` that is not a directory is not a standard:
it is a `layout_extra` problem, and a link is never followed.

### 3.1 Frontmatter of `STD-nn.md`

Frontmatter is YAML between `---` lines at the top of the file. Only `STD-nn.md` carries
frontmatter.

| Field | Type | Required | Meaning |
|---|---|---|---|
| `id` | string | yes | The directory name, `STD-nn-<slug>` |
| `title` | string | yes | `<name> — <scope>` |
| `summary` | string | yes | One line on what the standard governs |
| `tags` | list | yes | Its first entry is `standard` |
| `version` | integer | yes | A positive integer, bumped once per normative change |
| `created_date`, `updated_date`, `last_validated` | date | yes | `YYYY-MM-DD` |
| `related` | list | no | Directory names of related standards |
| `binds` | mapping | no | `tags` (task tags) and `globs` (path globs anchored at the adopter's root) |

### 3.2 Rules and clusters

The rules are the `## Rules` section of `STD-nn.md`, up to the next `## ` heading. Inside it:

- a `### <cluster>` heading opens a cluster, and a rule belongs to the cluster above it;
- a rule above the first `###` heading belongs to none, and a standard MAY have no clusters;
- a rule is a top-level bullet that starts `- **Rn.**`, where `n` is a positive integer without
  a leading zero; the text after the marker is the rule;
- a retired rule keeps its bullet, and its text starts `*Retired in vN.*`, `vN` being the version
  that retired it; text after that sentence MAY say where its content went.

A rule that is not retired is live. Numbers run from `R1` with no gap and none reused. So a new
rule's number is one more than the highest in the standard, and its bullet goes under its own
cluster.

The citation of a rule is `STD-nn §Rn`, and of a rule at a version `STD-nn@<version> §Rn`. A
tool that reads citations in free text reads these spellings, matched ignoring case:

- `STD-nn Rn` and `STD-nn §Rn`, each with or without `@<version>` (`STD-02 R6`, `STD-02§R6`,
  `STD-02@8 §R6`); the version is kept where written;
- a principle, `STD-nn Pn` and `STD-nn §Pn`, in the same forms;
- a list after the first item, separated by `,`, `&`, `/` or `and`, each item with or without its
  own `§` (`STD-01 §R4, R39`, `STD-01 §R4 and §R5`); the id and version apply to every item;
- a range, `Rn to Rm`, `Rn–Rm`, `Rn—Rm` or `Rn-Rm`, the end with or without `§`, read as each
  rule from `Rn` to `Rm` and usable as a list item (`STD-03 §R11 to R14, R20`).

Each rule or principle cited is read once, in the order it is first cited. Reading `CP-n`
belongs to format 2 (9.8).

The file also holds `## Applies to` and `## Deviations`, and MAY hold other `##` sections; the
tool parses none of them.

#### Edge cases of a citation

- The id is two digits at least: `STD-2` is `STD-02`. One with a leading zero past two digits
  (`STD-020`) is not an id.
- `STD-` must not follow a word character: `XSTD-02 R6` is not a citation.
- A rule number is not followed by a word character: `STD-02 R2D2` cites nothing.
- A range whose end is below its start, that spans more than 1,000 rules or whose number is too
  large to count is malformed. It is reported as such and yields no rule.
- Both ends of a range must be of one kind: `R1 to P3` is the rule `R1` alone.

### 3.3 `why.md` and `checks.md`

Every rule, live or retired, has an entry in both:

- in `why.md`, a line whose bold lead starts with its number: `- **R7.** …`,
  `- **R7 (topic).** …`, `**R3–R5.** …` or `- **R1–R2 (topic).** …` (a range covers each
  number in it);
- in `checks.md`, a table row whose first cell names it: `| R7 | … |`, ranges allowed.

The tool reads only which numbers these lines name. Everything else in both files is prose.

### 3.4 `CHANGELOG.md`

The current version MUST have an entry, and earlier versions SHOULD. A version's entry is a
top-level bullet that starts `- v<n>`, `- <n>`, `- **v<n>` or `- **<n>`, followed by a word
boundary. Editorial entries are other bullets and are not read.

## 4. `rules.toml`

`rules.toml` is the facts index: the facts a machine needs about each rule. `amend` writes it
in the same call that writes the prose, and nobody edits it by hand. It has
one table per rule, named by its number:

```toml
[R7]
state = "live"
cluster = "Layout"
added = { version = 1, date = "2026-11-22" }
changed = { version = 5, date = "2026-11-29" }
origin = "direction"
refs = ["note-a"]
check = "review"

[R3]
state = "retired"
cluster = "Layout"
added = "unknown"
retired = { version = 9, date = "2026-12-04" }
merged_into = "R12"
origin = "unrecorded"
check = "review"
```

| Key | Type | Required | Meaning |
|---|---|---|---|
| `state` | `"live"` or `"retired"` | yes | Matches the bullet: a retired bullet is `"retired"` |
| `cluster` | string | when the bullet has one | The `###` heading the bullet sits under; absent for a rule under none |
| `added` | `{ version, date }` or `"unknown"` | yes | When the rule entered |
| `changed` | `{ version, date }` | no | The last normative change, when after `added` |
| `retired` | `{ version, date }` | when retired | When it was retired |
| `merged_into` | string `"Rn"` | no | The rule of the same standard that absorbed it; only on a retired rule. When that rule is itself retired and merged, the chain is followed, and it ends at a live rule. It holds no control character |
| `origin` | see below | yes | Why the rule exists |
| `refs` | array of strings | no | The records behind the origin; each appears in the rule's `why.md` entry and holds no control character |
| `check` | `"portable"`, `"local"` or `"review"` | yes | What enforces it (below) |
| `partial` | boolean | no | Only with `check = "local"`: the gate covers part of the rule |
| `script` | string | when `portable` | The script under `checks/` that enforces it, as `checks/<name>.sh` or `checks/<name>.py`, with no control character |
| `kept` | `{ date, reason }` | no | The last upkeep pass kept it |

| `check` | What enforces the rule |
|---|---|
| `portable` | A script the canon ships under `checks/` (section 5) |
| `local` | A gate each adopter owns, such as one named in `[adopt.gates]` |
| `review` | A reviewer |

| `origin` | Meaning | `refs` names |
|---|---|---|
| `incident` | Something went wrong, or had to be done twice | The task, friction, PR or commit |
| `direction` | The owner stated it | Where the owner said it |
| `foresight` | It answers a foresight question (6.1) | The question id |
| `seeded` | Copied from another canon | The source canon and commit |
| `unrecorded` | It predates this field | Nothing |

Dates are `YYYY-MM-DD`. A version in `added`, `changed` or `retired` is at most the standard's
`version`.

### What `amend` writes

`amend` writes the table of the rule it changes:

| Op | Writes |
|---|---|
| `add` | A new table, with `added` and the facts given |
| `change` | `changed`, unless the rule was added in the same version |
| `retire` | `state` and `retired` |
| `merge` | `changed` on the surviving rule, unless the survivor was added in the same version; `state`, `retired` and `merged_into` on each rule it absorbs |
| `create` with `from` | Every rule `seeded`, its one ref the source canon and commit |

Any op but `retire` sets the facts it is given, `refs` adding to those already there. `retire`
keeps the rule's existing facts. It refuses any explicit `kind`, `script`, `partial`, `origin`
or `refs` as `invalid_input`, writing nothing.

When `amend` writes the file, it writes every table in the order of the rule bullets, and each
table's keys in the order of the key table above. So its first write reorders a hand-ordered
file.

### `kind`, `script` and `partial` in `amend`

amend's `kind` input is the one that changes the rule's `check` key. A `script` or `partial` is
judged against the kind the rule has after the change: the change's `kind`, or else its current
`check`.

A `kind`, changed or restated, drops only the field that kind cannot hold: `script` unless the
kind is `portable`, `partial` unless it is `local`. An omitted `script` or `partial` that the
kind can hold is kept as it is. An explicitly given one that the kind can hold replaces what is
there.

Two inputs are incompatible on an otherwise valid change of an op that takes those facts (`add`,
`change`, `merge` or `editorial`). `amend` refuses either as `canon_invalid`, naming the lint
problem, and writes nothing:

- an explicit `partial` of `true` on a kind other than `local`;
- for `add`, `change` or `merge`, an explicit `script` on a kind other than `portable`.

An `editorial` change, one with no version bump, cannot set `kind` or `script` at all. It is
refused as `invalid_input`, and `op: change` is the versioned route.

## 5. `checks/`

A standard MAY hold `checks/`, holding only scripts in one of two languages: POSIX `sh`, named
`<name>.sh`, and Python 3, named `<name>.py`. Any other name under `checks/` is `layout_extra`.
Each script is named by the `script` of at least one rule. A script:

- is one file and loads only its own language's standard library: `sh` and the utilities POSIX
  names, or the Python standard library;
- runs with the adopter's repository root as its working directory, and `check.sh` passes it no
  arguments;
- reads only the working tree, and writes nothing;
- may take arguments that a person passes by hand, but only to make it print more;
- prints one line per finding on stdout, as `STD-nn §Rn <path>[:<line>]: <what>`, where `:<line>`
  is the 1-based line, left out when the finding has none;
- exits `0` when clean, `1` with findings and `2` when it cannot run.

`canon lint` cannot verify imports or the commands a script calls, so a reviewer of a sync reads
that one file for them.

### How `check.sh` runs a script

`check.sh` (7) runs the scripts of each adopted standard, each with only `PATH`, `HOME`, `LANG`,
`LC_ALL` and `TMPDIR` in its environment. `canon check` runs `check.sh` with a 600-second
deadline. So a script relies on nothing else.

| Script | `check.sh` runs it as |
|---|---|
| `.sh` | `sh <script>` |
| `.py` | `python3 -I -B <script>` |

`-I` isolates Python from `PYTHON*` variables, the user's site directory and the script's own
directory. `-B` keeps it from writing bytecode beside a vendored file. A missing `python3` is a
check that cannot run: the run exits 2 only when no finding fails the run, and it is never a
finding.

### Scripts of a seeded standard

When `amend create` seeds a standard from another canon (its `from`), each portable script is
wrapped. The original program is kept unchanged, and its executable bit preserved. Seeded rule
references retain the source canon and commit.

The wrapper changes a source-ID `STD-nn §R<digits>` prefix at the start of a stdout line to the
new ID, leaving other output and stderr alone. Script literals, including predicates, comments
and dynamically constructed values, are not rewritten.

Any stdout line beginning with that prefix is treated as a finding, even if its author meant it
as ordinary output. Unconventional finding labels are not remapped and need author review.
Scripts must emit newline-terminated text findings as above.

A source script named `.py` is refused as `invalid_input`: the wrapper is `sh` and wraps `.sh`
scripts only.

## 6. Other files at the canon root

The canon's root is the directory `path` names. Beside the standards it holds:

| Entry | Holds |
|---|---|
| `_template/` | The files a new standard starts from: the five prose files, with `STD-nn.md` as the name of the rules file |
| `instructions/` | `*.md` files vendored verbatim beside the standards, for a harness that injects files by task |
| `README.md` | The canon's own front page; free prose |
| `foresight.toml` | The answers to the foresight questions (6.1) |
| `UPKEEP.md` | One line per upkeep pass |

Any other file at the root (a program document, notes) is the owner's and is not read. The shape
of `UPKEEP.md` is given with the command that writes it.

### 6.1 `foresight.toml`

A foresight question asks what the canon's owner has decided about one way a project can fail.
The tool ships lists of them, one list per topic: `secrets`, `destructive`, `durability`,
`publishing`, `spending`, `installing`, `concurrency` and `people`. `canon foresight` lists the
questions asked.

Each question has a stable id `Q-<topic>-<n>`, numbered from 1 within its topic. An id is never
reused or renumbered. A question merged into another keeps its id and is no longer asked.

A canon MAY answer each question once, in `foresight.toml` at its root, with one table per
question id:

```toml
[Q-secrets-1]
rule = "STD-05 §R13"

[Q-durability-2]
rule = ["STD-03 §R1", "STD-03 §R4"]

[Q-spending-1]
not_applicable = "The project spends nothing; no paid API is called."

[Q-publishing-4]
accepted = "The release check calls home until a mirror exists."
```

| Key | Type | Meaning |
|---|---|---|
| `rule` | string `"STD-nn §Rn"`, or a non-empty list of them | Live rules of this canon cover the question |
| `not_applicable` | string, one non-empty trimmed line without embedded LF or CR | Why the project cannot fail this way |
| `accepted` | string, one non-empty trimmed line without embedded LF or CR | The risk the owner knows of and takes, and why |

A table holds exactly one of the three keys and nothing else, and the file holds nothing but
tables. A rule is cited without a version, and a list names a rule once. In a format 2 canon a
cited rule may be in the common part or in any subgroup, a `draft` one included (9.3).

#### Unanswered and unknown questions

A shipped question with no table is unanswered. A canon with no `foresight.toml` answers
nothing.

A table for an id the tool does not ship (a later release's question, or a typo) or for a merged
question is reported and otherwise ignored.

## 7. An adopter's vendored copy

`canon sync` writes the directory `[adopt] path` names, from one canon commit read from git
objects. It holds:

| Entry | Content |
|---|---|
| `STD-nn-<slug>/` | A byte copy of each adopted standard at the pinned commit, `rules.toml` and `checks/` included |
| `instructions/` | A byte copy, when the canon has it |
| `README.md` | Generated: the adopted standards and versions, the canon's name and commit, how to deviate and how to re-sync |
| `canon.lock` | The pin (below) |
| `check.sh` | Generated, POSIX `sh`: integrity, then the portable checks |
| `SHA256SUMS` | A `sha256sum` line, `<hex>  <path>`, for every other file in the directory, sorted by path bytes |

When the generated `check.sh` runs, it checks the vendored contents against `SHA256SUMS` and
verifies the managed block before running adopted checks. `canon check` does not authenticate
the `check.sh` entrypoint itself (see [Limits of the integrity check](#limits-of-the-integrity-check)).

### What a sync removes

A sync removes only what it owns:

- the directory of a standard no longer adopted;
- a file gone from an adopted standard or from `instructions/`;
- the layout vendored before format 1: single-file `STD-nn-<slug>.md` standards and the root
  `task-*.md` instructions.

Any other file there stays, and `check.sh` reports it as unlisted.

### `check.sh`

`check.sh` needs only POSIX `sh` and `sha256sum` or `shasum`, and `python3` when an adopted
standard holds a `.py` script. It can be run from anywhere. It checks integrity first:

- every vendored file matches its digest in the working tree's `SHA256SUMS` manifest;
- no file is unlisted, `.DS_Store` aside, which a sync never vendors;
- `canon.lock` is present and is the lock the script was generated with. Its SHA-256 is embedded
  in `check.sh` as `# canon-lock-sha256: <hex>`, so a lock edited or swapped with its manifest
  entry still fails;
- the instruction file holds the exact managed block generated for that copy, whose SHA-256 is
  embedded in `check.sh`.

After those checks pass, format 1 runs every adopted `checks/*.sh` and `checks/*.py` from the
repository root. Format 2 runs the scripts selected under section 9.10.

| Exit | Meaning |
|---|---|
| `0` | Intact and clean |
| `1` | A file changed, added or removed, a lock other than the bound one, no managed block or one that differs from the generated one (these stop the run before any script runs), or a check found something that fails the run ([7.1](#71-canonbaseline)) |
| `2` | No SHA-256 tool, or once the integrity stage passes, a `canon.baseline` that is not a regular file or cannot be read or parsed (even alongside findings), or a check that could not run and no finding that fails the run |

### Limits of the integrity check

The integrity stage uses no network and runs no `git`, so it needs no access to the canon.
Whether the locked commit is on the canon's URL is decided by `canon sync`, which refuses to
write a lock that pins one it is not. It is audited by `canon status`
([Fetch and sync](reference/adopt.md#fetch-and-sync), [Status](reference/status.md)).

The scripts run after integrity and keep their own dependencies. A script may call `git` (the
STD-11 script does when `git` is available, with a fallback) or reach a network, and `check.sh`
neither provides nor blocks that. So a whole run is offline and git-free only when the selected
scripts are.

This is a consistency check against a local manifest, not provenance verification: a proof of
where each file came from. If an inner script and its manifest entry are changed together, that
script can pass the check and run.

`canon check` runs the working-tree `check.sh` without authenticating it. So the caller must
trust the checkout and its manifest, as well as the entrypoint, for provenance
([Check](reference/check.md)).

A script generated before the lock binding has no `canon-lock-sha256` line, and checks the lock
only against `SHA256SUMS`.

### `canon.lock`

`canon.lock` is the pin, in TOML:

```toml
# Written by canon sync; do not edit.
format = 1
tool = "canon <the version that wrote it>"

[canon]
url = "https://example.invalid/canon"
name = "example"
commit = "<40 hex digits>"

[[standard]]
id = "STD-01"
version = 3
tree = "<the git tree hash of STD-01-<slug>/ at that commit>"
```

Its `format` is compared with the one this tool reads before any other field. A lock of another
format is refused with `format_unsupported`, naming both. It is neither read as a missing lock
nor replaced by the pins in the standards' own files.

A lock that is absent, or present but not a lock, keeps its own results:

| Command | Result |
|---|---|
| `sync` | Vendors afresh |
| `check.sh` | Reports the failed integrity check |
| `status` | Reads the pins from the standards' files |

### The managed block

The instruction file carries a managed block between `<!-- canon:begin -->` and
`<!-- canon:end -->`. The block holds:

- a heading with the canon's name;
- one line per adopted standard, with its pin and a link to its `STD-nn.md`;
- the sentences on deviations and review;
- the line "If a vendored standards file is wrong, attach a patch for the canon to the task and
  stop; never sync from a local canon clone."

A sync replaces the block and nothing outside it. A file with no block gets it at the end. A
symbolic link at the instruction file is followed, within the repository, and kept.

A sync also replaces a block between the umbrella's `<!-- constellation-standards:begin -->` and
`<!-- constellation-standards:end -->` the same way. Those are the markers an umbrella
repository's own sync wrote before canon.

### 7.1 `canon.baseline`

An adopter that cannot fix every finding of a portable check at once records the rest in
`canon.baseline`, beside `canon.toml` at the repository root. A finding is a line a check script
prints (section 5). The file is optional.

Each line is one rule and one path, three fields separated by one tab, and the lines are sorted:

```
STD-12 §R1<TAB>1<TAB>crates/app/src/passes/mod.rs
STD-12 §R13<TAB>4<TAB>crates/app/src/note/list.rs
```

| Field | Content |
|---|---|
| Rule | `STD-nn §Rn`, with no version |
| Count | A positive integer with no leading zero: how many findings of that rule the path may keep |
| Path | The path as the check prints it, relative to the repository root, with no `:<line>` |

A line has exactly three fields, and no blank line is allowed. A rule and path pair MUST appear
once. An entry is only for a rule that has an `[[adopt.deviation]]` in `canon.toml`: the
deviation says why and until when, the baseline where and how much.

A line ends at a line feed. A carriage return before it is part of the path, so a CRLF line is
malformed, and `lint` and `check.sh` both refuse it.

#### How `check.sh` compares findings

`check.sh` (section 7) reads the file after the scripts have run. It counts the stdout lines that
begin `STD-nn §Rn ` by rule and path. It takes the path as the text up to the first `: `,
without a trailing `:<line>`. The comparison is `sh` and `awk` in the generated script; it needs
no canon binary.

| Case | Result |
|---|---|
| A path with more findings than its entry | Fails (exit 1) and is printed |
| A finding with no entry | Fails (exit 1) and is printed |
| A path with fewer findings than its entry, or an entry whose path has none | Passes, with a notice that the baseline can be lowered |
| No `canon.baseline` | Any finding fails |
| A script that exits 1 and prints no finding line | Exits 2 (cannot run), unless another script's findings fail the run (exit 1); a baseline error keeps exit 2 (see below) |

Counts are per file: a change that fixes one finding and adds another in the same file passes.

#### A baseline `check.sh` cannot read

Each of these is a check that cannot run (exit 2):

- a baseline line `check.sh` cannot read (a CRLF line is one);
- a repeated key, a rule and path on two lines;
- a `canon.baseline` that cannot be opened or read.

A `canon.baseline` that is not a regular file, a symbolic link included, exits 2 before any
script runs.

A baseline error outranks the script results of a run. When one of those three errors occurs,
`check.sh` exits 2 and prints its diagnostic, even if a script exits 1 without printing a
finding line or prints structured findings: the findings are not compared with the baseline,
so they cannot fail the run.

Without such an error, a script that exits 1 without a finding line is a check that cannot
run, and so is any other script that cannot run. Findings that fail the run take precedence
over that. When another script's findings fail the run, `check.sh` exits 1 and prints both
the findings and the cannot-run line. Findings that stay within `canon.baseline` do not fail
the run, so the run exits 2.

#### Writing and ratcheting the baseline

`canon baseline` writes the file whole, with its lines sorted by standard (`STD-09` before
`STD-10`), then rule number, then path bytes, and removes it when no entry is left. It lowers an
entry to the current count, removes an entry at zero, and adds or raises only the entries of the
rule `--admit` names, which must have a deviation. `canon check --base <rev>` refuses an entry
that is new or higher than at `<rev>` while its standard's pinned tree in `canon.lock` is the
same as at `<rev>`; a sync that moves the pin admits the counts it brings.

#### What `lint` and `check` report for a baseline

A format 2 record is an `[adopt]` declaration with `format = 2`. For one, `canon lint` reads the
file, from the working tree or the commit `--rev` names. `canon check` reads it from the
working tree after `check.sh` finishes and reports what it finds there as warnings on stderr
and in `--json`'s `declaration` array without changing its exit status — except for the reads
it makes before `check.sh` runs ([Check](reference/check.md#declaration-checks)). With
`--base`, `check` reads `canon.baseline` before `check.sh` runs and refuses the run (exit 1,
no payload) when it is a symlink (`path_link`), not a regular file (`path_not_regular`), over
the read cap (`file_too_large`), or unreadable (`io_failed`); a missing file counts as empty.
Without `--base`, `check.sh` itself reads `canon.baseline`: a symlink or non-regular file
exits 2 before any script runs, and an unreadable or unparsable file exits 2 as a check that
cannot run. A post-script `declaration` read that fails with `io_failed` or `file_too_large`
is reported as that one `error` entry instead of failing the check (symlinks and non-regular
files are skipped as absent). They report under the standard `adopt`:

| Code | Reported for |
|---|---|
| `baseline_malformed` | A line that is not as above, or a file that is not valid UTF-8 |
| `baseline_duplicate` | A rule and path that appear twice |
| `baseline_no_deviation` | A rule with entries and no deviation in the record, once per rule, at its first entry |

### 7.2 `canon.certified/`

An adopter may have a reader check the rules no script checks. It records what was read in a
certification ledger: one text file per standard, `canon.certified/STD-nn.tsv`, in a directory
beside `canon.toml` at the repository root.

The directory and its files are optional, and the adopter owns them: a sync does not write them
and `check.sh` does not read them. The design is
[`docs/design/certification-ledger/2_design.md`](design/certification-ledger/2_design.md)
section 2. `canon certify` writes the rows ([Certify](reference/ledger.md#certify)),
`canon due` reads them to say which files are still due ([Due](reference/ledger.md#due)),
and `canon lint` checks the file as below.

The first line is `# canon certified 1 STD-nn`, with the id of the standard the file is named
for. Every other line is a row of six fields separated by one tab. Rows are sorted by the bytes
of the path, with one row per path:

```
# canon certified 1 STD-12
crates/app/src/note/list.rs<TAB>3b18e512dba79e4c8300dd08aeb37f8e728b8dad<TAB>9<TAB>clean<TAB>2026-12-09<TAB>claude-fable-5-2
crates/app/src/note/mod.rs<TAB>9d1dcfdaf1a6857c5f83dc27019c7600e1ffaff8<TAB>7<TAB>open:R24,R25<TAB>2026-12-02<TAB>codex
```

| Field | Content |
|---|---|
| Path | A tracked regular file, relative to the repository root: `/`-separated plain segments, none empty, `.`, `..` or `.git` in any case, and no backslash |
| Content id | The git blob id of the file as it was read: 40 lowercase hexadecimal digits, or 64 for a repository that uses SHA-256 |
| Version | The standard's pinned version when it was read: a positive integer with no leading zero |
| Result | `clean`, or `open:` and the rules found broken and left, as `Rn` (a positive integer with no leading zero after `R`), separated by commas |
| Date | The day of the read, UTC, as `YYYY-MM-DD`; shown to people, and no rule reads it |
| Reader | The label the caller gave: a model, a crew or a person; not empty, with no control character |

A row says that this reader read this content against every rule in the file's rule set as of
this version. It found no breach, or the breaches of the rules named.

The file holds the present state only: a row replaces the earlier row for its path, and git's
history of the file is the log. A conflict in a ledger file is settled by taking either side,
since a lost row only makes one file due again.

A line ends at a line feed: a carriage return before it is part of the line, so a CRLF line is
malformed. A row has exactly six fields, and no blank line is allowed after the first line.

#### What `lint` and `check` report for a ledger

For a format 2 record, `canon lint` reads each file directly in `canon.certified/` named
`STD-nn.tsv` (two or more digits), from the working tree or the commit `--rev` names, and
`canon check` reads the same files from the working tree after `check.sh` finishes (without
changing its exit status; a failed read is reported as that error entry in `declaration` rather
than failing the check). They report under the standard `adopt`, naming the file and its
location. Parsed ledger problems use a line number; invalid UTF-8 uses the zero-based byte
offset from the start of the file.

| Code | Reported for |
|---|---|
| `ledger_header` | A first line that is not the format line, or that names another standard than the file; an empty file included |
| `ledger_malformed` | A line that is not six fields as above (reported by line), or a file that is not valid UTF-8 (reported by byte offset) |
| `ledger_unordered` | A row whose path sorts before the path of the row above it |
| `ledger_duplicate` | A path that appears in an earlier row; reported in place of `ledger_unordered` |

A repository with no `canon.certified/` has no problem. Nor has one whose `canon.certified` is a
link or any other non-directory (such as a regular file, a FIFO or a socket), or whose directory
holds only other names, nested files or entries that are not regular files: those are not read.

The lint checks the shape of a row and the order of the file. It does not check that:

- the path names a tracked file;
- the content id is the file's;
- the version is not above the pinned one;
- the rules exist;
- the date is a real day;
- the standard is adopted.

## 8. Lint codes

`canon lint` reports each problem as one line with a stable code: an error, a warning or a note.
A warning or a note does not fail the lint. For an adopter, `canon check` also reports the
`[adopt]` codes below (errors in `[adopt]` itself refuse before `check.sh` runs — and, with a
readable format 2 `canon.lock`, `checks_stale` does too; warnings and the format 2
record-file problems found by the post-script declaration check are printed as warnings on
stderr and returned in `--json`'s `declaration` array without changing its exit status).
Section 9.9 lists the codes format 2 adds.

| Code | Kind | Reported when |
|---|---|---|
| `format_unsupported` | error | `[canon] format` is missing or names a version the tool does not read, or `[adopt] format` names one |
| `format_unsupported` | error | A vendored `canon.lock` is of such a version: `sync` and `check` refuse it, and `status` reports its adopter as unread with the same code |
| `config_invalid` | error | `canon.toml` is not valid UTF-8 or not TOML, or holds neither `[canon]` nor `[adopt]` |
| `config_invalid` | error | A key is missing, unknown, of the wrong type, or holds a value the format does not accept, such as an unsafe `[canon] path` or `[adopt] instruction_file` |
| `utf8_invalid` | error | A `.md` file or a standard's `rules.toml` is not valid UTF-8 |
| `layout_missing` | error | A standard lacks a required entry, or a well-formed `path` names no directory beneath the canon root |
| `layout_extra` | error | A standard holds an entry section 3 does not list, or a non-regular file; or an entry at the top of `path` named `STD-nn-<slug>` is not a directory |
| `id_mismatch` | error | The frontmatter `id` is not the directory name, or two directories share an id |
| `id_retired` | error | A directory has an id that `retired` lists |
| `frontmatter_invalid` | error | A required field is missing or malformed, `tags` is not a list, or the frontmatter has no closing `---` line |
| `version_invalid` | error | `version` is not a positive integer |
| `binds_invalid` | error | `binds` is not a mapping of `tags` and `globs` lists |
| `rules_missing` | error | `## Rules` defines no rule |
| `rule_reused` | error | A number is defined twice |
| `rule_gap` | error | A number below the highest is not defined; one problem per run of undefined numbers, below the lowest rule or between two rules |
| `why_missing` | error | A rule has no `why.md` entry |
| `check_missing` | error | A rule has no `checks.md` row |
| `changelog_missing` | error | The current version has no `CHANGELOG.md` entry |
| `line_wrapped` | error | A paragraph, list item or table row spans more than one source line |
| `index_missing` | error | A rule bullet has no table in `rules.toml` |
| `index_extra` | error | A table in `rules.toml` names no rule bullet |
| `index_invalid` | error | `rules.toml` is not TOML, a table breaks section 4, or a value that section 4 or 9.4 says holds no control character has one |
| `index_mismatch` | error | `state` or `cluster` disagrees with the bullet |
| `merge_invalid` | error | `merged_into` names no rule of the same standard, sits on a live rule, or its chain loops or ends at no live rule |
| `script_missing` | error | A `portable` rule's `script` does not exist under `checks/` |
| `script_unused` | error | A script under `checks/` is named by no rule |
| `ref_unstated` | error | A `refs` value does not appear in the rule's `why.md` entry |
| `over_budget` | warning | A standard has more live rules than its `[canon.budget]` line |
| `standard_invalid` | error | An id in `[adopt] standards` or a key of `[adopt.binds]` is not `STD-nn` |
| `standard_duplicate` | error | `[adopt] standards` lists an id twice |
| `gate_invalid` | error | An `[adopt.gates]` key is not `STD-nn §Rn`, or its command is empty |
| `deviation_invalid` | error | An `[[adopt.deviation]]` rule is not `STD-nn@<version> §Rn`, or its decision is not a path beneath the root |
| `not_adopted` | warning | A bind, gate or deviation names a standard that `[adopt] standards` does not list |
| `foresight_invalid` | error | `foresight.toml` is not UTF-8, not a regular file or not TOML |
| `foresight_invalid` | error | `foresight.toml` breaks section 6.1: a value outside a table, a table with no answer or two, or an unknown key |
| `foresight_invalid` | error | `foresight.toml` breaks section 6.1: a reason that is not one non-empty line, or a `rule` that is not `STD-nn §Rn` or names a rule twice |
| `foresight_rule_unknown` | error | A `rule` answer for a question the current release asks names a standard the canon lacks, or a rule its standard does not define |
| `foresight_rule_retired` | error | A `rule` answer for a question the current release asks names a retired rule (its message names the live rule a `merged_into` chain ends at), or a rule of a standard `retired` lists |
| `foresight_question_unknown` | warning | A table in `foresight.toml` names an id the tool does not ship, or a merged question (its message names the question that asks it now) |

The `foresight_*` codes are reported under the standard `foresight.toml`.

## 9. Format 2

Format 2 keeps every file and key of format 1 with its meaning, and adds:

- subgroups: a standard's rules for one profile, such as Rust source (9.3);
- a vocabulary of profile keys and topic keys (9.2);
- canon principles, ranked statements that hold across the whole canon (9.2);
- a generated index per standard, `INDEX.md` (9.5);
- a richer adopter's record (9.7).

A profile key names a kind of repository, such as one that holds Rust source. A canon declares
format 2 with `[canon] format = 2`, and an adopter with `[adopt] format = 2`.

### 9.1 Who reads format 2

The `lint`, `resolve`, `sync`, `fetch`, `check`, `status`, `certify` and `adopt` commands read formats 1 and 2.

`amend` edits a canon of either format, with the operations [reference/amend.md](reference/amend.md#amend) lists
under *Amend* for each. Its `create`, and `upkeep`, still write format 1 only.
`adopt` edits `[adopt] standards` in either format, and starts a new table in the format of the
canon it names ([reference/adopt.md](reference/adopt.md#a-new-table)).

#### Name lookup in `gap` and `inbox`

When resolving a name from DIR, `gap`, `inbox list` and `inbox import` accept format 1 and format
2 `canon.toml` declarations and adopter `canon.lock` files. This lookup works whether the inbox
uses the built-in SQLite store or a command backend.

An explicit `--canon <NAME>` supplies the name directly and skips this lookup. An unsupported
version during name lookup gives `format_unsupported`.

#### A format 1 canon

A format 1 canon reads and lints in this release exactly as before. A key this section adds is
still unknown in a format 1 table (`config_invalid`). The new files are read only when the table
says format 2.

### 9.2 The canon root

Beside the entries of section 6, the root of a format 2 canon holds:

| Entry | Required | Holds |
|---|---|---|
| `vocabulary.toml` | yes | The profile keys and topic keys |
| `principles/` | no | The canon principles: `principles.md`, `CHANGELOG.md` and an optional `why.md`, nothing else |
| `charter.md`, `retired/` | no | The owner's charter and the last text of each retired standard, one directory per standard as it stood, written by `amend`'s `retire-standard`; not read by `lint` |

`vocabulary.toml` holds one table per key:

```toml
[profile.rust]
title = "Rust source"
kind = "language"          # language | surface | property
detect = ["**/*.rs"]       # a repository whose files match has the key
means = "The repository holds Rust source it builds or ships"
aliases = ["rs"]           # earlier spellings, still read in a profile

[topic.errors]
title = "Errors and failure reporting"
```

A key is lowercase letters, digits and hyphens, and is in one table only. `title` is required.
An alias is spelt as a key and is no other key's spelling.

| Table | The key |
|---|---|
| `[profile.*]` | Names a subgroup, and stands in `applies` and in an adopter's `profile` |
| `[topic.*]` | Is a keyword, and binds nothing |

`principles/principles.md` carries frontmatter with `title`, `version` (a positive integer) and
`status` (`draft` or `active`). `principles/CHANGELOG.md` has an entry for the current version,
as in section 3.4.

Under `## Principles` each live principle is one bullet, `- **CP-n. <title>.** <statement>`, and
the order of the bullets is their rank. A number is given once and never reused.

A retired principle keeps a bullet under `## Retired`: `- **CP-n. <title>.** *Retired in vN.*`,
and `Replaced by CP-m.` when another took it over.

### 9.3 A standard

`STD-nn.md` gains four frontmatter fields:

| Field | Type | Required | Meaning |
|---|---|---|---|
| `status` | string | yes | `draft`, `active` or `deprecated` |
| `successor` | string | no | `STD-nn`, another standard of the canon; only with `deprecated` |
| `applies` | list | no | Profile keys: the standard concerns a repository that has any of them; absent means every repository |
| `concern` | string | yes | One sentence: the question a reviewer asks of a change |

Every entry of `tags` after the first, `standard`, is a key of `vocabulary.toml`.

A standard's directory MAY hold one subgroup per profile key, `<key>/`, holding exactly
`rules.md`, `why.md`, `checks.md` and `exemplars.md`. Subgroups do not nest, and `checks/` is
never a subgroup. The directory also holds `INDEX.md` (9.5). `rules.md` opens with frontmatter:

| Field | Type | Required | Meaning |
|---|---|---|---|
| `subgroup` | string | yes | The profile key, equal to the directory name |
| `title` | string | yes | The subgroup's name |
| `status` | string | yes | `draft`, `active`, `deprecated` or `retired` |
| `tags` | list | no | Keys of `vocabulary.toml` |
| `binds` | mapping | no | `tags` and `globs`, as a standard's `binds` |

A `draft` subgroup binds nothing and is left out of the index.

The common rules stay under `## Rules` of `STD-nn.md`. A subgroup's rules are under `## Rules`
of its `rules.md`, with `###` clusters as in section 3.2. Its reasons, gates and examples are in
its own `why.md`, `checks.md` and `exemplars.md`. A principle bullet starts `- **Pn.**` under
`## Principles` of either file.

A standard has one rule sequence and one principle sequence across all its files. A number is
defined in exactly one file, and numbers run from 1 with no gap over the union.

Besides format 1's retired forms, a retired rule MAY end `Moved to STD-mm §Rk.` or
`Gave way to CP-n.`

### 9.4 `rules.toml`

A rule's table MAY hold, beside section 4's keys:

| Key | Type | Meaning |
|---|---|---|
| `subgroup` | string | The subgroup the rule is in; absent for a common rule |
| `realizes` | list of `"Rn"` | Live common rules of this standard that this subgroup rule enforces for its profile |
| `moved_to` | list of `"STD-mm §Rk"` or `"CP-n"` | On a retired rule: the rules of other standards, or the canon principle, that took it over |
| `moved_from` | list of `"STD-mm §Rk"` | On a live rule: the retired rules it took over |
| `split_from` | list of `"Rn"` | On a live rule: another live rule of this standard it was split out of |
| `relocated` | string | On a retired rule: one line naming where its text went outside the canon |

A principle has a table `[Pn]` with `state`, `added`, `changed` and `retired` as a rule has,
`subgroup`, and `refines`: the live canon principles, as `"CP-n"`, it applies to its concern.

The strings a command prints from `rules.toml` hold no control character: `relocated`, each name
in `realizes`, `moved_to`, `moved_from` and `split_from`, each `refines` value, and the section 4
values `merged_into`, `refs` and `script`. A file with one is not read: `lint` reports
`index_invalid` for it, and `canon sync` refuses it with `canon_invalid` before it writes. `subgroup`
and `cluster` are not in that list: lint compares each with the directory's part key or the
Markdown heading, and no command prints either from `rules.toml`.

### 9.5 `INDEX.md`

`INDEX.md` is generated by the tool from the binding files and `rules.toml`, and never edited.
The binding files are `STD-nn.md` and each subgroup's `rules.md`. The first line records the
generator that wrote it:

```markdown
<!-- canon index generator 4: written by canon from STD-02.md, its subgroups and rules.toml; do not edit -->

# STD-02 index

## common

### Form

- R1 · portable · A TODO comment MUST name a tracked item, as `TODO(<id>)`.
  - R3 · rust · review · A Rust TODO MUST be a `// TODO(<id>):` line comment, never a doc comment.
- R2 · review · A TODO SHOULD say what is left in one sentence.

## Retired

- R4 · merged into R2
```

A part is the standard's common rules or one of its subgroups. Each part that is not a draft has
a `## <part>` section, `common` first, listing:

- its live principles, as `- Pn · <summary>`;
- then its rules outside a cluster, as `- Rn · <check> · <summary>`;
- then each cluster under `### <cluster>`, its rules in the same form.

A summary is the first sentence, cut at 120 characters. A part with nothing left to list has no
section.

A subgroup rule that realizes a live common rule is listed once, with its key, nested under the
lowest-numbered such rule it realizes.

When any number is retired, the file ends with `## Retired`. It has one line per retired number
and where it went: `merged into`, `moved to`, `gave way to`, `relocated` or `retired`.

#### A stale index

`lint` regenerates the file and reports a copy that differs (`index_stale`), naming the first
line that differs. A difference in the final newline alone is named on the line that newline
ends, and says which side has the line break.

An editorial `canon amend` on that standard (restating an existing field such as `binds`)
rewrites the file with no version bump and appends an editorial changelog entry.

#### Generator numbers

A change to the bytes the generator writes for the same rules takes a new generator number. So a
copy written by an older binary is never `index_stale` after an upgrade.

A copy written by another generator number is not compared. An editorial `canon amend` on that
standard rewrites one from an older generator.

### 9.6 `[canon]`

| Key | Type | Meaning |
|---|---|---|
| `retired[].rules` | table of `"Rn"` or `"Pn"` to a list of `"STD-mm §Rk"` or `"CP-n"` | Every number the retired standard defined, each with its successors; an empty list when it has none |
| `retired[].relocated` | table of `"Rn"` to a string | For a number in `rules`, one line naming where its text went outside the canon |
| `retired[].until` | integer | The last version the retired standard held under its number, when the number was given out again |
| `[canon.charter]` | `standard_min`, `subgroup_min` | The live-rule counts below which `lint` warns; `subgroup_min` warns for every discovered below-threshold subgroup except draft and retired ones. An active or deprecated status qualifies, as do a missing or unrecognized status in present `rules.md` frontmatter; those frontmatter errors are reported separately |
| `[canon.renumbering]` | `date`, `map` | The one renumbering of standards: its date and a table of old id to new |

```toml
[canon]
format = 2
retired = [{ id = "STD-03", into = "STD-01", rules = { R1 = ["STD-01 §R1"], R2 = ["CP-1"] } }]

[canon.charter]
standard_min = 8
subgroup_min = 5

[canon.renumbering]
date = "2027-01-14"
map = { "STD-11" = "STD-08" }
```

A canon renumbers its standards once, and that one `amend` (`renumber`) writes
`[canon.renumbering]`. A standard's old number is never given to another standard.

#### A reissued number

A number is given out again only when its retired holder's entry says `until`: the last version
the retired standard held.

From then on, `STD-08@4 §R1`, at or below `until`, names the retired standard. `STD-08 §R1`, or a
later version, names the moved one, whose version starts above `until`.

A target in `rules`, `moved_to` or `moved_from` names the retired holder of a reissued number
with that version.

### 9.7 `[adopt]`

| Key | Type | Meaning |
|---|---|---|
| `profile` | list of strings | The profile keys the repository declares; absent puts every key in effect, as in format 1 |
| `[[adopt.declined]]` | `standard`, `subgroup`, `version`, `reason`, `decision` | A standard, or one subgroup of it, the repository declines: the version it was decided against, a one-line reason and the decision that allows it |
| `[[adopt.deviation]]` `kind` | `"waiver"` or `"debt"` | Waiver when absent; a debt needs `until` |
| `[[adopt.deviation]]` `scope` | string | One line saying where the deviation holds |
| `[[adopt.deviation]]` `until` | string | A task id (`TEAM-12`) or a date (`YYYY-MM-DD`) by which a debt is paid |
| `[[adopt.deviation]]` `from` | string | The repository whose decision the deviation copies |

In format 2 a deviation MUST name its `decision`, and a key of `[adopt.binds]` MAY name a
subgroup, `STD-nn/<key>`.

The profile in effect is the declared keys, an alias read as its key, together with every key
whose `detect` globs match a file of the repository.

`check.sh` (section 7) records the declaration in two lines, each list sorted:

- `# canon profile: <keys>`, or `*` for a record with no `profile`;
- `# canon declined: <STD-nn or STD-nn/key …>`.

A third line, `# canon effective profile: [<keys>]`, records the effective profile.

In an adopter, `lint` reads these beside a format 2 record, from the working tree or the commit
`--rev` names. A missing `<path>/check.sh` is always refused before `check.sh` runs
(`check_cannot_run`, exit 2, no payload). A symlink at `<path>/check.sh`, or on any directory on
its path, is always refused before `check.sh` runs too (`path_link`, exit 1, no payload), even
when `canon.lock` is not a readable format 2 lock. With a readable format 2 `canon.lock`,
`check` reads `<path>/check.sh` and `<path>/vocabulary.toml` before `check.sh` runs
([Check](reference/check.md#declaration-checks)): a missing `<path>/vocabulary.toml`
(`file_not_found`), a symlink (`path_link`), non-regular file (`path_not_regular`), over-cap
(`file_too_large`) or unreadable (`io_failed`) either file, or a stale generation
(`checks_stale`, including an effective profile mismatch) refuses the run (exit 1, no payload)
rather than reporting a `declaration` entry. Only when `canon.lock` is not a readable format 2
lock are `<path>/vocabulary.toml` and `<path>/check.sh` read solely by the post-script
declaration check, which reads the same files from the working tree after `check.sh` finishes
and reports every problem found there as a warning on stderr and in `--json`'s `declaration`
array without changing its exit status; a failed `io_failed` or `file_too_large` read is
reported there as one `error` entry instead of failing the check. The post-script check treats
a symlink or non-regular file as absent, so neither becomes a `path_link` or `path_not_regular`
entry: a missing, symlinked or non-regular vendored file is not checked, except a decision
file, which reads as missing and is reported as `deviation_decision_missing`
(`<path> does not exist`). With a declared `profile`, profile detection lists the
repository's files: with a readable format 2 `canon.lock` the listing runs before `check.sh`
runs, and a failure refuses the run (exit 1, no payload) with `io_failed`, or
`path_name_invalid` for a non-UTF-8 name outside `.git`; regardless of `canon.lock` (in
addition to that pre-script listing when `canon.lock` is a readable format 2 lock), when
`<path>/vocabulary.toml` is readable the post-script declaration check also runs the listing
after `check.sh` finishes, and the same failure is reported as the run's one `error`
declaration entry instead of failing the check.

| File | Read for |
|---|---|
| `<path>/vocabulary.toml` | The keys the record names (and undeclared detected profiles when `profile` is set) |
| Each decision file | Its path and anchor: a heading's slug, `id="…"` or `{#…}` |
| `<path>/check.sh` | Its two record lines |

### 9.8 Citations of principles

A canon principle is cited `CP-n`, and at a version of the principles `CP-n@v`. It is matched
ignoring case and not inside a word (`XCP-1` is no citation).

A number the principles never defined, or a version past theirs, is no citation, since the same
string names code pages (`CP-1252`).

A retired `CP-n` resolves through each `Replaced by` to the live principles it ended in.

### 9.9 Lint codes added

Format 2 adds these codes to section 8, and reports section 8's codes on subgroup files as on a
standard's. A note, like a warning, does not fail the lint. The adopter's codes are reported
under the standard `adopt`; `vocabulary.toml` and `principles/` are reported under their own
names. Where `check` also reports an adopter code, it prints the problem as a warning on stderr
and returns it in `--json`'s `declaration` array without changing its exit status (structural
`[adopt]` errors refuse before `check.sh` runs, and with a format 2 lock `checks_stale` does
too).

| Code | Kind | Reported by | Reported when |
|---|---|---|---|
| `status_invalid` | error | `lint` | A standard's or subgroup's `status` is missing or not allowed |
| `successor_invalid` | error | `lint` | `successor` is not `STD-nn`, names no other standard, or the standard is not deprecated |
| `applies_unknown` | error | `lint` | `applies` names a key that is not a profile key |
| `tag_unknown` | error | `lint` | A tag is not a key of `vocabulary.toml` |
| `concern_missing` | error | `lint` | A standard has no `concern` |
| `subgroup_unknown_key` | error | `lint` | A subgroup directory's name is not a profile key |
| `subgroup_invalid` | error | `lint` | A subgroup's `rules.md` has no frontmatter, lacks a required key, or names another `subgroup` than its directory |
| `subgroup_layout` | error | `lint` | A subgroup directory lacks one of its four files or holds another |
| `rule_two_places` | error | `lint` | One number is defined in two files of a standard |
| `realizes_invalid` | error | `lint` | `realizes` is on a common rule or names a rule that is not a live common rule of the standard |
| `realizes_stale` | note | `lint` | A rule's realized common rule changed after the rule did |
| `forward_invalid` | error | `lint` | A `moved_to` or `retired … rules` target is not a rule or a canon principle the canon defined, a live rule has `moved_to`, a `rules` map misses a number, or `relocated` names a number the map lacks |
| `renumbering_invalid` | error | `lint` | `[canon.renumbering]` has a `date` that is not `YYYY-MM-DD`, or a `map` entry that does not move one standard id to another or gives one number to two standards |
| `renumbering_invalid` | error | `lint` | A `retired` entry has `until` for a number the map gives to no standard |
| `forward_cycle` | error | `lint` | Following `merged_into`, `moved_to`, `retired … rules` and `Replaced by` from an id returns to it |
| `script_parts` | error | `lint` | A script under `checks/` is named by rules of two parts |
| `index_stale` | error | `lint` | `INDEX.md` differs from a fresh generation (the first differing line is named), or does not open with the generator line; an editorial `canon amend` rewrites it |
| `principles_invalid` | error | `lint` | The principles' frontmatter, ids or bullets cannot be read, or an id is defined twice |
| `refines_invalid` | error | `lint` | `refines` names an id that is not a live canon principle |
| `vocabulary_invalid` | error | `lint` | `vocabulary.toml` is not UTF-8, not TOML, or breaks section 9.2 |
| `subgroup_small`, `standard_small` | warning | `lint` | A standard has fewer live rules than `[canon.charter]` asks; every discovered subgroup below `subgroup_min` warns unless its status is draft or retired. A missing or unrecognized status in present `rules.md` frontmatter still qualifies and is diagnosed separately |
| `profile_unknown` | error | `lint`, `check` | The record names a profile key, in `profile`, a decline or a bind, that is not a key or alias of the vendored vocabulary, or names one twice |
| `declined_invalid` | error | `lint`, `check` | A decline lacks a field, its standard is also adopted, or it is listed twice |
| `deviation_invalid` | error | `lint`, `check` | Section 8's cases, and in format 2 a deviation with no `decision` or a `kind` other than waiver or debt |
| `deviation_invalid` | error | `lint`, `check` | In format 2, a debt with no `until`, an `until` that is neither a task id nor a date, or a `scope` that is not one line |
| `deviation_decision_missing` | error | `lint`, `check` | A deviation's or a decline's `decision` file or anchor does not exist |
| `baseline_malformed`, `baseline_duplicate`, `baseline_no_deviation` | error | `lint`, `check` | A `canon.baseline` line is not `STD-nn §Rn`, a positive count and a path, tab-separated, or the file is not valid UTF-8; a rule and path repeat; a rule with entries has no `[[adopt.deviation]]` (section 7.1) |
| `ledger_header`, `ledger_malformed`, `ledger_unordered`, `ledger_duplicate` | error | `lint`, `check` | A `canon.certified/STD-nn.tsv` first line is not `# canon certified 1 STD-nn` for its own standard; a row is not six tab-separated well-formed fields, or the file is not valid UTF-8; a row's path sorts before the path above it; a path appears twice (section 7.2) |
| `checks_stale` | error | `lint`, `check` | The vendored `check.sh` was generated for another profile or decline list |
| `profile_undeclared` | error | `lint`, `check`, `status`, `sync` | The repository matches a profile key's `detect` globs and does not declare it; the key binds all the same |
| `unreviewed_standard` | warning | `status` | An active standard concerns the repository and is neither adopted nor declined |
| `decline_due`, `debt_due` | warning | `status` | A decline's standard changed in a part that would bind the repository since the decline's version; a debt's date passed or its task closed |
| `deviation_forwarded` | note | `status` | A deviation names a retired rule with one rule as successor; the message names it |
| `deviation_lapsed` | warning | `status` | A deviation names a retired rule with no single rule as successor |
| `standard_retired` | error | `status`, `sync` | The record adopts a retired standard; the message names where each of its rules went |
| `citation_forwarded` | note | `status` | A citation in the repository names a retired id; the message gives the live rule or principle |
| `citation_scan_incomplete` | warning | `status` | A tracked blob needed for citation scanning is unavailable locally, so citation coverage may be incomplete; status does not fetch it |

### 9.10 Vendoring and distance

Sync generates `INDEX.md` and vendors every subgroup, including draft and declined parts.
`vocabulary.toml` and active `principles/` accompany the standards. The principles have their
own `[principles]` table with `version` and `tree`.

A format 2 standard's `tree` is the Git tree id computed with its top-level `INDEX.md` omitted.
The index is still covered by `SHA256SUMS`. A change to the generator alone preserves the pin.

The lock's `[forward]` table maps retired citations across the whole canon to their terminal
destinations, including destinations in standards the repository does not adopt. For example:

```toml
[forward]
"STD-03 §R1" = { successors = ["STD-01 §R1"], relocated = [] }
"STD-03 §R2" = { successors = ["CP-1"], relocated = ["docs/runbook.md"] }
```

After the canon's renumbering the lock also holds it, with the `until` of each reissued number,
so `resolve` reads a citation of either number without the canon:

```toml
[renumbering]
date = "2027-01-14"
map = { "STD-11" = "STD-08" }
until = { "STD-08" = 4 }
```

`check.sh` verifies every vendored file before it runs the generated list of checks. The list
contains each distinct script of a live portable rule in a binding part. `canon check` reports
`checks_stale` when the declaration's profile, its effective keys, or its declined parts have
changed since the last sync.

#### Distance at a later canon version

Distance is how far a pin is from a later canon version, as `canon check` and `canon status`
report it ([Check](reference/check.md)). `inapplicable` means both trees have the
same binding parts, with the same binds, applies and lifecycle status. They also have the same
binding rules and principles, by id, part, state and last changed version.

Moving a rule into or out of those parts gives `behind`. A missing pinned commit, an unreadable
tree or a pre-conversion pin also gives `behind`. An adopter at an inapplicable distance needs no
sync task.
