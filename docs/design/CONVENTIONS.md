---
title: Design Doc Conventions
owner: claude
status: Accepted
type: design
summary: How a feature's design docs under docs/design/ are laid out, what their frontmatter carries, and what earns a decision entry.
created_date: 2026-09-26
updated_date: 2026-12-29
---

# Design Doc Conventions

How design docs under `docs/design/<feature>/` are laid out, condensed from
the design-doc conventions of Orbit, the constellation project this
template follows, and from STD-06.

## 1. Folder layout

Every new feature starts with `1_overview.md`, `2_design.md` and
`4_decisions.md`; add `3_vision.md` when its direction needs to be recorded.
Keep these documents concise for a small change to an existing mechanism.
`1_scope.md` is a legacy format, not a starting point for new features. Migrate
existing scope documents to `1_overview.md` and `2_design.md`, preserving their
substance (STD-06 R2).

```
docs/design/<feature>/
├── 1_overview.md     what and why
├── 2_design.md       how it works today; ends with Concerns & Honest Limitations, then Task References
├── 3_vision.md       the outcome the work heads toward, then open questions
├── 4_decisions.md    titled decisions with Context · Decision · Consequences (Cost:)
├── specs/            one prescriptive mechanism contract per file
└── references/       glossary and other lookup docs
```

Start a feature by copying the scaffold:

```bash
mkdir -p docs/design/<feature>
cp docs/design/_templates/{1_overview,2_design,3_vision,4_decisions}.md docs/design/<feature>/
cp -r docs/design/_templates/{specs,references} docs/design/<feature>/
mv docs/design/<feature>/specs/_mechanism.md docs/design/<feature>/specs/<mechanism>.md
```

Folder names are lowercase, hyphenated and singular. No `README.md`,
roadmap, changelog or tutorial inside a feature folder.

### The project design

[`docs/design/0-canon/`](0-canon/1_overview.md) is the design for canon as a whole. The `0-`
prefix sorts it first, and its entry doc carries `id: DS-00`. It follows the scaffold
above with these differences:

- `3_vision.md` is required. It gives the high-level picture canon is striving towards,
  then open questions and references. It does not say how, for whom or by what measure;
  those belong in the overview and the design.
- Its `1_overview.md` maps every feature folder once. A change that adds, archives or
  renames a feature folder updates that map in the same pull request.
- Where a feature design owns a mechanism, the project design links to it and does not
  restate it.

A feature design adds `3_vision.md` when its shape is not settled, in the same form. No
vision carries a Prior Work or What May Be Distinctive section.

### Design ids

Every entry doc carries `id`, a permanent `DS-nn` number given in the order designs begin
(STD-06 R18). A new design takes the next number after the highest one on the
[feature board](FEATURES.md#by-id). An id is never changed or reused, so an archived design
keeps its own, and it stays out of the folder's name. Archive a design rather than delete it:
once the highest design is deleted, the board no longer shows that its number was used.
`make feature-board` refuses a missing, malformed, repeated or duplicate id, an id in the
folder's name, and a project folder that is misnamed or has no `3_vision.md`.

## 2. Frontmatter and sections

Every numbered doc keeps the frontmatter from `_templates/` (`title` equals
the H1, `status` is `Draft` until reviewed, then `Accepted`; `doc_role`
matches the filename; `created_date` stays as first written and
`updated_date` changes with every content edit, STD-06 R4, except within the
[recorded date window](kit/4_decisions.md#a-content-edit-may-keep-a-date-within-a-day-of-today)).
The entry document also carries the delivery `stage` and `next` step. Run
`make feature-board` after changing either field. Every numbered design doc ends
with a **Task References** list; cite each public task ID as plain text with a
verb phrase saying what it did (STD-06 R13).

## 3. What earns a decision entry

A decision enters `4_decisions.md` through one of two doors:

1. **It explains surprising code** — name the file and symbol in
   `**Code anchors:**`.
2. **It governs future decisions** — a standing rule a reader can apply to a
   case nobody has seen yet.

Either way it names a real alternative and a non-trivial `Cost:`. Each entry
also carries a `**Principles:**` line naming the canon principles that decided
it and any principle traded off (STD-06 R16). Everything else is design prose
in `2_design.md`. A departure from an adopted constellation standard is always
a decision entry, citing `STD-nn@<version> §Rn`.

With a Git base available, `make docs-check` checks each new or changed
`##` entry in `docs/design/*/4_decisions.md`, including superseded entries.
Put a `CP-<n>` token on the `**Principles:**` line and give the entry a
`Cost:` line, as in the template. A space or a tab can separate `##` from
the title. Fields inside HTML comments or fenced examples do not count.
A comment block that starts a line can span headings. An inline comment
must close in the same paragraph. To show a literal comment opener, keep
it in a code span on one line. The check skips unchanged entries,
`## Task References` and the templates. Reviewers judge the trade-off and
whether the cost is meaningful.

A superseded entry stays in place (STD-06 R11). Its first line under the title
is the bold label `**Superseded by:**` followed by a link to the successor's
title, spelled exactly so:

```markdown
**Superseded by:** [successor title](#successor-anchor)
```

A sentence on what replaced it follows. The entry's code anchors name what
replaced the deleted code, and a dated `Update` line records a mechanism that
moved while the decision stands.

## 4. Links and ids

Link to repository files with relative paths. Cite public task IDs as plain
text with a phrase describing the work. Cite public issues and pull requests
with a phrase describing the change. Use placeholders in examples and help
text; private task IDs belong in the tracker.
