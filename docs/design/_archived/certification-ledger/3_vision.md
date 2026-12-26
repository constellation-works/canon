---
title: "Vision: certification ledger"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-26
status: Deprecated
feature: certification-ledger
type: design
doc_role: vision
summary: "Every file a standard binds has been read once against the rules no machine checks, a change to a rule or a file costs one small read, and the owner can see how far each repository is."
---

# Vision: certification ledger

A direction, not a plan. The owner approved the design on 2026-12-10; the questions below are
open.

## 1. Outcome

Every file a standard binds has been read at least once against the rules no machine can
check, in every repository that adopts the standard. After that first pass, a changed rule
costs a read of that rule, and a changed file costs a read of that file. The owner can ask
any repository how much of it has been read and which rules are found broken most, and the
answer comes from a file in the repository.

Rules leave the ledger as they gain gates. A reader-checked rule that the open rows show
broken often is a candidate for a script, and the ledger shrinks toward the rules that are
judgement and nothing else.

## 2. Open Questions

1. Should the review of a change carry a row forward, so a certified file stays certified
   when a reviewed change touches it? In a busy repository nothing else lets the ledger cover
   the hot files. A diff does not show the whole-file rules, so the carried row would be
   weaker than a read.
2. What share of clean verdicts is wrong, and by which reader? A `miss` filed against a file
   whose row holds would measure it. Nothing looks for one today.
3. Does a rule judged across files need a row keyed by a tree's hash, and for which rules?
4. Should Orbit's comment sweep become a standard's rules and use this ledger, so there is
   one sweep and one record?
5. Should `canon health` read the ledgers of the adopters it already visits, to show
   coverage across a fleet beside its check coverage?
6. If a pull request for each sweep proves too many, should the rows live on a ref of their
   own in the same repository? Content ids are the same on every branch, so the rows do not
   belong to one.

## 3. References

**Project-internal**

- [Overview](1_overview.md)
- [Design](2_design.md)
- [The project design](../../0-canon/2_design.md): check kinds (§3.4), resolving the rules for a
  change (§6.1), deviations (§6.2), local gates (§6.3), status and health (§10)

## Task References

No public task is filed yet.
