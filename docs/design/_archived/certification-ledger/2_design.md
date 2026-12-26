---
title: "Design: certification ledger"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-26
status: Deprecated
feature: certification-ledger
type: design
doc_role: design
summary: "Which rules a reader checks, the ledger file and its row, when a row holds, `canon certify` and `canon due`, how a finding is recorded, what a sweeping adapter consumes, and what Orbit's comment sweep shows."
---

# Design: certification ledger

The owner approved this design on 2026-12-10. Command names, flags, file names and error
codes are proposals, and the build settles them with goldens. What this document says canon does today was read from
[`docs/format.md`](../../../format.md), [`docs/usage.md`](../../../usage.md) and the
[project design](../../0-canon/2_design.md), not from the code; section 10 lists what was
measured and what was not.

## 1. Which rules a reader checks

A rule's `check` in the pinned `rules.toml` decides who sees a breach of it, and so whether
the ledger has anything to say:

| `check` | Who sees a breach | In the ledger |
|---|---|---|
| `portable` | The canon's script, which the vendored `check.sh` runs over the working tree | No |
| `local` | The gate the adopter owns | No |
| `local` with `partial = true` | The gate for part of the rule, a reader for the rest | Yes |
| `review` | A reader | Yes |

A file's **rule set** for a standard is the live rules with `check = "review"` or
`partial = true`, in each standard `canon resolve --paths <file>` reports as binding the
path. One resolution serves a change and a sweep, so a file is swept against the rules a
change to it would be pointed at.

