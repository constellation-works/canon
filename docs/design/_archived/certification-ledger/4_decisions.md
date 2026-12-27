---
title: "Decisions: certification ledger"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-26
status: Deprecated
feature: certification-ledger
type: design
doc_role: decisions
summary: "Decisions for the certification ledger: it lives in the adopter's repository, anyone may write a row, canon stores no findings, only files are certified, a new version voids rows rule by rule, and the ledger's directory is fixed."
---

# Decisions: certification ledger

A decision is recorded here by title, with what forced it, what was chosen and what it costs.
The owner approved the design and the first five choices together on 2026-12-10, each as the
draft recommended. The sixth was made as the build started. The mechanisms are in
[2_design.md](2_design.md).

## The ledger lives in the adopter's repository

**Recorded:** 2026-12-10 · no public task · approved by the owner with the design
**Principles:** CP-1 over CP-4: every host reads one record and each claim passes review, at the price of a commit for every sweep.

### Context

Sweeps of one repository may run on several hosts, and each must see what the others read.
canon's data directory is local to a host. The vendored directory is shared, but it is a byte
copy that `check.sh` verifies and nobody edits.

### Decision

The ledger is the adopter's own files beside `canon.toml`, one per standard. A record about an
adopter's code that every host must agree on lives in that adopter's repository, not in
canon's data directory and not in the vendored copy.

### Consequences

- Rows travel with the code to a branch, a fork or a fresh clone, and land through its review.
- Cost: every sweep is a commit, a clean one included: at four sweeps a day, four pull
  requests a day in each repository.

## Anyone may write a row, and a row is a claim

**Recorded:** 2026-12-10 · no public task · approved by the owner with the design
**Principles:** CP-1, CP-2: a row says exactly what is claimed and by whom, and a second reader waits until a false row is seen.

### Context

A row records that a reader found no breach of rules no machine can check, so nothing can
prove it. A second reader confirming each row was the alternative, at twice the reading.

### Decision

Any caller may write a row through `canon certify`. The caller supplies the paths, the result
and the reader's label; the tool computes the content id and the version. No second reader
confirms a row. The signal that reopens this is a `miss` filed against a file whose row holds.

### Consequences

- The rows of a reader found unreliable can be withdrawn by its label.
- Cost: a wrong clean row keeps its file out of the sweep until the file or a rule changes,
  and nobody is asked to look for one.

## canon stores no findings

**Recorded:** 2026-12-10 · no public task · approved by the owner with the design
**Principles:** CP-7, CP-3: the adopter's tracker already holds work to do, so canon does not keep a second one.

### Context

A reader finds breaches it does not fix. canon could store each one with its line and detail,
or leave that to the tracker the adopter already has.

### Decision

The ledger names only the rules a file was left breaking. The detail goes to the adopter's
tracker, an accepted finding is a deviation, and a rule that proved wrong is a gap. A request
to keep more about a finding in canon is answered by this entry.

### Consequences

- Nothing has to be kept in step with a tracker, and no line number goes stale.
- Cost: canon cannot say what is wrong in an open file, and a breach found and fixed in one
  change is not counted.

## Only files are certified

**Recorded:** 2026-12-10 · no public task · approved by the owner with the design
**Principles:** CP-5: every reader-checked rule of the standard measured is judged inside one file.

### Context

The request was for a sweep of modules. A row for a directory, keyed by its tree hash, would
be void when any file beneath it changed, and more than half of the busiest adopter's source
files had changed in the week it was measured.

### Decision

A row is for one file. A directory's state is counted from its files, and a module is how a
batch is grouped.

### Consequences

- One changed file makes that file due and no other.
- Cost: a rule judged across files has no row, so the ledger cannot cover one.

## A new version voids rows rule by rule

**Recorded:** 2026-12-10 · no public task · approved by the owner with the design
**Principles:** CP-4, CP-5: a read is spent only where a rule changed, as measured over one standard's nine versions.

### Context

A version of a standard changes when any of its rules does. Voiding every row at each version
is the simpler test. Of one standard's nine versions, six changed nothing a reader checks.

### Decision

A row stops holding when a reader-checked rule that binds its file was added or changed, by
`rules.toml`, after the row's version. The file is then due for those rules only.

### Consequences

- A version that changes only mechanical rules costs no reading.
- Cost: the test trusts `added` and `changed`, so a rule whose `added` is `unknown` never
  makes a file due.

## The ledger's directory is fixed

**Recorded:** 2026-12-10 · no public task · changes the approved design before it was built
**Principles:** CP-3 over CP-2: the ledger is found the way `canon.baseline` is, and a name of the adopter's choosing waits for one who needs it.

### Context

The approved design named the ledger's directory by a new `[adopt] certified` key. The
[format](../../../format.md) lets only a later format add a key, so the key needed format 3 or a
broken promise, and no adopter has asked for another name.

### Decision

The directory is `canon.certified/` beside `canon.toml`, and no key names it. A later format
may add one.

### Consequences

- The ledger ships without a new format version, and one path is the ledger in every
  repository.
- Cost: an adopter that already uses that name for something else cannot move the ledger.

## Task References

No public task is filed yet.
