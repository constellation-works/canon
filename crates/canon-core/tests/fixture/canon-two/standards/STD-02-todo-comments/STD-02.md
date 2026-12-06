---
id: STD-02-todo-comments
title: TODO comments — when a TODO may stay in the tree
summary: "When a TODO comment may be committed in a repository of the example canon."
tags: [standard, code]
version: 2
status: active
concern: "Can a reader find the work each TODO leaves?"
created_date: 2026-02-15
updated_date: 2026-03-20
last_validated: 2026-03-20
related: []
binds:
  tags: []
  globs: ["src/**"]
---

# TODO comments

This standard is a directory. This file holds the binding text; [`why.md`](why.md) gives the reasons, [`checks.md`](checks.md) the gates, [`exemplars.md`](exemplars.md) examples and [`CHANGELOG.md`](CHANGELOG.md) the versions.

## Rules

### Form

- **R1.** A TODO comment MUST name a tracked item, as `TODO(<id>)`.
- **R2.** A TODO SHOULD say what is left in one sentence.

## Applies to

`universal`; the [`rust/`](rust/rules.md) subgroup holds the rules for Rust source.

## Deviations

An adopting repository that departs from a rule records a decision in its own design docs, citing `STD-02@<version> §Rn`.
