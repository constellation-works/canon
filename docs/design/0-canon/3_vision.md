---
title: "Vision: canon"
owner: claude
created_date: 2026-12-06
updated_date: 2026-12-31
status: Draft
feature: 0-canon
type: design
doc_role: vision
summary: "Where canon is heading, rules that work like inheritance: a root canon holds what binds everywhere; each adopter inherits a rule, overrides it or leaves it out and keeps rules of its own; a rule that worked in one adopter can be requested for the root and then reaches the rest; and a root rule that adopters override or nobody uses fades"
---

# Vision: canon

Bearing: a direction, not a commitment. The owner set the direction on 2026-12-06, and
[the outcome](#1-outcome) states it in this document's words; the owner's own wording is
kept in the private record. The [open questions](#3-open-questions) are a draft the owner
has not reviewed. Nothing here is
approved to build. The approved design is in [1_overview.md](1_overview.md) and
[2_design.md](2_design.md), and this page says where the two differ.

## 1. Outcome

Rules work like inheritance in an object-oriented design. The root canon codifies what holds
everywhere, and its owner is the main lawmaker. Each adopter inherits a root rule,
overrides it, or leaves it out, and keeps rules of its own. The owner compares it to
federal and state law.

Rules also travel upward. An adopter can ask for a rule that has worked for it to become a
root rule. The other adopters vote on it, because each knows the conditions of its own
repository and the owner does not. A root rule reaches every adopter that inherits it. Good
practice spreads this way, and bad or outdated practice fades.

The aim is a system with just the right guardrails, pathways and processes for the whole
of it to evolve.

## 2. What the owner has settled

Four things, all on 2026-12-06:

- **A rule becomes a root rule by vote, and the owner can veto.** Each adopter reads the
  request, analyses it against its own repository and votes yes or no. A majority makes it
  a root rule. Short of a majority, the adopters that want the rule take it as their own.
  The owner takes no part until the result, and can then veto it.
- **The vote is for spreading, and the owner stays the lawmaker.** The vote exists so that
  good practice reaches the root without waiting for the owner to write it. It is one more
  way for a rule to arrive, beside the owner's own. The owner writes, changes and retires
  root rules as before and has the last word, as a supreme court does. A vote adds a rule
  and does nothing else: it does not change one, retire one or mark one final. This
  qualifies the approved design's third principle, that only the owner changes a rule, by
  that one path.
- **A root rule can be final.** The owner marks it, and a final rule cannot be overridden.
  The first to be marked are the rules that protect a record or a security boundary.
- **An override needs the owner's approval.** Whoever runs an adopter proposes it and the
  owner decides.

## 3. Open Questions

1. **What else is final, and can the mark come off?** The first final rules are those that
   protect a record or a security boundary. An adopter that does not adopt a standard
   escapes every rule in it, a final one included. Does a final rule bind every adopter
   whatever it adopts?
2. **Does an adopter's own rule need approval?** An override does. A rule that overrides
   nothing is decided by whoever runs the adopter. Does the owner approve it, or only see
   it?
3. **Who votes, and a majority of what?** One vote for each adopter, or for each adopter
   the rule would bind. A repository with no Rust has nothing to say about a Rust rule.
   What a vote carries beside yes or no also needs settling: the analysis it rests on, and
   the model that made it.
4. **Does a passed vote wait for the owner?** A veto can be a window after which the rule
   takes effect, or a step the result waits at. A window lets a rule reach every adopter
   while the owner is away.
5. **What makes a rule successful enough to ask for?** Time in force, misses since it was
   written, a gate that passes, a second adopter taking it up unasked. The request needs a
   record to point at, so the record has to exist first.
6. **How is an adopter's own rule cited?** `STD-nn §Rn` names one canon's rule, and the
   overview lists a second canon per adopter as [not in the design](1_overview.md#7-not-in-it).
   This direction needs a second level, so that line would change, and a rule that moves to
   the root needs its old id to point at the new one.
7. **Can one rule be left out?** Today an adopter takes a whole standard or none. Leaving
   out one rule is a deviation with no replacement.
8. **Does an override outlive a change to the rule it overrides?** `canon sync` already
   lists a deviation whose rule changed. Should the override lapse until it is decided
   again?
9. **How is a rule's use measured when nobody cites it?** Nothing measures it: the signals
   that once counted use were [removed](4_decisions.md#upkeep-health-and-foresight-are-removed)
   with the upkeep pass. Fading depends on this at both levels.

## 4. References

**Project-internal**

- [1_overview.md](1_overview.md): the problem, the six principles and what was decided at
  approval.
- [2_design.md](2_design.md): [adopting](2_design.md#5-adopting),
  [deviations](2_design.md#62-deviations), [the inbox](2_design.md#7-learning-the-inbox),
  [the budget](2_design.md#8-keeping-the-canon-small) and
  [status](2_design.md#10-status).
- [4_decisions.md](4_decisions.md)

## Task References

No task is cited here. Task ids stay in the tracker.
