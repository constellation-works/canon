---
title: "Overview: canon, a public tool for the rules agents follow"
id: DS-00
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-26
status: Accepted
feature: 0-canon
type: design
doc_role: overview
stage: designing
next: "Build step 2: canon amend, at parity with standards.amend, plus origin, check kind, merge and the budget warning."
summary: "Turn the constellation standards system into a public, standalone tool: a git-only CLI that keeps a canon of versioned rules, vendors pinned copies into adopting repositories, changes a rule only on the owner's approval, and ships a mechanism and question lists, never a rulebook."
---

# Overview: canon

The owner built the constellation rules from the bottom up, learning and fixing as the work went,
and holds that this is the right way to establish rules: better than adopting rules written by
someone else under different circumstances. Orbit, scribe and formation are public tools. The
standards system is the one part that is not, and the owner asked for it to be made into a tool
and a framework: a governance layer for agent orchestration, where a set of rules is established
and the software is built toward it. The design below was approved on 2026-11-29 on one
condition: the tool publishes the mechanism and keeps the rules as a worked example, never as
defaults ([section 5](#5-decided-at-approval)).

This overview states the problem, the shape and what was decided. [2_design.md](2_design.md) is
the design, [3_vision.md](3_vision.md) is where it is heading, and
[4_decisions.md](4_decisions.md) records the decision that governs later ones.

## 1. Motivation

Measured on 2026-11-29 at constellation `a433a2d`, by script over `docs/standards/`, the
adopters under `codebases/` and `.orbit-plugin/`.

| Observed | What it means for a public tool |
|---|---|
| Ten repositories vendor standards and all ten are public. The canon they vendor from is in the private umbrella | A reader of `orbit` or `scribe` sees a rule and cannot open its source, its history or the way to propose a change |
| `standards.sync` refuses unless its generator script is byte-equal to the copy inside the canon commit. Adopters must be clones under the umbrella and rows in the umbrella's `operations/scripts/repos.tsv` | The tool and the canon cannot live apart, and nobody else's layout fits |
| The owner's name, `ws_constellation`, a runbook name, the `constellation-standards` block markers and STD-11's own lints are literals in the code and in the generated `check.sh` | The mechanism and one owner's content are mixed |
| About half the plugin is not about standards: the `question`, `idea`, `remind`, `direction` and `design-decision` intakes and their corpus code | Those stay behind |
| 334 live rules in 12 standards, 28,340 words of rule text. 69 version bumps, 57 of them in November. No rule has ever been retired | Adding a rule is one call. Nothing asks whether a rule still earns its place |
| 116 rules (35%) name a full automated gate, 53 a partial one, 165 (49%) are review-only. Whether a gate exists in a given adopter is recorded nowhere | "Is this rule enforced here?" has no answer |
| 225 of 326 reason entries (69%) cite a record (a task, a friction, a PR, a scribe entry). The origin is prose, not a field | The share of rules that came from an incident cannot be reported |
| 18 of 63 pins are behind the canon. One adopter still vendors from the retired polaris knowledge base | Who is behind is knowable only on the owner host, through Orbit |
| The headline measure of the standards program, how often someone still has to ask, has one log row since its September baseline | The measure is collected by hand, so it is not collected |

The system works, and it is the only one of the four tools (Orbit, scribe, formation,
standards) that is not public. The causes of the last four rows were not investigated; the
design treats them as things the tool must make visible, not as diagnosed faults.

## 2. What canon is

A governance layer for repositories where agents write the code. One owner keeps a **canon**:
a set of standards, each a list of numbered rules. Repositories adopt standards at a pinned
version and hold a read-only copy. Agents read the rules that bind their change, cite them and
ship the gate a rule names. When a rule is missing, wrong or was not applied, that is recorded
and becomes a change to the canon, which only the owner approves.

Six principles shape every part of the design:

1. **A mechanism, not a rulebook.** The tool ships no rules. A new canon starts empty. What one
   owner can usefully hand another is a list of questions, never the answers (section 9 of the
   design).
2. **A rule states its reason, its origin and its check,** or says plainly that it has none.
3. **Only the owner changes a rule.** The tool writes a change into the working tree and never
   commits it. It records on whose words the change was made.
4. **Git is the only requirement.** The tool starts no model and needs no service. Orbit and
   scribe are adapters that add scheduling, tasks and verified quotes.
5. **Removing a rule is as cheap as adding one,** and the tool says when a pass over the rules
   is due.
6. **An adopter's copy is whole and pinned.** Nothing in an adopting repository follows the
   canon by itself, and nothing in it needs the canon to be reachable.

## 3. Core concepts

| Term | Meaning |
|---|---|
| Canon | A directory in a git repository holding standards, declared by `canon.toml` |
| Standard | `STD-nn-<slug>/`: the rules, their reasons, their checks, examples and a changelog, under one version |
| Rule | `STD-nn §Rn`: one numbered, normative statement. Its number is never reused |
| Origin | Why a rule exists: `incident`, `direction`, `foresight`, `seeded` or `unrecorded` |
| Check | What enforces a rule: `portable` (the canon ships it), `local` (each adopter supplies it) or `review` |
| Adopter | A repository that vendors standards at pinned versions and declares that in its own `canon.toml` |
| Pin | `STD-nn@version` plus the canon commit, written in the adopter's `canon.lock` |
| Inbox item | A recorded gap, miss or correction, from filing to the canon version that answered it |
| Upkeep pass | The owner's periodic pass that retires, merges and gates rules, from candidates the tool computes |
| Foresight question | A question about a failure nobody can afford to learn from, answered once per canon |

## 4. At a glance

| Concern | Design section | Carried over or new |
|---|---|---|
| What a canon is on disk | [3. The canon format](2_design.md#3-the-canon-format) | Carried over, plus `canon.toml`, `rules.toml` and `checks/` |
| Changing a rule | [4. Changing a rule](2_design.md#4-changing-a-rule) | Carried over, plus origin, check kind, `merge` and the budget |
| Vendoring into a repository | [5. Adopting](2_design.md#5-adopting) | Carried over, plus the adopter's own declaration and a lock |
| Finding and applying the rules for a change | [6. Applying](2_design.md#6-applying) | Carried over; binds now travel with the pin |
| Gaps, misses and corrections | [7. Learning](2_design.md#7-learning-the-inbox) | New as a record of its own; today it is frictions and scribe entries |
| Retiring and merging rules | [8. Upkeep](2_design.md#8-upkeep-keeping-the-canon-small) | New |
| Failures nobody can afford | [9. Foresight questions](2_design.md#9-foresight-questions) | New |
| Who is behind, what is checked, what is used | [10. Status and health](2_design.md#10-status-and-health) | Status carried over; health replaces the hand-run program log |
| How agents meet it | [11. The agent surface](2_design.md#11-the-agent-surface) | Carried over (skill, managed block, task instructions) |
| Orbit and scribe | [12. Adapters](2_design.md#12-adapters) | The plugin's Orbit-facing half, moved |
| The repository and the port | [13. The tool's repository](2_design.md#13-the-tools-repository) | New |
| Moving the constellation canon and plugin | [14. Migration](2_design.md#14-migration-of-the-constellation-setup) | New |

This folder is the design for canon as a whole (`DS-00`) and holds its mechanisms. Two
other designs stand beside it. [kit](../kit/1_overview.md) records the decisions the copy
of the Rust CLI template keeps and each standard deviation it carries.
[check script](../check-script/1_overview.md) is approved and not built: the canon ships the
script that checks each mechanical rule, with an audit and a baseline.
Two designs are archived: the template's
[scaffold](../_archived/scaffold/1_overview.md), and the
[certification ledger](../_archived/certification-ledger/1_overview.md), a record of which
files a reader has checked against which standard version, removed because nobody used it.
Where canon is heading is in [3_vision.md](3_vision.md).

## 5. Decided at approval

The owner approved the design on 2026-11-29, answering each of the five choices the draft put to
them and taking the recommendation every time.

| Choice | Decided | Set aside |
|---|---|---|
| The name | `canon` | `charter`; keeping `standards` |
| Where the constellation canon lives | Its own public repository, started without history, after a scrub of the eight canon files that name the owner | Staying in the private umbrella; sitting inside the tool's repository |
| How the tool is built | A Rust CLI from the template, on the kit | Publishing the Python plugin, extracted |
| A size budget | Each standard is frozen at its current rule count, as a warning in the diff the owner approves. No rule is cut by it | No budget; lower targets now |
| The Orbit tool names | The public adapter takes `canon.*`; the umbrella plugin keeps the non-standards intakes and is renamed in the same reinstall | The adapter keeping `standards.*` |

What each choice costs:

- **The name.** `canon` is free as a repository under the organisation and as a command on the
  hosts checked. A crate named `canon` exists on crates.io (a JSON canonicaliser). The sibling
  tools are not published there; if this one ever is, its crate needs another name.
- **The canon's own repository.** History stays in the private umbrella, because older
  versions of `why.md` and `CHANGELOG.md` quote chat words. The rule text is already public in
  ten repositories.
- **Rust.** About 3,400 lines of Python for the standards tools (of 6,100 in the plugin) and a
  966-line bash generator are re-proved, and two implementations exist until the adapter is
  switched.
- **The budget.** A standard can still grow: the owner raises its line or asks for a merge.
- **The tool names.** One reinstall of the Orbit plugin by the owner, which an earlier recorded decision says a
  rename needs.
  Tasks, skills and runbooks that name `standards.sync` and its siblings change once.

The owner also asked for the repository to be created the same day with the basic scaffolding,
and the rest to follow.

## 6. Build order

By dependency. Step 0 was asked for on the day of approval and is done: the public repository
exists, created from the Rust CLI template with its basic scaffolding and onboarded by the
umbrella's repository-onboarding runbook (RB-20). No build task is filed yet.

1. The format specification, `canon init`, `canon lint` and the one-time migration that adds
   `canon.toml` and `rules.toml` to the constellation canon.
2. `canon amend`, at parity with `standards.amend`, plus origin, check kind, `merge` and the
   budget warning.
3. `canon adopt`, `canon sync` and `canon check`, with the lock and the managed block. Each
   adopter re-syncs once.
4. `canon status` and `canon resolve`.
5. The inbox: `canon gap`, `canon inbox`, and the import of scribe `standard` entries.
6. `canon health`, `canon upkeep` and the foresight questions. `canon foresight` needs only
   step 1; `canon health` and `canon upkeep` need steps 3 and 5, because they read adopter
   declarations and the inbox.
7. The skill, the provider packaging and the MCP surface.
8. The Orbit adapter replaces the umbrella's standards tools.
9. The constellation canon moves to its own public repository, after the scrub.

## 7. Not in it

- **Rules.** The tool ships none, and it never proposes one by itself.
- **A model inside the tool.** Drafting a rule from the owner's words is done by the agent in
  the session, with the skill. The tool validates and writes.
- **More than one canon per adopter.** A citation `STD-nn §Rn` names one canon's rule. Layering
  canons needs a prefix in every citation and has no user today.
- **A registry or marketplace of canons.**
- **A rule language or an enforcement engine.** A rule is prose. Its check is a script the
  canon ships or a gate the adopter owns.
- **The other scribe intakes** (`question`, `idea`, `remind`, `direction`, `design-decision`).
  They stay in the umbrella plugin.
- **Changing what any constellation rule says.**

## Task References

No task is filed yet. The design draws on the private tasks that designed the standards plugin,
approved standards on the task and set the program's headline measure; none is cited here.
