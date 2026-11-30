---
type: architecture
summary: "The canon-core library as it is: the apps, their flows and rules, composition and the environment capture."
created_date: 2026-11-25
updated_date: 2026-11-25
---

# canon-core

The library that holds what the program does. Its module tree and rules are
in [ARCHITECTURE.md](../../ARCHITECTURE.md#canon-core).
Why it is shaped this way is in the feature design docs listed on the
[feature board](../design/FEATURES.md).
For the template's own example, start with
[2_design.md](../design/scaffold/2_design.md).

## What it owns

- The apps: one per subject a user names on the command line, each a
  `cw_app::App` with its `Command`, `Outcome`, typed `Error`, flows and
  pure rules.
- Composition: the runtime every command runs against (the data
  directory, the `State` of the store and the search path `git` is found
  on, the clock and the audit log), built from the captured environment.
- The canon format 1 and its lint, as pure functions over a file tree.
- A repository's files: its working tree, read and written beneath a root,
  and its commits, read from git objects through a `git` child.
- The one read of the process environment (`capture_env`).
- The re-exports a surface needs, so a surface names only this crate: the
  store's record shapes, the kit's error type, and the `cw-app` types.

## Main modules

- [app/](../../crates/canon-core/src/app/): one directory per app;
  `init` starts a canon (its `canon.toml` and the shipped template);
  `lint` reads a canon from its working tree or a commit and lints it;
  `migrate` gives a canon in the old layout its `canon.toml` and each
  standard its `rules.toml`, read from the prose by its pure `rule.rs`;
  `status` reports the data directory and the store format.
  `note` is the example domain: one file per command and its rules in
  `rule.rs`.
- [format/](../../crates/canon-core/src/format/): `canon.toml`, the rules
  file's frontmatter and bullets, `rules.toml`, the `YYYY-MM-DD` date form
  (`date`, a leaf the others share), the one-line-per-block rule, and
  `lint::canon`, which reports every problem as a stable code.
- [worktree/](../../crates/canon-core/src/worktree/): `Worktree`, the one
  module that touches a file (STD-02 R47): reads, mode-keeping writes and
  `tree`, refusing a path that leaves the root, crosses a link or names
  `.git`.
- [git/](../../crates/canon-core/src/git/): `Repository`, the full id of a
  commit, one file at it and the files under a directory at it: canon's
  adapter over the kit's sealed `cw_git::Git`, keeping canon's names, size
  caps and error codes.
- [composition.rs](../../crates/canon-core/src/composition.rs): `start`,
  the `Runtime`, and the data-directory resolution.
- [environment.rs](../../crates/canon-core/src/environment.rs):
  `capture_env`.

## Dependencies

`canon-store`, and the kit's `cw-base` (the one error type), `cw-app`
(the chokepoint, the environment and the audit log) and `cw-git` (running
`git`); `serde` and `toml` for the format. It parses no argument
and touches no terminal; the full list is the table in
[ARCHITECTURE.md](../../ARCHITECTURE.md#crates).

## Entry points

- `capture_env()`: the process environment, once, for `main`.
- `format::lint::canon(config, tree)`: the lint of a canon.
- `worktree::Worktree::new(root)` and `git::Repository::new(root, path)`:
  a repository's files, from a root composition resolved.
- `start(env, root)`: the runtime for a surface.
- `app::<app>::exec(runtime, origin, command)`: each app's one entry,
  forwarding to `cw_app::exec`.
