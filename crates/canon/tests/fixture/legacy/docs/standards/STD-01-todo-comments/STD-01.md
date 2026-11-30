---
id: STD-01-todo-comments
title: TODO comments — when a TODO may stay in the tree
summary: "When a TODO comment may be committed in a repository of the example canon."
tags: [standard, code]
version: 3
created_date: 2026-02-15
updated_date: 2026-04-10
last_validated: 2026-04-10
related: []
---

# TODO comments

This standard is in the layout that predates format 1: it has no `rules.toml`.

## Rules

### Form

- **R1.** A TODO comment MUST name a tracked item, as `TODO(<id>)`.
- **R2.** A TODO SHOULD say what is left in one sentence, and what it blocks.
- **R3.** *Retired in v3.* Folded into R1.

### Removal

- **R4.** A TODO older than the last release MUST be removed or renewed.
- **R5.** A TODO SHOULD NOT name a person.

## Applies to

`universal`.

## Deviations

An adopting repository that departs from a rule records a decision in its own design docs, citing `STD-01@<version> §Rn`.
