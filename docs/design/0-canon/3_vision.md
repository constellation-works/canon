---
title: "Vision: canon"
owner: claude
created_date: 2026-12-06
updated_date: 2026-12-06
status: Draft
feature: 0-canon
type: design
doc_role: vision
summary: "Where canon is heading, as a proposal: an owner corrects a thing once, the correction becomes a rule in every adopter and a check where a machine can see it, the rule set shrinks as well as grows, and anyone can start an empty canon with git alone."
---

# Vision: canon

Bearing: a proposal. The owner approved the design in [1_overview.md](1_overview.md) and has
not reviewed this page. It states the direction the design moves in, so that a change to a
mechanism can be judged against it. Nothing here is approved to build.

## 1. Outcome

An owner who directs agents corrects a thing once. The correction becomes a rule with its
reason, the rule reaches every repository that adopted it, and where a machine can see the
fault the rule becomes a check. A rule that no longer earns its place leaves. The set stays
small enough that an agent reads the part that binds its change and a person can read all of
it.

### What it is

A governance layer for repositories where agents write the code: a canon of versioned rules,
a pinned copy in each adopter, an inbox for what the rules missed, and an upkeep pass that
retires and merges. It is a mechanism. Each owner grows their own rules from their own
incidents.

### Who it is for

- An owner who runs agents across more than one repository and has made the same correction
  twice.
- An agent that needs to know which rules bind the change in front of it, and why each one
  exists.
- A reader of a public adopter who meets a rule and wants its source, its history and the way
  to propose a change.

### What it is not

- A rulebook. The tool ships no rules and a new canon starts empty.
- A rule language or an enforcement engine. A rule is prose and its check is a script.
- A registry of canons, or a way to layer several canons on one repository.
- A model. The agent in the session drafts; the tool validates and writes.

[Not in it](1_overview.md#7-not-in-it) gives the reasons.

### What done looks like

The figures are the ones measured on 2026-11-29 in the overview's
[motivation](1_overview.md#1-motivation).

1. A correction the owner makes in one session is a rule in every adopter after one approval
   and one sync, and its inbox item names the canon version that answered it.
2. For any rule in any adopter, "is this enforced here, and by what" has an answer from the
   tool. At the measurement 165 of 334 rules were review-only, and whether a gate existed in
   a given adopter was recorded nowhere.
3. The rule count falls in some upkeep passes. No rule had ever been retired at the
   measurement, so the first retirement is the first evidence.
4. The share of rules that came from an incident can be reported, because the origin is a
   field.
5. The program's headline measure, how often someone still has to ask, is collected by the
   tool and not by hand.
6. A second owner starts a canon from empty with git alone, answers the foresight questions
   and adopts the canon in one repository without reading the constellation rules.
7. The constellation canon is public, so every vendored rule links to a source its reader can
   open.

### The smallest version that proves it

The constellation canon and its adopters run on `canon` alone: the umbrella's standards tools
are removed and the canon is in its own public repository (steps 8 and 9 of the
[build order](1_overview.md#6-build-order)), and one upkeep pass has retired or merged at
least one rule. Lines 1 to 5 and line 7 can be read from that.

Line 6 needs someone else. Nothing short of it tests the claim that the mechanism is worth
having without the rules.

### What would change the direction

- A second owner cannot start without borrowing the constellation rules. Then the question
  lists are not enough, and "a mechanism, not a rulebook" has to be looked at again.
- Rule counts keep growing through upkeep passes. Then a warning in the diff is too weak a
  budget.
- Signals stay too thin to pick candidates for retirement, because agents follow rules
  without citing them. Then upkeep needs a source other than citations.

## 2. Open Questions

1. **When does a review-only rule become a check?** Today the owner decides rule by rule.
   Should the tool propose it when the inbox shows the same rule missed more than once?
2. **How is a rule's use measured when nobody cites it?** The design's
   [limitations](2_design.md#16-limitations) say signals undercount.
3. **Is a declared gate enough?** An adopter's local gates are declared and not verified.
   Should a check's run be recorded where `canon status` can read it?
4. **Does the inbox stay on one host?** The built-in inbox is local. The adapters carry it
   further for an owner who runs Orbit and scribe; an owner without them has one machine.
5. **Layered canons.** An organisation's canon under a repository's own needs a prefix in
   every citation and has no user today. What would the first user look like?

## 3. References

**Project-internal**

- [1_overview.md](1_overview.md): the problem, the six principles and what was decided at
  approval.
- [2_design.md](2_design.md): [the inbox](2_design.md#7-learning-the-inbox),
  [upkeep](2_design.md#8-upkeep-keeping-the-canon-small),
  [foresight questions](2_design.md#9-foresight-questions) and
  [status and health](2_design.md#10-status-and-health).
- [4_decisions.md](4_decisions.md)

## Task References

No task is cited here. Task ids stay in the tracker.
