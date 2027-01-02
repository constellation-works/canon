---
title: "Decisions: canon"
owner: claude
created_date: 2026-11-29
updated_date: 2027-01-01
status: Accepted
feature: 0-canon
type: design
doc_role: decisions
summary: "Decisions for canon: the tool ships a mechanism, never a rulebook."
---

# Decisions: canon

A decision is recorded here by title, with what forced it, what was chosen and what it costs.
The five choices made at approval are in
[1_overview.md](1_overview.md#5-decided-at-approval); the rest of the design is prose in
[2_design.md](2_design.md).

## The tool ships a mechanism and questions, never a rulebook

**Recorded:** 2026-11-29 · no task yet · the owner asked for the tool on this condition and
approved the design the same day · amended 2026-12-27: the question lists are gone
([Upkeep, health and foresight are removed](#upkeep-health-and-foresight-are-removed))

### Context

The constellation rules came to be mostly from the bottom up, by learning and fixing as the
work went, and the owner holds that this beats blindly adopting rules written by someone else
under different circumstances. The owner then proposed making the standards system a public
tool. It was agreed on one condition: the tool publishes the mechanism, and the owner's rules
are published apart from it, as a worked example of the format in use.

The canon holds 334 rules, and 69% of their reason entries cite an incident or a direction of
the owner. A public tool could carry them as its defaults.

### Decision

The tool carries no rule and proposes none. A new canon starts empty. The constellation canon
is one owner's canon, published as an example of the format in use. A rule copied from another
canon is allowed, and is marked `seeded` until local use replaces that origin.

This governs later choices the design has not met: a request for default rules, starter
standards, rule packs or a shared registry is answered by `seeded` copying, never by rules
inside the tool.

### Consequences

- A rule in any canon the tool keeps has a local reason, or is visibly borrowed.
- The tool's releases never change what any repository must do.
- Rejected: ship the constellation standards as defaults. It gives a new user 334 rules on
  the first day, each from someone else's incident, which is the practice the system was built
  to avoid, and nothing would say when one stops applying.
- Cost: a new user starts with an empty canon and gets value only after writing rules.

## A repository's files are read and written in the core

**Recorded:** 2026-11-29 · no task yet · the owner chose this layout during build step 1

### Context

The kit's file crate, `cw_fs`, serves a tool's own store: owner-only files beneath one home.
canon also reads and writes other people's repositories: an adopter's vendored copies and a
canon's working tree, whose files are group- or world-readable and some of them executable.
Neither fits the store's rules, and STD-02 §R47 lets a library unit own the file access its
subject needs, confined to one module.

### Decision

`canon-core` holds `worktree/` (the working tree) and `git/` (commits, through a `git` child
under the kit's supervisor) beside `format/`. The store keeps the mirrors in its data
directory through `cw_fs`. `worktree/` holds four points:

- Every path is `/`-separated and relative to a root the caller hands in. An empty, `.` or
  `..` segment, a backslash, a `.git` segment in any case, or a link at any component is
  refused on a read and a write.
- A replaced file keeps its own mode; a new file takes the mode the caller names.
- A command validates everything in memory first, then writes; there is no journal.
- The module reads no environment, discovers no root (STD-02 §R3) and never imports an app.

It deviates from STD-05@1 §R7: a path is checked component by component and then opened, so
a local process racing the check could swap a directory for a link in between. Closing that
needs `openat`-style access the standard library does not offer. The racer must already write
to the repository, which canon never runs with more authority than its caller.

### Consequences

- The kit is not changed for one tool. When canon step 1 is built, the module is weighed for
  promotion into the kit, as a crate for repository files beside `cw_fs`.
- Rejected: route repository files through `cw_fs`. Its owner-only checks would refuse every
  adopter's files, and loosening them weakens every tool's store.
- Cost: `std::fs` appears in a second place, kept to one module by a module-level
  expectation and named in `clippy.toml`.
- Cost: the race above stays until the kit offers descriptor-relative access.
- Update (2027-01-01): one call now goes through `cw_fs`. `worktree/` publishes `init`'s staged
  template with `cw_fs::rename_new`, which refuses a taken name in the same system call, because
  `std::fs::rename` replaces an empty directory another writer has just made there. That call
  judges no owner or mode, so the reason for the rejection above does not apply to it; every
  other repository file is still read and written by `worktree/` itself. The owner chose to add
  the call to the kit rather than let `canon-core` name `rustix`.
  `scripts/check-dependency-direction.sh` refuses `cw_fs` in the rest of `canon-core`.

**Principles:** CP-1 and CP-3 over CP-4, for the 2027-01-01 update: another writer's entry is
never lost and a filesystem without the call is refused, through one shared kit call, at the cost
of waiting for a kit release.

## Git runs through the kit, and its audit fails closed on start

Moving to `cw-git` moves every kit crate to one satellites commit, which also brings the
kit's write-ahead audit (cw-app, STD-05@1 §R1, §R2). The scaffold's audit failed open: a
mutating command whose line could not be written succeeded with a warning. Now the kit
appends a started line before a mutating command runs and refuses it, writing nothing, when
that append fails (`audit_start_failed`); the line's actor field is `self_reported_actor`.

### Decision

- `git/` is canon's adapter over `cw_git::Git::sealed`. The child, its environment, its
  deadline, its output caps and discovery are the kit's. Canon keeps its names, `.DS_Store`,
  `FILE_CAP` and `TREE_CAP` from the listing before any blob, the `Tree` mapping and its
  error codes. A listing may hold up to 80 MiB, past the kit's 1 MiB default.
- canon takes the kit's audit as it is: the started line fails closed (STD-02@11 §R31, as
  integrity), the outcome line, written after the command ran, still fails open with a
  warning.
- Two kit readings differ from the old module and are taken as they are: a tree entry of
  unknown mode is `git_output_unreadable` (in a tree it was a file of kind `Other`; read as
  one file it was `path_not_regular`), and a link whose blob is missing is `object_missing`
  (it was read as an empty `Other`).
- A data directory that is a link is now refused by the audit log's start, before the store
  opens it: `audit_start_failed`, still a refusal and still naming the link, where it was
  `store_symlink`.
- canon keeps two old readings the kit would change: a listing past its cap is `git_failed`
  (the kit says `TooLarge`), and a root must hold its own `.git` (the kit's ceiling would
  read a bare repository or a `.git` directory given as the root). The worktree module gains
  `resolved` and `holds_git` for these, since it is the core's one module that names
  `std::fs`.

### Consequences

- canon gains nothing to maintain for `git`; a fix in the kit reaches it at the next pin.
- A broken audit log now stops `init` and `note add` until it is fixed.
- Cost: every pin move brings every kit change at once; the PR that moves it lists them.

## The migration lints its result before it writes, and reads the changelog by clause

`canon migrate` was removed on 2026-12-19, every known canon being migrated; this
entry records how it behaved.

Design §14 step 1 says what `migrate` reads from each kind of prose. Running it over the
constellation canon showed three places where the text could be read more than one way.

### Decision

- `migrate` builds `canon.toml` and every `rules.toml` in memory and lints the result. When
  it would not pass `lint`, it prints the lint's rows, writes nothing and exits 1
  (`migrate_unclean`). Section 15 asks that the migrated canon pass `lint`, so a result that
  does not is not written. The refusal is the app's error, so the audit line records it as a
  failure with its code, and the surface reads the report back from the error to print it.
- A changelog entry is read clause by clause, a clause ending at `;`, `:`, `.` or a
  parenthesis. Inside a clause, numbers after another standard's id belong to that standard:
  in "R7 covers STD-10 R3, R5", only R7 counts. The earliest entry naming a rule added it
  when it is the changelog's first version, or when its clause has the word "add", "adds",
  "added" or "adding" (but not "adds that"), "new rule", "initial" or "publication". A word
  that only contains one of these, such as "padding", does not count. Otherwise `added` is `"unknown"`, and
  that entry is the rule's last change unless a later one names it. An entry with no date
  stamps nothing.
- A rule with no `checks.md` row migrates as `review`, and the lint reports the row as
  missing. A retired rule takes its date from the changelog entry of the version its bullet
  names, or else from the standard's `updated_date`.

### Consequences

- On the constellation canon, every standard migrates and lints clean.
- `added` stays `"unknown"` where an initial entry lists no rule numbers. STD-04's first entry
  is one of these, so 24 of its 25 rules are undated. That is what the design expects: the
  migration cannot recover every rule's first version.
- `merged_into` is never inferred. A retirement that names the rule absorbing it is still
  prose, and the next `amend` records the merge.

## The template's example domain is removed and the store starts empty

The CLI kept the Rust CLI template's example commands, `note` and the store's `status`,
which are not canon's. The store's one schema step created the example's `note` table, and
its error type carried the note's id and validation error in its bad-record report. Canon
has no release, so that step only ever reached development databases.

### Decision

- `note` and `status` are removed with their apps, commands, payloads, tools, goldens and
  tests. Canon's own `status` is build step 4, a different command.
- `canon-store` stays with its driver, the migration framework and its error type: the
  inbox (build step 5) is its first record.
- `MIGRATIONS` is reset to empty, so the inbox's table is step 1. Keeping step 1 and
  appending a step that drops the table would keep a table no release ever had in the
  shipped history for good.
- The error type keeps `Fs`, `Sqlite`, `Encode` and `Timestamp` with their codes.
  `BadRecord`, `RecordLocator`, `BadRecordReason`, the `store_bad_record` code and the
  write's bad-record pre-check go. The inbox re-adds bad-record isolation with its own id
  type.

### Consequences

- A development `store.db` at version 1 is newer than this build knows, so any command that
  opens it is refused with `store_too_new`. The fix is to delete that `store.db` and its
  `-wal` and `-shm`; it holds only example notes.
- Until the inbox lands, no command reads or writes the store, and `Tx` holds a transaction
  nothing uses yet.

## The inbox's surface: its data directory, its ids and where an item belongs

Section 7 left the inbox's surface open: the variable naming its directory, the id form, the
flags, which canon an item belongs to, what `amend --item` does to the item, and how a bad
row is treated.

### Decision

- The store is in the existing data directory, `--root`, else `CANON_ROOT`, else `~/.canon`,
  not a new `$CANON_HOME`: the tool already reads that variable and its audit log is there.
- An id is a positive decimal assigned in order, one past the highest row, bad rows included,
  so no id is reused. JSON carries it as a string, so a command backend (build step 5b) can
  name items its own way without changing the shape.
- The rule takes three forms: `STD-nn@version §Rn`, `STD-nn@version new` (a rule the standard
  lacks, as the Python `standards.gap` files it) and `new`. A miss names a rule.
- Each item records its canon, named by the directory's `[canon] name`, or for an adopter by
  its `canon.lock`, or by `--canon`. The store is per host, not per canon, so `status` and
  `inbox list` count only the canon they read.
- `--repo` defaults to DIR's name when DIR is a git checkout's root, its toplevel.
- `amend --item` refuses an item for another canon than DIR's (`item_other_canon`): the same
  standard at the same version in two canons would otherwise take the draft silently. Its
  audit target is the standard, as plain `amend`'s; the kit's audit line has no detail field,
  so the item's id is in the notice.
- `amend --item` writes the drafted change through `amend` and leaves the item drafted:
  writing is not landing, and `resolve --applied STD-nn@version` records the version once the
  change is reviewed and committed. `draft` checks the change's shape as `amend` does, without
  reading a canon.
- A correction's quote is enforced out of every canon file, not left to convention: `draft`
  and `amend --item` refuse a draft holding the item's quote in any string or key, case and
  whitespace runs aside (`item_quote_in_draft`). A substring check, not a similarity one:
  it catches a pasted quote, and a paraphrase is the rule restated, which is the point.
- A row the contract refuses is a bad row: listed, counted, and refused by id (`item_bad`).
  Unlike the template's example, a bad row does not refuse every write: items are independent,
  so one bad row must not stop filing (STD-02 R32).
- Every command is a tool: `gap`, `inbox_list`, `inbox_show`, `inbox_draft` and
  `inbox_resolve`.

### Consequences

- A database a 5b backend replaces keeps its ids as strings in every output.
- A gap filed outside any canon's directory needs `--canon`.

## The MCP surface

**Recorded:** 2026-12-05 · build step 7a · settled with the build's review: every command is a
tool.

### Context

Every command that runs is served as a tool by `canon mcp`. The tools are registered
explicitly, and the registration is checked against the command tree
(`every_command_is_a_tool_whose_parameters_are_its_arguments`), so a new command needs
its registration. The kit's annotation is one bit: a tool reads, or it may write.

### Decision

- One tool per leaf command. `canon mcp` is not a tool.
- `canon setup` is not a tool either. It writes the skill a harness loads into that
  harness's own user-scope directories, outside any working tree, so through MCP an agent
  would choose what its own harness loads: an escalation of its own configuration that
  STD-05 keeps away from an agent's input. The owner installs it from a shell. `NOT_TOOLS` in
  `tool_parity.rs` names it, so the exemption is tested, not just an absence.
- `canon completions` is not a tool: it prints a completion script for the owner's shell,
  which no MCP client runs. `NOT_TOOLS` names it too.
- A tool's parameters are its command's arguments, with exceptions where a
  client must not reach past the tool's input:
  - `amend` and `inbox_draft` take the change itself as `change`, not `--input FILE`: a tool
    has no standard input and reads no file of the client's.
  - `inbox_import` takes no `--scribe-program`: a client never names a program canon runs.
  - `inbox_import` takes no `--scribe-root`: a client could point it at a store it wrote,
    and its entries would be filed as the owner's words.
  - `inbox_import` uses the server's local scribe. The CLI's `--scribe-source` selects
    the relay only when the operator supplies its spool root.
- `check` is the only tool for the check command; there is no `audit` tool, since `canon audit`
  became `canon check --by-rule`. It is annotated as one that may write although canon writes
  nothing itself: it runs the adopter's `check.sh`, which is code the client cannot see, so
  `readOnlyHint` would promise more than canon can keep. Its `by_rule` argument selects the
  per-rule view, which runs the same script and refuses `to`, `canon` and `base` with it; its
  `standard` argument narrows that view and is refused without `by_rule`.
- No destructive, idempotent or open-world hint is set. The kit offers only the read-only
  one, and the kit is not changed for one tool (see "A repository's files are read and
  written in the core").
- Parity is tested, not assumed. Each tool is run against its command on twin fixtures:
  the payload must match after paths and times are normalized, and a refusal must have the
  same code. A test fails when a listed tool has no case. The usage table of tools is checked
  against `tools/list`.

### Consequences

- A command added later needs its tool registration at once. Its parity cases are added
  beside the others, or the coverage test fails. A planned command
  stays out of the registry until its command lands, with its cases joining then.
- A new exception to the parameter rule is recorded here and in the test that derives the
  tool list.

## A running canon mcp server is not marked as superseded

**Recorded:** 2026-12-08 · found while auditing the kit's decision on long-lived processes · a
SHOULD deviation from STD-03@3 §R26

**Code anchors:** `crates/canon/src/mcp/mod.rs` (`server`, `serve`)

**Principles:** CP-5 over CP-2: without reliable cross-platform executable identity, marking a server as superseded would claim more than available evidence supports.

### Context

STD-03@3 §R26 (SHOULD) asks that a fix to runtime behaviour reach processes already running: a
long-lived process is drained and restarted onto the new binary, or it stays visibly marked as
running the superseded one. `canon mcp` is a stdio server that a provider starts for a session.
`serve` runs it on standard input and output until the input closes, so a process started before
an upgrade keeps the code it was built with. Replacing the binary on disk does not change that
process.

### Decision

- `canon mcp` neither drains nor marks a running server. `server` sets the `serverInfo` version
  from `CARGO_PKG_VERSION`, the version compiled in, and no canon code compares it with the
  installed binary.
- The deviation is listed in `canon.toml` against `STD-03@3 §R26`, with this entry as its
  decision.
- Rejected: marking a superseded server. The check needs the identity of the executable on disk,
  which differs by platform and by how the binary is replaced, and canon has no such check.
  Rejected: draining on upgrade. canon does not own the provider's process, so it cannot restart
  a server.

### Consequences

- A session started before an upgrade runs the code it was built with until the session ends,
  and its results say nothing about it.
- When an upgrade changes the version, a client can see the mismatch by comparing the server's
  `serverInfo` version with `canon --version`. canon does not make that comparison.
- Cost: a fix to a command does not reach a running session, which must be restarted to load the
  new binary.
- Revisit when a runtime fix must reach running sessions, or when the kit offers an
  executable-identity check that runs on both CI platforms. Then mark the server or record its
  restart, and remove the deviation.

## The agent plugin and its setup

**Principles:** CP-3 and CP-4: one plugin directory and one skill source serve every provider, and
setup writes only the files it ships.

The skill and the MCP entry ship as one plugin for three providers (section 11).

- **One `plugin/` directory, as formation's.** Claude Code reads `.claude-plugin/plugin.json`
  and `.mcp.json`, Codex `.codex-plugin/plugin.json` with its `mcpServers` inline, and
  Antigravity `plugin.json` and `mcp.json`, all beside one `skills/canon/`. Scribe's layout,
  a directory per provider, needs a mirror of the skill for each; this one needs a single
  mirror. The local marketplaces are `.claude-plugin/marketplace.json` and
  `.agents/plugins/marketplace.json`, both named `canon-local`.
- **One source for the skill.** `skills/canon/` is the source and `plugin/skills/canon/` its
  mirror, which `scripts/sync-plugin.py` writes and, with `--check` in `make ci-fast`,
  compares byte for byte (STD-11 R2). The vendored standards check reads both copies.
- **`canon mcp` from `PATH`.** The plugin runs the `canon` the user installed and never
  downloads a binary; the skill's first step checks it is there. When this was decided, canon
  had no npm package, so the plugin could not pin a version through `npx` as Orbit's does, and
  Cargo was the way to install it. Since 2026-12-11 (`3f75ccf`) the
  `@orbit-tools/canon` package installs it too, and the entry still runs the one on `PATH`.
  It passes no `--root`, so a server and the command line share the data directory,
  `CANON_ROOT` or `~/.canon`.
  Cost: nothing pins the binary to the plugin, so a plugin and a `canon` of different versions
  can run together.
- **One version.** Every manifest, and the Claude marketplace entry, carries the workspace
  version in `Cargo.toml`, and the check fails when one differs.
- **A setup command.** canon gets a setup command modelled on formation's `init`, so an
  owner without a plugin marketplace installs the skill from the binary alone. It is
  `canon setup`, since `init` starts a canon.
  - Its payload is the `plugin/` tree the check covers, embedded with `include_bytes!`, the
    skill's `SKILL.md` written last; a test compares what it installs with `plugin/` file
    for file.
  - It writes only the files it ships, at user scope: Claude Code's `skills/canon/`,
    `~/.agents/skills/canon/` for Codex (formation's path), and Antigravity's
    `config/plugins/canon/`. It never edits another program's configuration: Claude Code
    rewrites `~/.claude.json` while it runs, and keeping the layout of Codex's
    `config.toml` would need a TOML editor as a new dependency. So the MCP entry for those
    two is a command the result lists (`claude mcp add`, `codex mcp add`), and
    Antigravity's ships in its plugin directory. The plugin has no hook, so nothing is
    marked trusted.
  - The receipt is the store's `setup` table, one row per file with its SHA-256, held under
    the `setup.lock` in the data directory: the store already keeps the data directory
    owner-only, which a loose JSON file would not. Before changing files we commit one
    checksummed decision per provider in `setup_pending` (schema step 3). It holds the
    root and its Unix device and inode, prior rows, operation, version and install
    bytes. Under the same lock a restart replays the original conditional file rules
    before using the receipt, even across upgrades. A transaction publishes the rows
    and clears the decision together. Pending providers have no visible receipt.
    A missing or changed target, unsafe root, corrupt decision or failed replay keeps
    the obligation pending. Other providers can finish. A failed provider is reported
    skipped with its error code and the command fails only when every provider failed.
    Step 2 receipts remain valid and earlier stores start with an empty receipt.
    A legacy orphan differing from the shipped bytes supplies no ownership evidence.
  - A rerun writes a missing file, leaves one that holds what ships, replaces one that still
    holds what it wrote, and preserves anything else, as formation's `init` does; a file it
    no longer ships is removed when unedited. `--remove` undoes an install the same way and
    never touches a file the receipt does not name.
  - A file already holding exactly what ships is claimed: setup records it as its own, so a
    later `--remove` deletes it. Its bytes are setup's, so nothing of the owner's is lost,
    and a rerun after a lost receipt would otherwise preserve every file for good.
  - A removal renames the file to a name of its own, reads it again and deletes it only
    if it still holds what setup wrote; otherwise it goes back. Empty directories are
    pruned up to the plugin's own directory (`skills/canon`, `canon` under
    `~/.agents/skills`, `config/plugins/canon`), never a directory above it.
  - A provider is skipped when its home, its root or a directory between is a link, not a
    directory, or writable by others; for a Codex install that covers `CODEX_HOME`,
    `HOME`, `~/.agents` and `~/.agents/skills`, its root. `--remove` checks the current
    target's full chain only while the current target root still matches the recorded
    root. For a historical root, it rebuilds the guard by provider: Claude checks the
    root and `<root>/skills`; Codex checks `<home>`, `<home>/.agents` and
    `<home>/.agents/skills` when the root has that form, otherwise only the root;
    Antigravity checks the root, `<root>/config` and `<root>/config/plugins`. Fresh
    removal and journal replay both use this same current-versus-historical check before
    touching files. `--remove` leaves the receipt of a root it skips; when it skips or
    fails every provider it fails, as an install does. The directories setup creates are never
    writable by group or other users, whatever the umask (`0755` at most), so a
    group-writable umask such as `002` never leaves a group- or other-writable
    directory. A store write that fails is that provider's failure,
    not the run's. A removal that cannot put a changed file back leaves it under its
    `.canon-<pid>-<n>.del` name, which the error names. A provider whose own plugin manager
    holds canon, read from the plugin keys of Claude Code's `installed_plugins.json` or a
    `[plugins."canon@…"]` table in Codex's `config.toml`, is skipped too, so one source
    installs the skill.
- **Limits.**
  - That Antigravity loads a plugin directory written without `agy plugin install` is
    unverified, as formation records for its own.
  - Receipt rows are keyed by the provider's install root as an absolute path. When a
    provider's effective root changes, its old rows are kept as historical rows and
    `--remove` still reaches that recorded root. Claude's effective root is
    `CLAUDE_CONFIG_DIR` when set and otherwise `$HOME/.claude`: changing `HOME` moves
    the root only when no unchanged explicit `CLAUDE_CONFIG_DIR` fixes it, while
    changing `CLAUDE_CONFIG_DIR` moves it only when the computed root string changes.
    Setting `CLAUDE_CONFIG_DIR` to the literal `$HOME/.claude` value, or clearing an
    override that equals `$HOME/.claude`, leaves the effective root — and the receipt
    selection in `setup/flow.rs` — unchanged, so no rows become historical. Codex always installs under
    `$HOME/.agents/skills`; `CODEX_HOME` names its provider home and affects the current
    guard, but does not determine the receipt root, so changing `CODEX_HOME` alone leaves
    rows in place while changing `HOME` orphans them. Antigravity uses `$HOME/.gemini`,
    so changing `HOME` orphans its rows.
  - A plugin installed after setup leaves two copies of the skill; setup skips the provider
    from then on but does not remove its earlier files until `--remove`.

## Task References

No task is filed yet.

## The inbox backend and the scribe import

Sections 7 and 12.2 left open where a deployment names its backend, who owns the inbox's
rules when a command stores the items, how the command is run, and how a scribe entry maps
onto an item.

### Decision

- The backend is named in `[inbox]` of `config.toml` in the data directory: the data
  directory is per host, so per deployment. The file is the operator's; canon reads it as
  it reads its store, refusing a link, another user's file or one open to others, since it
  names a program canon runs.
- canon owns every rule. It reads an item, checks the transition and the quote guard, and
  sends the command the resulting item; a write carries the state canon read
  (`expect_state`), so a command several hosts share refuses a stale write (`item_changed`).
- With a command named, the built-in store is not read for items or written. Unresolved
  items left in it are reported as a warning by `inbox list` and `status`; nothing migrates
  them.
- The command runs through the core's `script/` module, the one that runs a child other
  than `git`: a fixed argv, no shell, its own process group, a deadline, stdout capped and an
  environment of `PATH`, `HOME` and the names `[inbox] env` allows. Its failures are typed and
  name it: `inbox_backend_failed`, `inbox_backend_timeout`, `inbox_backend_refused`. An `add`
  whose reply is lost (a deadline stop, an interruption, an answer cut or unreadable) is
  `inbox_backend_outcome_unknown`, because the command assigns the id and canon cannot tell
  whether it stored the item (STD-03 §R31); the request carries a `key`, the SHA-256 of the
  item as sent less its `filed` and `updated`, and the command must be idempotent on it. A
  scribe pickup lost the same way is reported `outcome unknown` in `unnoted`.
- An imported correction's quote is the verbatim words the entry holds: scribe's `quote`
  when set (a spoken instruction under an agent's statement, or a turn scribe checked), else
  an owner's entry's `content`. An owner's `said` is the `#scribe` line, only `#scribe approve
  <id>` for an approved candidate, so quoting it would let a draft copy the text past the
  quote guard. An agent's entry with no quote is skipped, and reported on every import, as it
  is never picked up. Its source is
  `scribe:<entry id>`, its rule `new`, its repo the entry's project unless `global`, and its
  `at` the session.
- An entry the owner can still cancel (`action.past_cancel_window` not true) is deferred:
  scribe refuses its pickup, and a later import files it, as the Orbit intake does.
- While the inbox holds a bad row the import is refused (`inbox_import_blocked`): a bad row's
  source cannot be read, so its entry would be filed again on every run. One bad row is passed
  over and reported instead (amended 2026-12-28): a gap with no source that the command says
  its own record closed. The command hands canon the item it read (`closed_item`) and canon
  checks the kind, the source and the id, so the rule stays canon's. The command vouches only
  that its record is closed and the item is unambiguous. The row stays bad on every
  surface, because the item's recorded state is wrong, and canon repairs no stored record.
- Concurrent imports are not serialized: two at once can file one entry twice. Imports run
  from one routine or by hand, so no lock is kept.
- A write names the state and the update time canon read (`expect_state`,
  `expect_updated`), so a re-draft another host made in between is refused, not overwritten.
  Each answer is checked against its request (id, quote, state). `expect_updated` is the
  command's own `updated` string echoed byte for byte: re-formatting it would make every
  write of a command that keeps another offset or precision fail as `item_changed`. A
  command should change `updated` on every write; a time to the second lets two writes in
  one second pass as one.
- An approved assistant claim (an agent entry whose author is `assistant`) is skipped and
  reported like a quote-less agent entry: its quote is the assistant's words, and a
  correction carries the owner's.
- `inbox_import` takes neither the scribe program nor its store: a client could point it at
  a store it wrote, and its entries would be filed as the owner's words.
- Only entries no consumer has picked up are imported: the existing Orbit intake has taken
  every entry so far, so the two never file one twice. No backfill flag: there is no entry
  for one to take.
- `draft` is a protocol operation beside `resolve`, carrying `expect_state`: canon checks
  the change and the quote guard, and the command stores the drafted item. A backend's ids
  are its own: an id is a decimal or a token of `[A-Za-z0-9._:-]{1,64}` that does not start
  with `-`, so a backend that
  keys items by its own records needs no mapping; the built-in store keeps issuing decimals.
  Digits are a number only in its one spelling (no leading zero, up to `i64::MAX`); other
  digits, such as `007`, are a token, so no backend id is refused for looking numeric. On
  the built-in store such an id names no item: `inbox show 01` is `item_not_found`, not a
  usage error.
- `inbox_import` uses the server's local `scribe` and store.
  See [The MCP surface](#the-mcp-surface) for the CLI options it excludes.
- A relay list pulled more than ten minutes ago is `scribe_relay_stale`, apart from the
  other relay failures (`scribe_relay_unavailable`), and its message names the list's age.
  The relay's host may be off when the owner is away, which is expected; a live relay whose list
  publishing has stalled gives the same result, and the timestamp cannot tell these apart. A
  caller can skip on that code where a missing, unreadable or malformed spool must still fail.
  `canon.intake` does: it succeeds with a one-line `skipped` naming the age and imports and files
  nothing, so the routine's breaker does not count the hour. `canon inbox import` itself still refuses.
- The pickup is noted with `--author canon` and no `--result`: scribe takes no reference to
  a canon item, and the item's source already points back to the entry. No cursor file is
  kept; an item holding an entry's source is the record that it was filed.


## A lock pins only a commit the canon's source has

**Recorded:** 2026-12-08 · replaces a design that cloned the canon in adopter CI.

### Context

An adopter synced from a local canon clone could pin a commit that never reached the canon,
and CI then vendored rules nobody can find. Checking provenance in the adopter's CI would
need a clone of the canon there, and the canon may be private.

### Decision

- `canon sync` asks the canon's declared URL, with the operator's git credentials, whether a
  branch or tag there reaches the commit it would pin, with or without `--canon`. It is asked
  last, after every other refusal and before any write. A commit none reaches is
  `canon_commit_unpublished`; a URL that cannot be read is `canon_source_unreadable`. Either
  refusal writes nothing to the adopter. The check's `git` may still fetch the advertised
  objects into the mirror or the `--canon` clone (no ref, tag or `FETCH_HEAD`), so a refusal
  can leave new objects there. No other command asks whether a commit is published: `status`
  and `check` read only the clones and mirror they hold.
- `check.sh` embeds the digest of the `canon.lock` it was generated with, and fails when the
  lock differs. `canon check` and the integrity in `canon status` apply the same rule. The
  integrity stage needs no network and runs no git, so it clones and fetches nothing. The
  selected portable scripts run after it and keep their own dependencies (the STD-11 script
  calls `git` when it is available), so only the integrity stage carries the offline guarantee.
- `canon status` reports, per adopter, whether its locked commit is reachable from the
  canon's `origin` remote-tracking refs, offline, as of the canon's last fetch. It does not ask
  the URL, so a commit pushed since the last fetch reads `false` until `canon fetch` moves the
  refs. Only the sync check above asks the URL.
- Amended 2026-12-22: `canon sync --mirrors <dir>` asks no URL. It confirms the commit in the
  URL's mirror under that directory, against the branches and tags the source had at the last
  `canon fetch`. No mirror, or one that does not say when it was fetched, is
  `canon_not_fetched`; a commit none reaches is `canon_commit_not_fetched`. It is for a caller
  with no network, and the caller answers for the directory: whoever can write it can vouch for
  any commit.
- In a shallow clone a graft can cut off the ancestry that would reach the commit, so only
  a positive is proven there: when no branch or tag reaches it, `sync` refuses with
  `shallow_clone` instead of `canon_commit_unpublished`, and `status` reports `published`
  unknown instead of `false`.
- The managed block says: "If a vendored standards file is wrong, attach a patch for the
  canon to the task and stop; never sync from a local canon clone."

### Consequences

- A sync needs read access to the canon's URL, even with `--canon <dir>`, unless `--mirrors`
  names a fetched mirror of it.
- With `--mirrors`, a commit the source has withdrawn passes until the next `canon fetch`. No
  age limit applies; the answer gives the fetch's time instead.
- A `check.sh` written before this change has no lock digest and does not check the lock
  until the next sync.

## Status reads each clone as of its last fetch and says when that was

**Recorded:** 2026-12-10 · found while auditing the kit's decisions · a MUST deviation from
STD-03@3 §R32

**Code anchors:** `crates/canon-core/src/app/status/read.rs` (`locate`),
`crates/canon-core/src/git/mod.rs` (`Repository::fetched`)

**Principles:** CP-5 over CP-2: a reading that says how old it is claims no more than the clone
holds, and `status` stays a reading that changes nothing.

### Context

STD-03@3 §R32 says git automation MUST fetch the relevant refs before judging freshness against
a remote. `status` reads each adopter's clone
`<clones>/<name>` at `origin/<branch>`, or `origin/HEAD` with no branch, and reports each pin
`current` or `behind` from that commit. Nothing fetched, and nothing said so: a remote that had
moved read as `current`.

### Decision

- `status` fetches nothing. The clones are the operator's; a fetch would write their refs, need
  their credentials and a network, and make a reading that changes nothing slow and able to fail
  on one unreachable remote. It queries no remote, as `canon check` does; only `canon sync`
  asks the canon's URL, and only before it writes (the sync decision above).
- Each adopter in `status` states the ref it compared (`ref`) and `fetched`: when the clone last
  set that ref by a fetch or clone, RFC 3339 UTC, from the ref's newest reflog entry
  (`git reflog show`): the time the entry was written, not the committer date of the commit it
  names. `origin/HEAD` is followed to the branch it names. `fetched` is `null` when the ref keeps
  no reflog entry (a fresh clone whose ref was never moved, an expired or disabled reflog), when
  that entry set the ref to a commit other than the one `status` read, or when the reflog cannot
  be read; `null` means unknown, never current.
- A fetch that found the ref already current writes no reflog entry, so `fetched` is when the ref
  last moved, not when the clone last asked: it can be older than the last fetch, never newer.
- `status` adds to its notice, when any adopter was read, that adopters are as of their clones'
  last fetch.
- The deviation is listed in `canon.toml` against `STD-03@3 §R32`, with this entry as its
  decision.
- Rejected: fetching in each clone before the reading. Rejected: the mtime of `.git/FETCH_HEAD`,
  which records a no-op fetch too but needs file metadata outside the core's worktree module, and
  is absent in a clone that never fetched.

### Consequences

- A remote that has moved since the clone's last fetch still reads `current`; the reading says
  when the clone last fetched, and the operator runs `git fetch` in the clone to refresh it.
- `fetched` can read older than the true last fetch, so it can look stale for a clone that is
  current.

## Check and sync hold the worktree lock only around reads and writes, never slow work

**Recorded:** 2026-12-10 · found auditing STD-03@3 §R1 (no lock across slow work); applies §R6
(compare-and-set)

**Code anchors:** `crates/canon-core/src/app/check/run.rs` (`check`),
`crates/canon-core/src/app/sync/vendor.rs` (`vendor`, `generation`),
`crates/canon-core/src/worktree/stamp.rs` (`Worktree::stamp`)

### Context

`canon check` held the adopter's worktree lock, shared, while `check.sh` ran, up to its
600-second deadline. `canon sync` held it, exclusive, across the sealed git reads of the canon
and the publication probe, which asks the canon's URL over the network. STD-03@3 §R1 forbids a
lock across a subprocess or network I/O unless the lock only serializes that work, and this
lock's job is to keep a check or a second sync from seeing half of a sync's writes.

### Decision

- A **stamp** records what a sync writes (`canon.toml`, the vendored directory and everything
  beneath it, the instruction file as declared and as its links resolve): each entry's kind,
  size, modification time and, on Unix, its device, inode and change time, without its bytes.
  Every worktree write renames a new file into place, so any write, creation or removal changes
  the stamp, a rewrite back to the same bytes included.
- `sync` reads the declaration, stamps, and then reads the adopter and the canon, computes every
  file and asks the source for the commit, all without the lock. It then takes the exclusive
  lock, refuses with `concurrent_edit` if `canon.toml` changed or the stamp differs, and writes
  under the lock as before. A writer already holding the lock is refused with `concurrent_edit`
  at that point, after the canon reads, not before them.
- `check` takes the shared lock, rechecks the pins and the generated list, stamps and releases
  it; `check.sh` runs without the lock. It then takes the shared lock again and stamps. If the
  stamps differ, or a writer holds the lock then, the run is refused with `concurrent_edit`
  (exit 1) and no payload, so no result describes two vendor generations. A sync that writes
  nothing leaves the stamp, and the check's result, as they were.
- Rejected: keeping the lock across `check.sh` with a recorded §R1 deviation. Rejected: a stamp
  of the files' bytes, which would read the vendored tree twice under the lock and miss a
  generation replaced and restored during one run.

### Consequences

- A sync may now run, and finish, while a check's script runs; that check is then refused and
  must be run again. A check refused this way already ran its script.
- A stamp also changes when anything else writes or touches those paths during a run (an editor,
  `git checkout`, a `chmod`), which refuses the run just as a sync would.
- On a platform without inode numbers the stamp falls back to size and modification time.
- A sync's profile detection reads the repository's file names without the lock, as nothing
  locks those files against other writers anyway.

## The build script's index fix has no committed regression test

**Recorded:** 2026-12-10 · found by a delivery review of PR #327 · the owner chose this exception
over a fixture-repository test

**Code anchors:** `crates/canon/build.rs` (`commit`, `watch`),
`crates/canon/tests/cli.rs` (`version_is_one_line_naming_the_semver_and_the_build_commit`),
`crates/canon/tests/golden.rs` (`version_matches_a_golden`)

**Principles:** CP-4 over CP-5: a nested cargo build in every test run costs more than the
scratch-clone trial, which measures the index behaviour directly.

### Context

`canon --version` and the MCP server's version name the build commit, with `-dirty` when the
tree has changes. The build script read that state with a plain `git status --porcelain`. A
plain status refreshes the index and rewrites `.git/index`, taking `index.lock`, so a build
started in the background (rust-analyzer, `cargo watch`) could rewrite the index or fail a
concurrent `git add` or `git commit` on the held lock. git documents `--no-optional-locks` for
exactly this background case.

STD-04@3 §R1 asks for a regression test through the production entry point, and §R2 asks for
it to be seen failing before the fix. The build script runs only inside `cargo build`, and the
test harness cannot reach it: a test of it has to run a nested `cargo build` of `canon`.

### Decision

- The build script's status call runs as `git --no-optional-locks status --porcelain`. The fix
  ships with no committed regression test. For this script only, that is a deviation from
  STD-04@3 §R1 and §R2.
- The evidence that stands in for the test was taken on Linux only. A scratch clone of `HEAD`
  with the fixed script committed, whose `.git/index` was set to an old mtime and whose tracked
  files were touched so the index's stat cache was stale, was built with `cargo build -p canon
  --locked`. The fixed script left the index mtime unchanged on a clean tree and on a dirty one.
  The pre-fix script, run under the same conditions, rewrote it. The clean clone reported
  `canon 0.1.0 (<hash>)` and, after a tracked source edit, `canon 0.1.0 (<hash>-dirty)`.
- Rejected: a committed test that runs a nested `cargo build` of `canon` against a fixture git
  checkout with a stale index. It reaches the script through its real entry point, but it adds
  a crate build to each test run and runs cargo inside a test.
- The existing version tests in `crates/canon/tests/cli.rs` and `golden.rs` check the shape of
  the version line. They do not observe whether git writes the index.

### Consequences

- Cost: a change that puts a plain `git status` back into the build script passes the test
  suite. Review is the only guard against that regression.
- The index behavior is not verified on macOS or Windows; the evidence above is Linux only.
- Revisit this when the build script becomes reachable from the test harness, or when another
  git call is added to it.

## Sandboxed standards work reads a private canon only through the adapter

**Recorded:** 2026-12-10 · a standards adoption run stopped without edits because the git in
its sandbox could not authenticate to the canon's private HTTPS source, after a clean pilot

**Code anchors:** `plugin/.orbit-plugin/lib/canon_orbit/tools/sync.py` (`preflight`,
`staged_sync`, `hold`, `redact`), `plugin/.orbit-plugin/lib/canon_orbit/tools/drift.py`
(`reconcile`, `_hold`, `_current`, `render`)
**Principles:** CP-1, CP-3 and CP-5 over CP-4: the credential stays with the owner,
sandboxed work re-vendors through one path on proved readiness, at the price of a staged
sync on each drift call that finds a pin behind and no sync task started.

### Context

`canon sync` asks the canon's declared URL, with the operator's git credentials, whether a
branch or tag there reaches the commit it pins. An agent's sandbox has none of them: the lane's
GitHub login was not the credential the process running git saw. `canon status` reads clones
offline, so `canon.drift` filed sync work it could not know the worker could not do, and the
failure showed only once a worker was running.

### Decision

- The credential stays with the host account Orbit runs the plugin as, set up by its owner.
  Sandboxed work re-vendors only through `canon.sync`, never with `canon fetch`, `git
  ls-remote` or a canon clone of its own.
- `canon.sync` takes `preflight: true`: the same staged `canon sync`, its publication check
  included, with no write-back and no check. It answers `ready` with the exact commit read, or a
  hold: the refusal code, a one-line reason with credentials removed, and the owner's route.
- `canon.drift` runs the preflight whenever a pin is behind and no sync task has started. On
  `ready` it files a task, or moves or refreshes an unstarted one, writing the proof into it. On a
  hold it files nothing and answers `held`; an unstarted task is held with Orbit's `no-drain` hold
  and its description is left alone. The hold carries the tag `canon-preflight-hold`, so a ready
  call releases only a hold this tool set, never an operator's `no-drain`. The next call checks
  again. The task's first step repeats the preflight and stops, editing nothing, on a hold.
  Amended 2026-12-10: the first recorded version changed nothing on a hold, so an unstarted task
  stayed admissible while its source was unreadable.
- Rejected: a canon subcommand that only probes the source, which adds a command-line surface
  and its goldens for what a staged sync already proves. Rejected: `git ls-remote` from the
  adapter, which would be a second fetch path beside canon's and could disagree with it.
  Rejected: passing a credential, a token or a local canon clone into agent work.
- Amended 2026-12-22, approved by the owner: the backend has no network, so the publication check
  could never reach a remote source, and every preflight for one was a hold. The owner's own
  `canon fetch` now fills a mirror on the host, and `canon.sync` passes `--mirrors` with the
  directory `canon_mirrors` names. The plugin gets one more read root for it, only the `canons`
  directory, and still no network and no credential. A preflight says when the mirror was last
  fetched. Rejected: `network` for the plugin, which would open every host to it. Rejected:
  trusting the canon checkout's `origin` refs, which anyone who can write that checkout can set.
- Amended 2027-01-01: an unstarted task written for another canon commit is rewritten only for a
  read proved newer. A standard missing from the read was either removed or not there yet, and only
  the order of the two commits tells which. The adapter asks git for it in the canon checkout, its
  one direct git call: local, with the settings canon's sealed git calls use. An older read keeps
  the task. So does an unknown order: the call answers `unordered` and marks the task once with the
  tag `canon-order-unknown`, which holds nothing. The owner frees such a task by removing its
  `canon-proof:` tag. A task with no proof tag is rewritten once; one whose proof tags name no
  single commit is rewritten with a comment. Rejected: rewriting on an unknown order and saying so
  afterwards, which can lose a newer task. Rejected: a canon option that reports the order, which
  adds a command-line surface for one caller.

### Consequences

- Cost: each `canon.drift` call that finds a pin behind and no sync task started runs one
  preflight, a staged `canon sync`, after its `canon status` call. The `canon sync` child has a
  60-second deadline. Staging before the child, the wait for the sync lock (up to 20 seconds),
  the comparison and removal of the staging copy after it, and the process runner's cleanup of a
  timed-out child (up to 5 seconds per signal wait and per stream join) run outside that
  deadline, so one call can take longer than 60 seconds. A call with nothing behind, or with a
  started sync task, runs no preflight.
- A new canon commit can be synced on a host only after `canon fetch` runs there. That is a step
  of publishing to the canon, not a routine.
- Orbit's admission does not read the preflight. What keeps a held `canon.drift` task from
  starting is its `no-drain` hold, which automatic admission and drains skip; an explicit ship
  still starts it. Work filed by hand, not by `canon.drift`, is checked only if its operator runs
  the preflight first, as the adapter's README says.
- A hold with a task to hold is stored on that task and ends when a later call is ready. A hold
  with no unstarted task is a returned record only: the routine's run keeps it.

## canon declines the UI and UX standard

**Recorded:** 2026-12-10 · approved by the repository owner.
**Code anchors:** `canon.toml::adopt.declined`
**Principles:** CP-1 over CP-3 because the profile should describe the interfaces canon ships.

### Context

canon is a CLI and stdio service with no screen. STD-07@20 governs UI and UX.

### Decision

Decline STD-07 at version 20 and declare the profile `cli`, `rust`, `service` and
`stateful`; do not declare `ui`. The admiral approved this profile, the decline,
and constellation commit `71850df38581443ee4d6a7a92581a7543e559f4d` together.

### Alternative and cost

The alternative was to keep the default UI profile and adopt STD-07 now.

**Cost:** A future screen requires a fresh profile and STD-07 review before it ships.

## Scribe import and legacy citations

**Recorded:** 2026-12-13
**Code anchors:** `crates/canon-core/src/app/inbox/import.rs::import`,
`crates/canon-core/src/app/inbox/scribe.rs::correction`,
`crates/canon-core/src/app/inbox/relay.rs::Relay`,
`crates/canon-core/src/app/migrate/rule.rs::origin` and `records` (removed with `canon migrate`; see git history)
**Principles:** CP-1 takes precedence over CP-7 while existing pickups and evidence depend on these formats.

### Context

[Inbox import](2_design.md#122-scribe) has two effects. Canon files the owner's words,
then acknowledges the entry directly or queues a relay note. A process can stop between
them. The next run needs the same `scribe:<id>` to find the filed item and retry only the
pickup. A one-way JSON feed would leave that second step to the operator. Separately,
migration reads `scribe standard-N` in old reasons to recover the direction and its record
id. Dropping that marker would change the provenance of existing rules.

### Decision

Take a waiver from STD-02@15 §R55 for the existing Scribe import contract and the legacy
citation parser. Keep `--from scribe`, its CLI and MCP options and errors, the direct
command and `SCRIBE_ROOT` forwarding, the relay spool format, and the mapping of active
`standard` entries to corrections and pickups by `canon`. Migration only interprets text
already in a reason. The waiver covers no new sources or other peer integrations.

Moving this code into the CLI would still couple the repository to Scribe. The alternative
is an external adapter that supplies stable source keys, owner quotes and cancellation
state and accepts repeatable pickup requests. Retire the import waiver when that adapter
can resume an interrupted import on both transports without changing stored keys or
requiring a live Scribe process on a relay host.

### Consequences

- Existing callers keep the same command and can retry outstanding pickups after an upgrade.
- Cost: canon maintainers must track changes to both the Scribe entry schema and the relay
  protocol. An incompatible change can stall intake even when the inbox store is healthy.

## Setup and amend take zero-wait single-flight gates outside store transactions

**Recorded:** 2026-12-18 · closes FR-0372 from the STD-03@3 §R1 audit

**Code anchors:** `crates/canon-store/src/store.rs` (`Store::try_hold`, `Hold`),
`crates/canon-core/src/app/setup/flow.rs` (`LOCK`, `install`, `remove`, `recover`),
`crates/canon-core/src/app/setup/recovery.rs` (`Decision::start`, `Decision::apply`, `recover`),
`crates/canon-core/src/app/amend/canon.rs` (`open_for`, `lock_name`, `Canon`, `Canon::apply`, `Canon::write`),
`crates/canon-core/src/app/amend/mod.rs` (`apply`, `lock_name`),
`crates/canon-core/src/app/amend/draft.rs` (`Draft::open`),
`crates/canon-core/src/app/inbox/write.rs` (`write`),
`crates/canon-core/src/worktree/lock.rs` (`Worktree::lock_key`)

**Principles:** CP-1 and CP-4 over CP-2: serialize overlapping mutations with zero-wait,
subject-scoped advisory locks outside SQLite transactions so contending callers fail immediately
without corrupting provider directories or canon trees and unrelated operations never stall.

### Context

STD-03@3 §R1 forbids holding a lock or open database transaction across slow work (a subprocess,
network I/O, or a scan of a large directory), with one explicit exception: a lock whose only job
is to serialize that work, such as a per-key single-flight gate that nothing else waits on. The
kit audit recorded `FR-0372` against `setup` and `amend` because both take a data-directory lock
via `Store::try_hold` and keep it across provider file I/O (`setup`) or Git reads and a
working-tree scan (`amend`). Neither path measured those spans or claimed the §R1 single-flight
exception in a decision.

### Decision

Claim and substantiate the STD-03@3 §R1 single-flight exception for the dedicated `setup` and
`amend` gates. Keep both gates nonblocking (`Duration::ZERO`) and separate from general store
transactions (`Store::write` / `store.db`).

- **Mechanism (`Store::try_hold`, `crates/canon-store/src/store.rs:169–177`, `:245–247`).**
  `Store::try_hold(name)` checks or creates `<root>` as `0700` and acquires the kit's OS advisory
  lock (`cw_fs::Lock::acquire`) on `<root>/<name>.lock` with `Duration::ZERO`. On contention
  (`cw_fs::Error::Locked`), `try_hold` returns `Ok(None)` after a single nonblocking `try_lock()`
  attempt without sleeping or polling. `Hold` owns only `_lock: cw_fs::Lock`; it opens no SQLite
  connection and holds no database transaction. Dropping `Hold` (or process exit) releases the OS
  advisory lock; the lock file itself is never deleted.
- **Setup gate (`<root>/setup.lock`).**
  - **Key, holders and contenders:** `LOCK = "setup"` (`setup/flow.rs:14`), mapping to
    `<root>/setup.lock`. The sole holders and contenders are `setup::flow::install`
    (`flow.rs:83`) and `setup::flow::remove` (`flow.rs:167`), both sharing the single key because
    both mutate the shared `setup` / `setup_pending` tables and user-scope provider trees
    (`~/.claude`, `~/.agents/skills/canon`, `~/.gemini/config/plugins/canon`).
  - **Zero-wait contention path:** Both `install` (`flow.rs:85`) and `remove` (`flow.rs:169`)
    call `store.try_hold(LOCK)?.ok_or(Error::Busy)?` before `recover`, before
    `store.read_before_write()?.setup().all()?`, and before inspecting or touching any provider
    directory. `Error::Busy` translates to `Kind::Refused` with code `concurrent_edit`
    (`setup/mod.rs:207`, `:217`) and writes nothing to provider files, `setup`, or
    `setup_pending`.
  - **Protected work, transaction split and release boundary:** `_hold` stays in scope across
    `recover` (`flow.rs:87`, `:171`, `:228–266`), reading published receipts via
    `Store::read_before_write` (`flow.rs:88`, `:172`), checking `Worktree::root_private`,
    `guarded`, and `plugin_installed`, and running each provider's `Decision::install` /
    `Decision::remove` and `decision.start` (`flow.rs:136–137`, `:197–198`;
    `crates/canon-core/src/app/setup/recovery.rs:83–96`, `:164–203`). Fresh work in
    `Decision::start` first validates the in-memory decision (`Decision::validate`,
    `crates/canon-core/src/app/setup/recovery.rs:128–162`) and reads removal-aside paths with
    read-only `Worktree::exists` calls (`ensure_asides_absent`, `recovery.rs:98–125`) before
    recording the pending decision. It then
    writes `tx.setup().decide(&pending)` in a brief `Store::write` (`IMMEDIATE`) transaction
    (`:92–94`). `Decision::apply` checks provider root identity (`:171–174`), then performs
    provider file changes with `install_files` / `remove_files` (`:175–197`) and publishes the
    resulting receipt rows with
    `tx.setup().replace(provider.name(), root, &rows)` in a second brief transaction
    (`recovery.rs:198–202`; `crates/canon-store/src/repository/setup.rs:101–118`). A successful
    fresh operation therefore uses two
    transactions per provider, with neither transaction open during provider file changes.
    On restart, `recovery::recover` (`crates/canon-core/src/app/setup/recovery.rs:215–262`)
    validates the persisted decision's digest, round-trip, fields, target and guards
    (`recovery.rs:220–254`; install guards `:229–247`, remove guards `:248–253`),
    then calls `decision.apply` directly (`recovery.rs:260`) without
    another `decide`. `Decision::apply` checks the provider root
    before changing files and, on success, publishes the receipt rows and clears the pending
    decision together through `replace` in one transaction
    (`recovery.rs:171–202`; `crates/canon-store/src/repository/setup.rs:101–118`).
    Thus a successful replay uses one publication transaction; recovery validation and root
    identity failures stop before provider changes, and no SQLite transaction or `store.db` lock
    is open across provider file changes. `_hold` drops when `install` or
    `remove` returns (on success or any error) or unwinds.
- **Amend gate (`<root>/amend-<16-hex>.lock`).**
  - **Key, holders and contenders:** `amend::canon::lock_name` (`amend/canon.rs:461–463`,
    re-exported as `amend::lock_name` at `amend/mod.rs:356–358`) formats
    `amend-<worktree.lock_key()>`, where `Worktree::lock_key` (`worktree/lock.rs:41–51`)
    canonicalizes the canon root (`self.resolved()?`) and computes a 16-hex-digit 64-bit FNV-1a
    hash of its bytes (`<root>/amend-<16-hex>.lock`). Every spelling or symlink of one canon root
    maps to the same lock, while distinct canon roots map to independent lock keys. All holders
    and contenders are the callers of `canon::open_for` in `amend/canon.rs`:
    1. `amend::apply` (`amend/mod.rs:301`: `create`, `seed`, `edit`, `own::principle`, and
       format 2 flows via `Draft::open` at `amend/draft.rs:46`);
    2. `inbox::write` (`canon amend --item`, `app/inbox/write.rs:47`, which reads the drafted
       item first and releases its snapshot before calling `amend::apply`).
  - **Stale index repair:** An `editorial` `canon amend` on a format 2 standard regenerates its
    stale `INDEX.md` and takes this gate through `amend::apply` (holder 1). The separate
    `canon reindex` command, also a holder of this gate, has been removed.
  - **Zero-wait contention path:** After checking `canon.toml` exists (`open_for`,
    `canon.rs:372–374`), `open_for` calls `store.try_hold(&lock)` (`canon.rs:379`). `None`
    immediately returns `Error::Refused { code: "concurrent_edit", .. }` (`Kind::Busy` at
    `amend/mod.rs:233`) before re-reading `canon.toml`, running Git, scanning the canon tree, or
    writing any file.
  - **Protected work, transaction boundary and release boundary:** `hold` is stored in
    `Canon._hold` (`canon.rs:61`) and protects re-reading `canon.toml` (`:387`), checking
    `expected` (`:415–422`), reading `HEAD` and its tree via `Repository::commit("HEAD")` and
    `repository.tree` (`:425–441`), scanning the canon working tree via `worktree.tree(&path)`
    (`:442–446`), caller reads (`seed::source`, `renumber::citing`), lint, and the guarded working-tree writes and rollback
    (`Canon::apply` at `:124`, `Canon::write` at `:186`, `write_guarded` at `:221`,
    `Canon::rollback` at `:257`). None of these callers opens a `Store`
    write transaction while holding `Canon._hold`. `_hold` drops on any early `Err` inside
    `open_for`, or when the owning `Canon` (or `Draft`, `draft.rs:27`) drops at the end
    of the flow.
- **Why unrelated operations never wait on these gates.**
  1. Contenders on the same key pass `Duration::ZERO` and fail immediately with `concurrent_edit`
     rather than blocking.
  2. Each gate uses a dedicated advisory lock file (`setup.lock` or per-canon `amend-<key>.lock`)
     that no other operation ever acquires: `amend` on another canon directory resolves a
     different FNV-1a key; `store.db` operations (`Store::read`, `Store::read_before_write`,
     `Store::write` for `inbox` / `gap` / receipts) use SQLite's own locking on `<root>/store.db`;
     the kit's `audit.jsonl` uses `cw_app`'s log lock; and `adopt`, `sync`, `check` and
     `baseline` use `Worktree::hold_root` / `hold_root_shared` on the target repository directory
     inode. Unrelated commands never inspect or wait on `setup.lock` or `amend-<key>.lock`.
- **Rejected alternative:** Splitting `setup` or `amend` into lock-free pre-reads plus a final
  stamp-and-write critical section (like `check` / `sync` in
  [Check and sync hold the worktree lock only around reads and writes, never slow work](#check-and-sync-hold-the-worktree-lock-only-around-reads-and-writes-never-slow-work)),
  or replacing `Duration::ZERO` with a blocking wait. Rejecting early on a single-flight gate
  prevents wasted provider staging/recovery or canon Git/lint work that a concurrent writer
  would invalidate, and keeps contention fail-fast (`concurrent_edit`) rather than stalling
  callers.

### Consequences

- `setup` (`install` and `remove`) and `amend` (plus `amend --item`) satisfy STD-03@3 §R1 under its single-flight exception without
  blocking unrelated store or canon operations; `FR-0372` is closed.
- Cost: a concurrent `canon setup` against another `canon setup` (even targeting a different
  provider, since both share `<root>/setup.lock`) or a concurrent `amend`
  against the same resolved canon root fails immediately with
  `concurrent_edit` until the active run completes, and must be retried. Any future caller that
  uses `Store::try_hold` must keep `Duration::ZERO`, separate from `store.db` transactions, and
  name its lock key and holders here.

## Pruning an old diagnostic trusts its private name

**Recorded:** 2026-12
**Code anchors:** `crates/canon-store/src/prune.rs::remove_recorded`; `canon.toml` `[[adopt.deviation]]`

### Context

After each save, `canon` deletes recorded diagnostics past the 20 newest. It
renames each one to `<name>.log.pruning`, checks its digest there and deletes
that name. STD-03@3 §R29 requires proof of ownership of the very object being
deleted. The digest gives that proof for the file `canon` moved, but both the
rename and the delete go by name. A file that another program puts at the
private name before the rename is replaced, and one put there after the check
is deleted.

### Decision

Deviation from STD-03@3 §R29 for that private name only: `canon` treats
`<name>.log.pruning` as its own while it removes a diagnostic, and
[the inbox reference](../../reference/inbox.md#backend-and-scribe-diagnostics)
says what can be lost.

- Only a program that writes to canon's own temporary file name, during one
  removal, can trigger it. An edit to the diagnostic under its ordinary name
  is still kept.
- What can be lost is a file in the diagnostics directory, which holds copies
  of old command output.

**Rejected alternative:** moving the file into a new private directory and
comparing file identity before each delete
([closed pull request 645](https://github.com/constellation-works/canon/pull/645)).
It was larger than the problem, and because no system call deletes by
descriptor it still left a smaller gap of the same kind.

### Consequences

- Cost: such a file can be lost without a report.
- This holds only because old diagnostics can be lost without harm. If this
  removal ever guards something that cannot be, the deviation ends and the
  private name must be protected as well.

## The shape of canon's units predates the unit rules

**Recorded:** 2026-12-23 · STD-02@21, which adds R58 to R61. It binds new and restructured units
and asks a repository that adopts it to record where it stands until then.

**Code anchors:** `crates/canon-core/src/app/`; `crates/canon-core/src/format/`;
`scripts/check-dependency-direction.sh`

**Principles:** CP-3 and CP-4: keep the enforced import rules uniform and apply the new layout rules as units are restructured.

### Context

canon's core was laid out before these rules. An app keeps its submodules private, and its
`mod.rs` re-exports what another app needs. The gate enforces that. The format module holds many
small functions, most of them pure readers and writers of one text format. Its `date`, `glob`
and `retire` modules are crate-private, and `wrap` is private to `format`.

### Decision

Keep the layout, and take waivers for the units as they are:

- **STD-02@21 §R58, not met.** Parents forward functions of their private children, such as
  `app/status`, `app/sync`, `app/lint` and `format/vendor`. `app/amend/text` uses `pub(in …)`.
- **STD-02@21 §R59, partly met.** The rule allows a pure decision, an app's one entry point and a
  utility leaf as free functions. Some functions shared between apps are none of these, such as
  `locate` in `app/sync` and `app/status`.

**STD-02@21 §R60** has no waiver. Apps are application units, which it leaves out, and a search
of the fields of the other units found none that keeps the runtime's state or context.
**STD-02@21 §R61** has no waiver either: each `app/` and `format/` subdomain declares its allowed
direct sibling imports in [docs/architecture/canon-core.md](../../architecture/canon-core.md), and
`scripts/check-dependency-direction.sh` enforces them.

Rejected: restructuring now, which the standard does not ask for and which would move most of the
core for no change in behaviour.

### Consequences

- A new unit, and any unit being restructured, follows R58 to R61. A reviewer holds it to them.
- A waiver ends for a unit when that unit is restructured.
- Cost: reviewers must track the R58 and R59 waivers for existing units until those units are restructured.

## A published root release cannot be promoted

**Recorded:** 2026-12-28
**Code anchors:** `RELEASING.md`; `scripts/release-promote.sh`
**Principles:** CP-1 and CP-3 over CP-4: a published tag is not moved and no empty
promotion merge is staged, so the ordinary promotion flow resumes with the next
release at the price of cutting it.

When a remote has no `main` and its first published release tags a root commit,
there is no parent at which to create `main` for a promotion pull request. Creating
it at the tag leaves no commits to merge. Moving a published tag would change the
release identity.

For this case only, waive STD-16@3 §R8 and §R10: skip the root release's promotion
gate, pull request, merge and verification. Cut a new release from a validated
descendant, create and protect `main` at that tag's first parent, and promote the
new release using the ordinary procedure. A candidate not yet published must instead
gain a parent before it is tagged.

Rejected: creating `main` at the root tag, which leaves no commits to merge, and
moving the published tag, which would change the release identity.

### Consequences

- Cost: the root release is published without promotion, and the normal promotion
  history begins only with the next release.

## Upkeep, health and foresight are removed

**Recorded:** 2026-12-27 · an approved trim of what canon carries; canon is in maintenance mode

**Code anchors:** `crates/canon-core/src/format/config.rs`; `crates/canon-core/src/format/index.rs`

### Context

`canon upkeep` computed candidates for retiring rules, `canon health` measured the canon, and
`canon foresight` listed questions an owner answers in `foresight.toml`. They brought two format
keys, two files, four lint codes and five MCP tools. No canon the tool knows of holds an answer,
a kept rule or a closed pass.

### Decision

- The three commands, their MCP tools, the `foresight_*` lint codes and the upkeep reading of
  `canon status` are removed. Nothing replaces them.
- The `[canon.upkeep]` table and the `kept` key of `rules.toml` have no use any more. 0.2.0 accepts
  and ignores them, and `lint`, `status`, `amend` and `sync` name each on stderr (`key_retired`);
  the release after it refuses them (STD-01 §R35). `sync` reads an older canon commit that holds
  one, which nobody can edit. An `amend` that rewrites a `rules.toml` leaves `kept` out.
- `resolve` and `check` read a vendored `rules.toml` that holds `kept` and say nothing: only the
  canon's owner can remove it, and the four commands above tell them.
- `canon status --report`, removed in the same release, is accepted and ignored the same way.
- A leftover `foresight.toml` or `UPKEEP.md` is the owner's own file, like any other at the
  canon's root.
- `foresight` stays an origin. It says why a rule exists, and rules already state it.

### Consequences

- An owner deletes the `[canon.upkeep]` table and any `kept` key before the release after 0.2.0.
  From then on a canon commit that still holds one can no longer be synced to; sync to a later one.
- Cost: nothing computes which rules are unused, contested or overlapping. The owner finds them
  by reading the canon, the inbox and `canon check --by-rule`.
- The budget (`[canon.budget]`, `over_budget`) stays: it is a warning where a rule is added.
