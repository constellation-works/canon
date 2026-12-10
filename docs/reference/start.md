---
type: guide
summary: Command reference for canon init and canon migrate, starting a new canon or migrating a legacy standards directory to format 1.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Init and migrate

## Init

```sh
canon init my-rules my-canon
canon init my-rules rules-canon --path standards
```

`init <NAME> [DIR]` starts a canon: it writes `canon.toml` with `[canon]`
(format 1, the name, and `path`, default `docs/standards`) in DIR (default
`.`, created when missing), and `<path>/_template/` with the five files a new
standard starts from. It writes nothing else. It checks everything first and
writes nothing when `canon.toml`, the template or any of its files is already
there (`canon_exists`), or when the name or path is not one the format accepts
(`config_invalid`: a path must be relative, with no `.`, `..` or `.git`
segment and no control character), or when DIR is a file
(`path_not_directory`). A link as DIR, at the template directory, or on the way
to a target is refused (`path_link`), including a dangling link.
The template is staged and renamed into place before `canon.toml` is written,
and a failure on the way removes everything that run created, so `init` can
simply be run again. Each `init` writes two audit lines to `audit.jsonl` in
the data directory: a `started` line before it runs and an `outcome` line
after it finishes, sharing one id. If the `started` line cannot be written,
`init` runs nothing and fails with `audit_start_failed`. If the `outcome` line
cannot be written, `init` has already run and succeeds or fails on its own,
then prints a warning on stderr after its output. A started canon has no
standards, and `canon lint` passes on it.

## Migrate

```sh
canon migrate my-rules legacy-canon
```

`migrate <NAME> [DIR]` turns a canon in the layout that predates format 1
into a format 1 canon, once: it writes `canon.toml` with `[canon]` in DIR
(default `.`), and one `rules.toml` in each `STD-nn-<slug>/` under `--path`
(default `docs/standards`). It reads each rule's facts from the prose
([design](../design/0-canon/2_design.md) §14, step 1):

- `state` and `cluster` from the rule bullet;
- `check` from the rule's `checks.md` row: a cell that is `review-only`, or
  starts with it, is `review`; one that names a gate and also says
  review-only is `local` with `partial`; any other is `local`;
- `origin` and `refs` from the rule's `why.md` entry: a scribe
  `standard-N` reference is `direction`, any other record (an id such as
  `PREFIX-N` or `F2026-09-203`, a pull request as `repo#N`, `owner/repo#N`
  or `#N`, or `commit <hex>`) `incident`, none `unrecorded`;
- `added` and `changed` from the `CHANGELOG.md` version entries that name
  the rule. The earliest added it when it is the first version or its clause
  says it adds the rule ("adds R4", "R4 added", "new rule"); otherwise `added` is `"unknown"`. A rule named after
  another standard's id, as in `STD-02 R5`, is that standard's.

It builds everything in memory and lints the result first. When the
migrated canon would not pass `canon lint`, it prints the lint's rows,
writes nothing and exits 1 with `migrate_unclean`, which the outcome line
records. It refuses, writing
nothing, when `canon.toml` or any `rules.toml` is already there
(`canon_exists`), when `--path` holds no standard (`standards_missing`), or
when the name or path is not one the format accepts (`config_invalid`). The
indexes are written first and `canon.toml` last, each created new so a file
that appears meanwhile is refused, never replaced; a failure on the way
removes what that run wrote, and any rollback failures are reported with the
write failure. Each `migrate` writes two audit lines to `audit.jsonl` in the
data directory: a `started` line before it runs and an `outcome` line after
it finishes, sharing one id. If the `started` line cannot be written,
`migrate` runs nothing and fails with `audit_start_failed`. If the `outcome`
line cannot be written, `migrate` has already run and succeeds or fails on its
own, then prints a warning on stderr after its output. Review the result as
one editorial change per standard, with no version bump.
