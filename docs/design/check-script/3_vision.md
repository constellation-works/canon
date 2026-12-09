---
title: "Vision: check script"
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-08
status: Accepted
feature: check-script
type: design
doc_role: vision
summary: "Every rule a machine can check is checked by one script the canon owns, the same in every adopter, and each adopter's debt is a figure that only goes down."
---

# Vision: check script

A direction, not a plan. The owner approved the design on 2026-12-08; the questions below are open.

## 1. Outcome

Every rule a machine can check is checked by one script the canon owns. An adopter writes no
gate for a canon rule and cannot hold a different one. A rule that changes reaches every
adopter with its check, and what each adopter still owes is a figure in its repository that
only goes down. What is left for a reader is judgement.

## 2. Open Questions

1. Should the canon's owner be able to run a script from an unpublished revision against
   each adopter, to see what a change would find before it is published? It was done by hand
   once, for one version of STD-12.
2. Should the vendored copy be signed, so the checksum list becomes provenance?
3. Does a whole-tree run stay fast enough on the largest adopter, or does a script need a
   list of paths?
4. When a fixer is wanted in a second repository, does it ship with the script or apart?
5. Should `canon health` count a `local` rule with no declared gate as a gap an adopter is
   asked to close?

## 3. References

**Project-internal**

- [Overview](1_overview.md)
- [Design](2_design.md)
- [The format](../../format.md): `checks/` (§5), the vendored copy (§7), `rules.toml` (§4)
- [The project design](../0-canon/2_design.md): check kinds (§3.4), deviations (§6.2), local
  gates (§6.3)

## Task References

No public task is filed yet.
