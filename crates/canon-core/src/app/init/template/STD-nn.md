---
id: STD-nn-<kebab-title>
title: <name> — <one-line scope of the rules>
summary: "<one line: what this standard governs and when a project must follow it — shown in INDEX.md>"
tags: [standard]
version: 1
created_date: YYYY-MM-DD
updated_date: YYYY-MM-DD
last_validated: YYYY-MM-DD
related: []
binds:
  tags: []
  globs: []
---

# <title>

<!--
Copy this directory to <path>/STD-nn-<kebab-title>/ and rename this file STD-nn.md; the directory
name is the id. Only this file carries frontmatter, and its first tag is `standard`. `binds` is
optional: `tags` (task tags) and `globs` (path globs) say which changes the standard binds.
Bump `version` on every normative change (a rule added, removed or changed in meaning); an
editorial change does not. Never renumber a rule; retire it in place. The format is the
canon format, version 1.
-->

This standard is a directory. This file holds the binding text: the rules, where they apply, and how to deviate. Beside it, [`why.md`](why.md) gives the reason for each rule, [`checks.md`](checks.md) the gate that enforces it, [`exemplars.md`](exemplars.md) worked examples, and [`CHANGELOG.md`](CHANGELOG.md) what changed in each version.

## Rules

<!-- Numbered and normative, citable as STD-nn §R1. One MUST/MUST NOT/SHOULD per rule, grouped
under ### cluster headings; a new rule takes the number after the highest, under its cluster. -->

### <cluster>

- **R1.** <rule>
- **R2.** <rule>

## Applies to

<!-- One or more of: universal, rust, cli, service, stateful, ui. -->

## Deviations

An adopting repo that departs from a rule records a decision in its own design docs, citing `STD-nn@<version> §Rn` and the reason. It never edits its vendored copy of this standard.
