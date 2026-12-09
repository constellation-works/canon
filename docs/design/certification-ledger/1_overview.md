---
title: "Overview: certification ledger"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-08
status: Draft
feature: certification-ledger
type: design
doc_role: overview
stage: designing
next: "The owner reviews the draft and answers its five open points; nothing is built before that."
summary: "Draft, not accepted: a record in the adopter's repository of which files a reader has checked against which standard version, a command that lists the files still due, coldest first, and a command that writes a row, so a periodic sweep of the rules no machine checks converges."
---

# Overview: certification ledger

Draft, not accepted. Nothing here is built.

A rule in a canon is enforced one of three ways: by a script the canon ships, by a gate the
adopter owns, or by a reader. The first two see every file each time they run. A reader sees
the lines a change touches, so code that predates a rule, or that no change has touched since,
is never read against it. The owner asked for a sweep that reads the oldest unchecked modules
of each repository against a standard every few hours, built on a canon feature that records
what has been certified and what was found. This design is that record and the two commands
around it. The sweep is run by an adapter and is designed apart
([2_design.md §8](2_design.md#8-what-an-adapter-consumes)).

## 1. Motivation

The owner still sees source that reads differently from one repository to the next, after
the source-style standard (STD-12) was adopted. Measured on 2026-12-08 across the
constellation repositories, the inconsistency has three sources, and the ledger answers the
third only:

| Source | Measured | What closes it |
|---|---|---|
| The standard is not adopted | Of 11 repositories holding Rust source, 5 do not adopt STD-12 (1,147 of 7,719 `.rs` files) | Adoption. Not this design |
| A machine could check the rule and the gate is off or holds old debt | Orbit's own checker reports about 8,700 findings of STD-12's mechanical rules at `b229dc4daf`: 7,100 of layout in 1,880 of its 5,285 `.rs` files and 1,600 of naming, down from the 19,023 its gate recorded when it was adopted | The gate, and a script-driven paydown. Not this design |
| Only a reader can check the rule | 189 of the 294 live rules in the ten standards vendored here are checked by a reader in whole (138) or in part (51); in STD-12, 9 of 27 | A sweep that reads each file once and remembers it: this design |

A reader costs model time per file, so a sweep without a record either re-reads unchanged
code forever or never returns to code that drifted. Orbit already runs one such sweep, over
stale code comments, with a ledger of its own. That ledger is the precedent, and its record
shows what a second sweep should keep and change
([2_design.md §9](2_design.md#9-precedent-orbits-comment-sweep)).

## 2. Core concepts

- **Reader-checked rule.** A live rule whose `check` is `review`, or `local` with
  `partial = true`. The ledger is about these and no others.
- **Row.** One line per file and standard: the content it was read at, the standard's version
  then, the result, the date and the reader.
- **Holds.** A row holds while the file's content is the content it names and no
  reader-checked rule that binds the file was added or changed after its version.
- **Due.** A bound file with no row that holds. It is due for every reader-checked rule, or
  only for the rules added or changed since its row.
- **Open.** A row that holds and names rules the reader found broken and left. The file is
  not read again until it changes.
- **Sweep.** Whatever calls `canon due`, reads the batch, fixes or reports, and calls
  `canon certify`. canon starts no reader.

## 3. At a glance

Each part, with the observed need it answers. A part with no need is in
[section 6](#6-not-in-it).

| Part | Design section | The need |
|---|---|---|
| Which rules the ledger covers | [1](2_design.md#1-which-rules-a-reader-checks) | A script lists a repository's mechanical breaches in seconds; a reader finds them a file at a time |
| The ledger: a text file per standard in the adopter's repository | [2](2_design.md#2-the-ledger) | Every host and every tool must read the same record; the precedent's record is reachable only through one tracker |
| The key: path, content id, standard at version | [3](2_design.md#3-when-a-row-holds) | A date says when, never whether the bytes are still the ones read |
| Voiding by rule, not by version | [3](2_design.md#3-when-a-row-holds) | STD-12 reached version 9 in 13 days; 3 of the 9 touched a reader-checked rule |
| Files only; a directory is derived | [4](2_design.md#4-directories) | Every reader-checked rule of STD-12 is judged inside one file; a directory's hash changes with any file beneath it |
| The writer: `canon certify` | [5](2_design.md#5-canon-certify) | A reader's claim is not proof, so the tool fixes what a machine can and the claim lands through review |
| The due list: `canon due` | [6](2_design.md#6-canon-due) | The precedent returns to changed files first, and read 81 paths in 78 runs |
| Violations: fixed, or an open row and a task | [7](2_design.md#7-violations) | A file with a known finding must not be read again each run, and canon keeps no tracker |

## 4. Open points for the owner

Each has one recommendation. The design text assumes the recommendation.

1. **Where the ledger lives.** In the adopter's repository, as the adopter's own files beside
   `canon.toml`, and not in the vendored directory or canon's data directory.
   *Recommended.* The repository is the one store every host shares, the rows travel with
   the code they describe, and a row lands through the same review as a change. The cost is a
   commit for every sweep, clean ones included: at four sweeps a day, four pull requests a
   day in each repository.
2. **Who may write a certification, and what it is worth.** Anyone, through `canon certify`,
   which takes the paths and the result from the caller and computes the content id and the
   version itself. A row is an attributed claim, never proof. *Recommended:* no second
   reader at the start. The signal that would add one is a `miss` filed against a file whose
   row holds.
3. **How violations are recorded.** Fixed in the sweep's own change when the fix is small;
   otherwise an open row naming the rules, and a task in the adopter's tracker that holds the
   detail. A finding the owner accepts is a deviation, and a rule that proved wrong is a gap,
   both as today. *Recommended:* canon keeps no store of findings.
4. **What a directory certification means.** Nothing is certified but files. A directory
   reads as so many of its files certified, and one changed file makes that file due and no
   other. *Recommended.* A rule judged across files would need a row keyed by a tree's hash;
   no reader-checked rule of STD-12 is one.
5. **Whether a new version of a standard voids its rows.** Only for the reader-checked rules
   that version added or changed, read from `rules.toml`. *Recommended.* Voiding by whole
   version would have made every file due eight times in thirteen days, six of them for
   nothing.

One point is outside this design and bears on its value: the first two rows of the table in
section 1 are larger than the third, and neither needs a ledger.

## 5. Build order

1. The ledger format and `canon certify`, with the format's section in `docs/format.md` and
   the lint of a ledger.
2. `canon due`, with its totals.
3. The two tools on the MCP surface and in the Orbit plugin.
4. A trial by hand on this repository (288 `.rs` files): a few batches, to learn what share
   of files a reader finds clean and what a file costs. Both are unmeasured, and they decide
   the batch size the sweep should use.

The Orbit auto-task that sweeps on a schedule is its own task, after step 4.

## 6. Not in it

- **Mechanical rules.** A rule a script can check gets a gate. The ledger holds no row for
  one, whatever its text says.
- **Directory rows.** [Section 4 of the design](2_design.md#4-directories).
- **A store of findings.** Detail lives in the task that fixes it.
- **A second reader.** No false certification has been observed yet.
- **Carrying a row across a reviewed change.** A change's review reads a diff, and three of
  STD-12's reader-checked rules are about the whole file.
- **Partial reads.** A row is for a whole file. A file too large to read whole stays due.
- **A scheduler, a reader, or any model in the tool.** The adapter has them.
- **Adoption and gate debt.** The first two rows of the table in section 1.

## Task References

No public task is filed yet. The request and its tracking are in the private tracker.
