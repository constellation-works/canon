---
title: "Vision: canon"
owner: claude
created_date: 2026-12-06
updated_date: 2026-12-06
status: Draft
feature: 0-canon
type: design
doc_role: vision
summary: "Where canon is heading, rules that work like inheritance: a root canon holds what binds everywhere; each adopter inherits a rule, overrides it or leaves it out and keeps rules of its own; a rule that worked in one adopter can be requested for the root and then reaches the rest; and a root rule that adopters override or nobody uses fades"
---

# Vision: canon

Bearing: a direction, not a commitment. The owner set the direction on 2026-12-06, and
[the outcome](#1-outcome) states it in this document's words; the owner's own wording is
kept in the private record. The rest of that section and the
[open questions](#2-open-questions) are a draft the owner has not reviewed. Nothing here is
approved to build. The approved design is in [1_overview.md](1_overview.md) and
[2_design.md](2_design.md), and this page says where the two differ.

## 1. Outcome

Rules work like inheritance in an object-oriented design. The root canon codifies what holds
everywhere, and its owner is the main lawmaker. Each adopter inherits a root rule, overrides it, or leaves it out, and keeps
rules of its own. The owner compares it to federal and state law.

Rules also travel upward. An adopter can ask for a rule that has worked for it to become a
root rule. The other adopters vote on it, because each knows the conditions of its own
repository and the owner does not. A root rule reaches every adopter that inherits it. Good
practice spreads this way, and bad or outdated practice fades.

The aim is a system with just the right guardrails, pathways and processes for the whole
of it to evolve.

Four things are settled, all by the owner on 2026-12-06:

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

### What it is

A governance layer for repositories where agents write the code, in two levels: a root
canon and each adopter's own rules. Most of the lower half is in the approved design under
other names.

| In this direction | In the design today | What is missing |
|---|---|---|
| Inherit a rule | Adopt a standard at a pinned version | Nothing |
| Leave a rule out | Do not adopt the standard | It is a whole standard or none |
| Override a rule | A deviation: a decision in the adopter's docs, indexed in its `canon.toml` ([6.2](2_design.md#62-deviations)) | A deviation says the rule is not followed. It does not hold the rule followed in its place |
| A rule of the adopter's own | None. Such rules sit in instruction files, where the canon cannot see them | A place in the format, an id, and a record of whether the rule works |
| Ask for a rule to become a root rule | An inbox `gap` carrying proposed text ([7](2_design.md#7-learning-the-inbox)) | A request that carries a rule already in force and its record, the adopters' votes on it, and the owner's veto |
| A root rule reaches the rest | `canon sync` | Nothing |
| A rule fades | The upkeep pass: unused, unproven and contested rules ([8](2_design.md#8-upkeep-keeping-the-canon-small)) | Nothing for root rules. Nothing at all for an adopter's own |

### Who it is for

- The owner of the root canon, who should not have to write every rule from the top, or
  know every repository's conditions to judge one.
- Whoever runs an adopting repository. In the constellation that is the repository's
  resident agent. They decide what the repository inherits and adds, and propose what it
  overrides.
- An agent that needs to know which rules bind the change in front of it, at both levels,
  and why each one exists.
- A reader of a public adopter who meets a rule and wants its source and its history.

### What it is not

- A rulebook. The tool ships no rules, and a new root canon starts empty.
- A deep hierarchy. Two levels, a root and an adopter. Each level added makes it harder to
  say which rule binds a change.
- A way to escape a rule quietly. An override takes the owner's approval, and it is a
  record the root can read, with its reason.
- A rule language, an enforcement engine or a model. A rule is prose, its check is a
  script, and the agent in the session drafts.

### What done looks like

1. A correction the owner makes once is a rule in every adopter that inherits it, after one
   approval and one sync.
2. An adopter overrides a root rule with a rule of its own, on the owner's approval, and
   the root lists every override of every rule with its reason. An override of a final
   rule is refused by the tool.
3. A rule that began in one adopter becomes a root rule on a majority vote of the
   adopters, each vote resting on that adopter's own analysis. The owner sees the result
   and the reasons, and does nothing unless it is to veto. The rule reaches the other
   adopters at their next sync, and the first adopter's copy then points at the root rule.
4. A request that fails the vote is still taken up by the adopters that voted for it.
5. A root rule that most adopters override, or that none uses, is changed or retired in an
   upkeep pass. The rule count falls in some passes; at the measurement in the overview's
   [motivation](1_overview.md#1-motivation) no rule had ever been retired.
6. For any rule in any adopter, "is this enforced here, and by what" has an answer from
   the tool.
7. A second owner starts a root canon from empty with git alone and grows it the same way.

### The smallest version that proves it

Two things, inside the constellation, once its canon runs on `canon` alone (steps 8 and 9 of
the [build order](1_overview.md#6-build-order)):

- One rule goes the whole way round. It is recorded as one adopter's own rule, stays in
  force there long enough to have a record, is requested for the root, is voted on, and
  reaches the other adopters.
- One root rule leaves or changes on the evidence of its overrides.

If neither can be done from the record, without the owner reconstructing what happened,
the direction is not yet supported by the mechanism.

### What would change the direction

- Adopters override so much that the root binds little. Then the root holds the wrong
  rules, or the wrong level is writing them.
- No adopter's rule is ever requested for the root. Then rules still come only from the
  top, and the lower level is bookkeeping.
- Votes divide by the model an adopter runs on and not by the repository. Then a vote
  measures the model and not the rule.
- The same rule exists under different words in several adopters and nothing notices.
  Then spreading needs more than a request.

## 2. Open Questions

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
9. **How is a rule's use measured when nobody cites it?** The design's
   [limitations](2_design.md#16-limitations) say signals undercount. Fading depends on
   this at both levels.

## 3. References

**Project-internal**

- [1_overview.md](1_overview.md): the problem, the six principles and what was decided at
  approval.
- [2_design.md](2_design.md): [adopting](2_design.md#5-adopting),
  [deviations](2_design.md#62-deviations), [the inbox](2_design.md#7-learning-the-inbox),
  [upkeep](2_design.md#8-upkeep-keeping-the-canon-small) and
  [status and health](2_design.md#10-status-and-health).
- [4_decisions.md](4_decisions.md)

## Task References

No task is cited here. Task ids stay in the tracker.
