---
id: STD-01-commit-messages
title: Commit messages — the subject line and the body of a commit
summary: "How a commit message is written in a repository of the example canon."
tags: [standard, git]
version: 3
status: active
concern: "Does the commit message say what the change does and why?"
created_date: 2026-01-10
updated_date: 2026-03-02
last_validated: 2026-03-02
related: [STD-02-todo-comments]
binds:
  tags: [git]
  globs: []
---

# Commit messages

This standard is a directory. This file holds the binding text; [`why.md`](why.md) gives the reasons, [`checks.md`](checks.md) the gates, [`exemplars.md`](exemplars.md) examples and [`CHANGELOG.md`](CHANGELOG.md) the versions.

## Principles

- **P1.** The history is read more often than it is written.

## Rules

### Subject

- **R1.** The subject line MUST be at most 72 characters.
- **R2.** *Retired in v3.* Merged into R4.
- **R4.** The subject line MUST be in the imperative mood and MUST NOT end with a period.

### Body

- **R3.** A commit that changes behaviour MUST say why in its body.

## Applies to

`universal`.

## Deviations

An adopting repository that departs from a rule records a decision in its own design docs, citing `STD-01@<version> §Rn`.