**Need.** A script answers for every file each time it runs and costs nothing per file. A
reader costs model time per file. Orbit's checker lists about 8,700 breaches of STD-12's
mechanical rules across 5,285 files in one run; a reader would meet them a few files at a
time. So a mechanical rule gets a gate, and a `local` rule with no gate is a missing gate or a
recorded debt, never work for a sweep. `canon health` already reports check coverage per
adopter from `[adopt.gates]` ([project design §10](../../0-canon/2_design.md#10-status-and-health)),
and this design adds nothing to it. That reading has no gates to count today: none of the 13
adopter declarations read on 2026-12-08 holds an `[adopt.gates]` table, including the
repositories whose CI runs the source-style script.

Of the 294 live rules in the ten standards vendored in this repository, 138 are `review` and
51 are partial. In STD-12 they are R6, R7, R8, R9, R10, R17, R24 and R25, and the content
clause of R18.

## 2. The ledger

One text file per standard, in the adopter's repository: `canon.certified/STD-nn.tsv` beside
`canon.toml`. The directory's name is fixed, as `canon.baseline` is
([4_decisions.md](4_decisions.md#the-ledgers-directory-is-fixed)). The first line names the
format; every other line is a row, tab-separated, sorted by path bytes, one row per path:

```
# canon certified 1 STD-12
crates/app/src/note/list.rs	3b18e512dba79e4c8300dd08aeb37f8e728b8dad	9	clean	2026-12-09	claude-fable-5-2
crates/app/src/note/mod.rs	9d1dcfdaf1a6857c5f83dc27019c7600e1ffaff8	7	open:R24,R25	2026-12-02	codex
```

| Field | Meaning |
|---|---|
| Path | A tracked regular file, relative to the repository root |
| Content id | The git blob id of the file as it was read |
| Version | The standard's pinned version when it was read |
| Result | `clean`, or `open:` and the rules found broken and left, as `Rn` |
| Date | The day of the read, UTC. Shown to people; no rule reads it |
| Reader | The label the caller gave: a model, a crew or a person |

A row says: this reader read this content against every rule in the file's rule set as of
this version, and found no breach, or these.

The file holds the present state only. A row replaces the earlier row for its path, and
git's history of the file is the log.

**Why the adopter's repository.** Three needs. Every host that sweeps must see the same rows,
and the repository is the one store they all share: canon's own data directory is local to a
host, which the project design already lists as a limit of the inbox. A row describes bytes
in this repository, so it should move with them to a branch, a fork or a fresh clone. And a
reader's claim should pass the same review as a change, which a pull request gives and a data
directory does not.

**Why not the vendored directory.** `[adopt] path` is a byte copy that `check.sh` verifies
against `SHA256SUMS`, where a file the sync did not write is reported as unlisted, and the
managed block tells agents never to edit it. The ledger is the adopter's own record and
changes on its own clock, as `canon.toml` does.

**Why one line per row.** Orbit would hold about 5,500 rows for STD-12, about 0.7 MB.
A line per row lets git merge two sweeps that touched different files, and keeps a sweep's
diff to the rows it wrote.

A conflict in a ledger file is settled by taking either side. Losing a row is always safe: it
makes one file due again.

## 3. When a row holds

A row holds while all of these are true:

1. The file's content id equals the row's.
2. The standard still binds the path.
3. The row's version is not above the pinned version.
4. No rule in the file's rule set has an `added` or `changed` version above the row's
   version.

When 1, 2 or 3 fails the file is due for its whole rule set. When only 4 fails it is due for
the rules added or changed since, and a read of those rules moves the row to the pinned
version.

A row never expires by date.

**Need for the content id.** The precedent decides whether a file changed by walking commits
since the one it recorded. A content id needs no history, survives a squash or a rebase
unchanged, and makes a reverted file certified again without a read.

**Need for voiding by rule.** A version of a standard changes when any rule changes. STD-12
went from version 1 to 9 between 2026-11-25 and 2026-12-08, and three of those versions
touched a reader-checked rule (1 published them, 2 changed R6, 3 added R24 and R25). The
other six changed mechanical rules, the layout of the standard or its binds. Voiding by whole
version would have made every file due six times for nothing. `rules.toml` already records
`added` and `changed` per rule, so the narrower test costs no new bookkeeping.

**Need for the path.** R24 judges a file against its name, and a standard binds by path
glob, so the same bytes at another path are another question. A renamed file is due.

## 4. Directories

The ledger has no row for a directory. A directory's state is derived: of the files a
standard binds beneath it, how many have a row that holds, how many are open and how many
are due. When one file changes, that file is due and its neighbours keep their rows.

The owner asked for modules. A module is how a batch is filled, not what is certified:
`canon due` takes the directory holding the coldest due file and returns that directory's due
files together before moving to the next directory, so a reader meets a module's files side
by side.

**Need.** Every reader-checked rule of STD-12 is judged inside one file. A row keyed by a
directory's tree hash would be void the moment any file beneath it changed, and in Orbit
2,813 of 5,285 Rust files changed in the seven days before 2026-12-08. Whether reading a
module's files together finds more than reading them apart is unmeasured.

## 5. `canon certify`

```sh
canon certify --standard STD-12 --by <reader> <path>...
canon certify --standard STD-12 --by <reader> --open R24,R25 <path>...
```

It writes one row per path into the standard's ledger file and removes the rows of paths that
are no longer tracked or bound. The caller supplies the paths, the result and the reader's
label. The tool supplies the rest: the content id it computes from the file as it stands in
the working tree, the version from the pin, and the date.

It writes nothing and fails when any path is not a tracked regular file beneath the root, is
inside the vendored directory, or is not bound by the standard; when the standard is not
adopted or has no vendored copy; when a rule named by `--open` is not in that file's rule
set; when the ledger file cannot be parsed; or when `--by` is empty. One call is all or
nothing. It takes the repository lock `sync` takes, and is audited as other writes are.

**What a row is worth.** A row is a claim by a named reader. No machine can check it,
because a rule a machine could check is not in the ledger. The tool makes the claim exact
(these bytes, this version, this reader) and the repository's review makes it visible. That
is the standing this tool already gives an adopter's gates, which are declared and not
verified, and an owner's approval, which it records and cannot prove.

**Need.** In the precedent the reader composes its own ledger, commit ids included, and
attaches it to its task as an artifact. Here the reader cannot write a content id or a
version, only ask for a row, and the row is a line in a diff.

Deleting a row by hand is valid. It is how a reader later found unreliable is withdrawn: the
rows carry its label.

## 6. `canon due`

```sh
canon due
canon due --standard STD-12 --limit 6 --lines 1500 --skip 'crates/store/**' --json
```

A read. It writes nothing and is not audited.

For each adopted standard, or the ones `--standard` names, it prints totals: files bound,
rows that hold and are clean, rows that hold and are open, and files due. These are the
owner's answer to how much of a repository has been read.

Then it prints a batch of due files, bounded by `--limit` files and `--lines` lines, both
with defaults:

- **Candidates.** Tracked files bound by the standard that are due under section 3. The
  vendored directory is never a candidate: its scripts match a source glob and are the
  canon's bytes. `--skip` globs remove paths the caller knows other work holds.
- **Order.** Coldest first: by the date of the last commit that changed the path, oldest
  first, ties by path. A file never read and a file whose row stopped holding are ordered the
  same way.
- **Grouping.** By directory, as section 4 says.
- **For each file:** its path, its line count, the date it last changed, and for each
  standard why it is due (no row, content, or rules) and which rules to read (all, or the
  ones added or changed since its row).
- **For each standard:** the rule set as `canon resolve` indexes it, and the adopter's
  deviations on those rules with their `kind`, `scope` and decision, so the reader can tell a
  recorded exception from a breach.

A file longer than the line budget is returned alone. A ledger file that cannot be parsed
fails the command and names the line; nothing is guessed.

**Need for coldest first.** A cold file is the one a change's review will not reach, and its
row lasts. The precedent orders the other way, files changed since their last read first,
and in a repository that changes this fast it keeps returning to the same files: after 78
completed runs its ledger held 81 paths on 2026-12-08, 36 of them read at least twice, and
its latest run read one 15-line file that it had read eight days earlier. The order is the
likely cause and was not isolated from the others, its skips among them.

**Need for the bound and the skip.** A sweep is a task with a context budget, and two
writers must not hold one file. Both are the precedent's, and both worked.

In a shallow clone the dates stop at the graft. The command says so and orders by path.

## 7. Violations

A reader that finds a breach does one of three things:

| What the reader does | What the ledger holds |
|---|---|
| Fixes it in the same change | A `clean` row for the fixed content |
| Leaves it, because the fix is larger than a sweep should make | An `open:` row naming the rules |
| Cannot finish the file | No row; the file stays due |

An open row holds, so the file is not read again while it waits. The detail of a finding,
its line and what is wrong, goes wherever the sweep reports: a task in the adopter's tracker
when an adapter runs it, the command's caller otherwise. The change that fixes the finding
certifies the file in the same change, or the file is due again once it lands.

The two existing answers stay as they are. A finding the owner accepts becomes a deviation in
`canon.toml` with its decision. A rule that proved wrong or unclear in a real file becomes a
`gap` in the inbox.

**Need.** Without the open row a file with a known finding is the coldest due file on every
run. Keeping the detail out follows from what canon is: a tracker already exists where an
adapter runs, a line number is stale after the next edit, and a second store of findings
would have to be kept in step with the first.

What the ledger does not count is a breach found and fixed in one change: only the clean row
remains. The count of open rows by rule is the measure it gives of which reader-checked
rules are broken most, and so which deserve a gate.

## 8. What an adapter consumes

The Orbit auto-task is a separate task. What it needs from canon is this design's two
commands and nothing else:

| Step | From canon | The adapter's own |
|---|---|---|
| Pick the batch, before the task is admitted | `canon due --json` | The schedule, the limits, and `--skip` built from the files open tasks hold |
| Read and fix | The rule set and the deviations in that output | The reader: a crew and its instructions |
| Record | `canon certify`, clean or open | One fix task for each open file or module |
| Deliver | Nothing | The pull request that carries the fixes and the rows |

A repository with no `[adopt]`, or one that does not adopt the standard asked for, has no
batch. The adapter decides what to do with a file a reader cannot finish.

Whether the sweep also fixes mechanical findings in the files it has open is the adapter's
choice and needs nothing from the ledger: the adopter's checker recomputes them.

## 9. Precedent: Orbit's comment sweep

Orbit ships an auto-task that checks the oldest code comments for staleness, with a ledger
carried as a JSON artifact from one completed run to the next. Read on 2026-12-08:

| Its design | Kept or changed here |
|---|---|
| The batch is chosen by code before the task is admitted, never by the model | Kept: `canon due` |
| A batch bounded by files and lines | Kept |
| A file unchanged since its read is dropped | Kept, by content id in place of a commit walk |
| Files that open tasks hold are skipped | Kept, as `--skip` |
| A run that cannot read its ledger holds rather than guesses | Kept: the commands fail |
| The ledger is an artifact on completed tasks, found by scanning the newest 60 | Changed: a file in the repository, read by any tool |
| No version of what was checked: the standard is prose in the task's template | Changed: the pinned version, voided by rule |
| The reader composes the ledger itself and attaches it to its task | Changed: the tool writes the row, and it lands in a diff |
| Changed files first, then files never read | Changed: coldest first (section 6) |
| No coverage figure | Changed: totals in `canon due` |
| About 2,200 lines of selection and ledger code inside Orbit, for one check | Changed: the selection is canon's, for any standard |

Folding the comment sweep onto this ledger would need its rules to be a standard's. That is
not proposed here.

## 10. Verification

Before any build, the design rests on these readings, all taken on 2026-12-08:

- Rule counts by `check` from the ten `rules.toml` files vendored at this commit.
- STD-12's versions from its `CHANGELOG.md`.
- Adoption and declared gates from the `canon.toml` of 13 repositories.
- File counts and change rates from `git log` on each repository's `origin/agent-main`.
- Orbit's mechanical findings from its own `scripts/check-source-style.py`, `names` and
  `style` modes, on a snapshot of `b229dc4daf`.
- The precedent from its template, its selection code and the ledger of its latest
  completed run.

Not measured: what share of files a reader finds clean; what one file costs to read; whether
a reader's clean verdict is right; how `amend` records a change of a rule's `check` kind.
Build step 4 in the [overview](1_overview.md#5-build-order) measures the first two on this
repository before a schedule is set.

The build's tests follow the template: unit tests of the row grammar and the four conditions
of section 3, a golden for each command's help and output, and an integration test that
certifies a file, changes it, and reads it back as due.

## 11. Concerns & Honest Limitations

- **A row is a claim.** Nothing proves a reader read the file. The check on it is a later
  `miss` against a file whose row holds, and nobody is asked to look for one.
- **The sweep cannot keep up with a busy repository.** At six files a run and four runs a
  day a sweep reads 168 files a week. Orbit changed 2,813 Rust files in a week, so there the
  ledger will only ever cover the cold part: 2,472 files untouched for seven days, 249 for
  thirty. The smaller adopters are within reach: scribe's 534 files are 22 days of reading,
  this repository's 288 are 12. The batch size is the adapter's, and the totals show whether
  it is enough.
- **Every sweep is a commit.** A clean batch still changes the ledger, so a repository gains
  a pull request for each run. The precedent, with its ledger outside the repository, makes
  none for a clean run.
- **The ledger does not remove most of what the owner sees.** Unadopted repositories and
  mechanical debt are larger ([overview §1](1_overview.md#1-motivation)).
- **A change to the declaration does not make a file due.** A profile key added, a bind
  widened onto rules a file was not read against, or a deviation withdrawn leaves rows
  holding. Deleting the affected rows is the remedy.
- **`added = "unknown"` reads as old.** A rule the migration could not date never makes a
  file due by rule. R24 and R25 of STD-12 are two such rules.
- **A rule that becomes reader-checked without a normative change may be missed.** Unverified:
  whether `amend` sets `changed` when only a rule's `check` kind moves.
- **A file is read whole or not at all.** One too large for a reader stays due and returns
  each run unless the adapter skips it.
- **A rule judged across files has no row.** Section 4.
- **Coldest first starves hot files on purpose.** A file that changes weekly is never swept
  while a colder one is due. Its changes are reviewed; its whole is not.

## Task References

No public task is filed yet.
