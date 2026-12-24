---
title: "Design: canon"
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-24
status: Accepted
feature: 0-canon
type: design
doc_role: design
summary: "Approved design, nothing built: the canon format (`canon.toml`, five prose files, a tool-owned `rules.toml`, portable `checks/`), `canon amend` with origin, check kind and merge, vendoring with the adopter's own declaration and a lock, the inbox of gaps, misses and corrections, the upkeep pass, foresight questions, status and health, the agent surface, the Orbit and scribe adapters, and the migration of the constellation canon and plugin."
---

# Design: canon

The owner approved this design on 2026-11-29. Nothing here is built. Where the design
changes how the standards plugin behaves today, it says so and gives the reason. Facts about
today's plugin were read from the umbrella's `.orbit-plugin/` directory at constellation `a433a2d`.

## 1. The loop

```
 gap, miss or correction ─► inbox item ─► drafted change ─► the owner approves (a commit)
          ▲                                                          │
          │                                                          ▼
 agents apply and check ◄─ adopters sync to a pin ◄─ a new version of a standard
```

Every part of the tool serves one step of this loop, or reports on it. Two side passes keep
the loop honest: **upkeep** removes what the loop no longer uses, and **foresight** covers the
failures the loop must never be allowed to learn from.

## 2. The parts

| Layer | What | Needs |
|---|---|---|
| Format | The layout of a canon and of an adopter's vendored copy, as a versioned specification | Nothing |
| Core | The `canon` binary: lint, amend, adopt, sync, check, status, resolve, inbox, upkeep, foresight, health | `git` |
| Agent surface | One skill, the managed block in the instruction file, vendored task instructions, an MCP server | An agent harness |
| Adapters | An Orbit plugin and a scribe import | Orbit, scribe |

The core never calls an adapter. An adapter calls the core with `--json` and adds what only its
host can: a schedule, a task, a verified quote.

## 3. The canon format

Format 1 is today's layout with three additions. A canon that passes today's lint needs only
the migration in section 14 to become a format 1 canon; no rule text moves.

### 3.1 `canon.toml`

One file name with two tables. A repository that hosts a canon has `[canon]`; one that adopts
has `[adopt]`; one that does both has both.

```toml
[canon]
format = 1
name = "constellation"            # shown in the managed block and written in every lock
path = "docs/standards"           # the directory holding the STD-nn-<slug>/ directories
retired = [                       # ids never reused; today this is scraped from README prose
  { id = "STD-10", into = "STD-11" },
  { id = "STD-13", into = "STD-09" },
]

[canon.budget]                    # optional, section 8
"STD-07" = { rules = 48 }

[canon.upkeep]
every = 20                        # normative changes between upkeep passes, section 8

[[canon.adopter]]                 # who adopts; replaces the umbrella's operations/scripts/repos.tsv for this
name = "orbit"
url = "https://github.com/constellation-works/orbit"
branch = "agent-main"
```

The `[adopt]` table is in section 5.

### 3.2 A standard

`STD-nn-<slug>/` keeps its five prose files and their roles:

| File | Holds |
|---|---|
| `STD-nn.md` | Frontmatter (`id`, `title`, `summary`, `tags`, `version`, the dates, `related`, `binds`), then the rules, where they apply and how to deviate |
| `why.md` | The reason for each rule |
| `checks.md` | What enforces each rule, in words |
| `exemplars.md` | Worked examples |
| `CHANGELOG.md` | One entry per version, plus editorial entries |

The tool parses three things in them: the frontmatter of `STD-nn.md`, the `- **Rn.**` rule
bullets, and the `###` cluster headings under `## Rules`. Everything else is prose for people
and agents. The id prefix `STD` and the citation form `STD-nn §Rn` are fixed in format 1.

### 3.3 `rules.toml`: the facts a machine needs

Each standard gains one file the tool owns and nobody edits by hand. The values below
illustrate the shape; they are not read from the canon:

```toml
[R7]
state = "live"                    # live | retired
cluster = "SKILL.md"
added = { version = 1, date = "2026-11-22" }
changed = { version = 5, date = "2026-11-29" }
origin = "direction"              # incident | direction | foresight | seeded | unrecorded
refs = ["note-a"]
check = "review"                  # portable | local | review

[R16]
state = "live"
cluster = "Size"
added = { version = 1, date = "2026-11-22" }
origin = "incident"
refs = ["task-a"]
check = "portable"
script = "checks/context-size.sh"

[R3]
state = "retired"
retired = { version = 9, date = "2026-12-04" }
merged_into = "R12"               # only when a merge retired it
```

Why a sixth file and not a stricter grammar for the prose files. The reports in sections 8 and
10 need, for every rule, when it was added and last changed, where it came from and how it is
checked. Today the first lives in changelog prose whose form differs from file to file, the
second in reason prose, and the third in a table cell that reads `review-only` or anything
else. Making all three parseable means three grammars over files meant for reading, and the
existing `line_wrapped` lint already shows what that costs. One index, written in the same call
that writes the prose, keeps the prose free.

`canon lint` holds the two in step: every rule bullet has an index entry and the reverse, a
retired bullet has `state = "retired"`, a `portable` check names a script that exists, and
every `refs` value appears in the rule's reason entry.

Origins:

| Origin | Meaning | `refs` |
|---|---|---|
| `incident` | Something went wrong, or had to be done twice | The task, friction, PR or commit |
| `direction` | The owner stated it, as a correction or a request | Where the owner said it |
| `foresight` | It answers a foresight question; no incident yet | The question id |
| `seeded` | Copied from another canon when the standard was created | The source canon and commit |
| `unrecorded` | The rule predates this field | None |

### 3.4 `checks/`: checks the canon ships

A standard may hold a `checks/` directory of POSIX `sh` scripts. Each is named in `rules.toml`
by the rules it enforces, is vendored with the standard, and is run in every adopter by the
generated `check.sh` (section 5.3). A script runs from the adopter's repository root, reads
only the working tree, prints one line per finding as `STD-nn §Rn <path>: <what>`, and exits 0
(clean), 1 (findings) or 2 (cannot run).

This replaces the STD-11 lints that are written into today's generator, which make the
integrity checker know one standard's rules.

The three check kinds are what make the question "is this rule enforced here?" answerable:

| Kind | Enforced by | Known to hold in an adopter when |
|---|---|---|
| `portable` | A script in the canon's `checks/` | The standard is adopted |
| `local` | A gate each adopter owns (a lint, a test, a CI step); `checks.md` says what it must catch | The adopter declares it (section 6.3) |
| `review` | A reviewer | Never by machine |

A rule gated only in part is `local` with `partial = true`, and reports count it apart.

### 3.5 `instructions/`

A canon may hold `instructions/*.md` at its root. They are vendored verbatim beside the
standards. Today's `task-implement.md`, `task-review.md` and `task-pilot.md` move there.

### 3.6 Versions

Unchanged from today. A standard has one positive integer `version`. A normative change (a
rule added, removed or changed in meaning) bumps it, once per commit. An editorial change does
not. A rule number is never reused or renumbered. A retired standard's id is never
reused, except by the canon's one `renumber` (section 9.6 of the format reference):
once per canon, a retired number may be given out again to a moved standard. The
retired entry records `until`, the last version the retired holder carried under that
number, and the moved standard's version starts above it, so a citation at or below
`until` still names the retired holder while a citation above it names the moved
standard. An unversioned citation defaults to the moved standard; read with `--as-of`
earlier than the renumbering date, it names the retired holder instead. A moved
standard's old number is never given to another standard.

### 3.7 The format and the tool

`format` in `canon.toml` is the contract between a canon and the tool. The tool refuses a
format it does not know, naming the version it needs. This replaces today's rule that the sync
generator must be byte-equal to a copy inside the canon commit, which is what forces the tool
and the canon into one repository.

## 4. Changing a rule

`canon amend --input change.json` writes one change across a standard's files in the canon's
working tree, validates the result with the lint, and commits nothing. A refusal changes
nothing.

| Op | Does | Bumps the version |
|---|---|---|
| `create` | A new standard from `_template/` at version 1, with the next free id. With `from`, a copy of a standard in another canon at a named commit, every rule `seeded` | — |
| `add` | A new rule with the next free number in its cluster | Yes |
| `change` | New text for a rule | Yes |
| `retire` | The bullet reads `*Retired in vN.*`; the number stays | Yes |
| `merge` | One rule takes new text; the rules it absorbs are retired with `merged_into` | Yes |
| `editorial` | Wording, `binds`, a moved example | No |

What is new against `standards.amend`:

- **`add` and `create` require an origin and a check kind.** A rule cannot enter without
  saying where it came from and how it is enforced, even if the answers are `direction` and
  `review`.
- **`merge`** exists because consolidation is otherwise two ops and a lost link. A citation
  of a retired rule resolves through `merged_into`: `canon resolve` and the lint of an adopter
  both answer "STD-nn §R3 was merged into §R12 in v9".
- **`from`** on `create` exists so that borrowing is visible. A rule copied from someone
  else's canon is marked `seeded` until an incident or a direction here replaces that origin,
  and the upkeep pass lists seeded rules with no local use first.
- **The budget warning.** When a change takes a standard past its line in `[canon.budget]`,
  the output carries `over_budget` with the count and the line. The change is still written:
  the owner sees the warning in the diff and decides.
- **`source`** is an optional field naming where the owner asked for the change (an inbox item
  id, a session, a message). It is written into the changelog entry.

Today's refusal codes are kept (`version_conflict`, `rule_exists`, `rule_retired`,
`unknown_rule`, `unknown_cluster`, `canon_invalid`, `concurrent_edit` and the rest). New ones:
`origin_required`, `check_required`, `merge_invalid`, `format_unsupported`, `rule_number_used`
(an explicit number on `add` at or below the highest used), `source_not_found` (a `from`
that cannot be read) and `rollback_failed` (a write failed
and putting back failed too, so the tree may hold part of the change). A refusal before the
first write — validation, a version or lock check, or the recheck that no file changed while
the change was prepared — writes nothing, so every other such failure leaves the tree
byte-identical. A conflict or I/O failure during a multi-file write rolls back newest first,
restoring only files that still hold this run's bytes and leaving intervening foreign bytes in
place; the failure keeps its own code.

**The change.** One JSON object; an unknown field is `invalid_input`.

```json
{
  "op": "add",
  "standard": "STD-nn", "expect_version": 4, "rule": "Rn", "absorbs": ["Rn"], "cluster": "Layout",
  "text": "…", "why": "…", "check": "<checks.md cell>", "exemplar": "…",
  "kind": "review", "script": "checks/x.sh", "partial": false,
  "origin": "incident", "refs": ["…"],
  "binds": {"tags": [], "globs": []},
  "changelog": "…", "source": "…",
  "slug": "…", "title": "…", "summary": "…", "intro": "…",
  "applies_to": [], "tags": [], "related": [], "rules": [{"cluster": "…", "text": "…", "…": "…"}],
  "from": {"canon": "../other-canon", "rev": "<commit>", "standard": "STD-nn"}
}
```

- `kind` is the `rules.toml` `check`; `check` is the `checks.md` cell.
- `refs` are generic record ids. They replace `standards.amend`'s `tasks`, `frictions` and
  `scribe_entries`; the Orbit adapter translates those (section 12).
- `rule`, `cluster` and the rule fields apply to the rule ops; `slug` through `rules` to
  `create` only, each entry of `rules` taking the rule fields plus `topic`.
- `binds` applies to `editorial` and `create`.
- `absorbs` applies to `merge`: the rules of the same standard retired into `rule`.
- `from` applies to `create`, in place of `rules`: the standard is read from the other canon's
  git objects at `rev`, and every rule is `seeded` with the one ref `<name>@<commit12>`.
- **Decision (2026-12-05):** a rule retired in the source is copied retired, keeping its number
  and `merged_into`, with its bullet and `checks.md` row stamped `Retired in v1`, since the copy's
  first version is the only one it has. Refusing such a source, or renumbering its live rules, were
  the alternatives; both lose the source's numbering, which its citations and merge chains use.
- [reference/amend.md](../../reference/amend.md#amend) lists what each op needs.

**The result.** With `--json`, and as the MCP tool's result:

```json
{
  "dir": "…", "standard": "STD-nn", "op": "add", "rules": ["R9"],
  "directory": "docs/standards/STD-nn-<slug>",
  "from_version": 4, "to_version": 5, "pending": false,
  "files": ["…/STD-nn.md", "…/why.md", "…/checks.md", "…/CHANGELOG.md", "…/rules.toml"],
  "warnings": [{"code": "over_budget", "live": 13, "line": 12}],
  "follow_up": ["…"]
}
```

`pending` is true when the change joined a version not yet committed: one bump per commit.

**Approval.** The tool writes; the owner's commit to the canon is the approval. Run alone, the
tool cannot prove that the owner said the words in `source`; it records the claim and leaves
the proof to whoever reviews the diff. With the scribe adapter the quote is checked against the
transcript, and with the Orbit adapter the approval is a decision task (section 12).

## 5. Adopting

### 5.1 The adopter's declaration

```toml
[adopt]
canon = "https://github.com/constellation-works/standards"
standards = ["STD-01", "STD-02", "STD-11"]
path = "docs/standards"                     # default
instruction_file = "AGENTS.md"              # default; a symlink is followed and kept

[adopt.binds]                               # globs added to a standard's own; never removed
"STD-07" = ["crates/orbit-web/**"]

[adopt.gates]                               # section 6.3
"STD-01 §R5" = "make cli-contract"

[[adopt.deviation]]                         # section 6.2
rule = "STD-02@11 §R43"
decision = "docs/design/store/4_decisions.md#one-writer-per-store"
```

Today the adopted set exists only as the `--adopt` flags of the last sync and as the vendored
result, and an adopter's extra binds live in the plugin's configuration on one host. The
declaration puts what a repository intends in the repository, where a PR reviews it.

`canon adopt STD-05` edits the list. It vendors nothing. Its grammar is
`canon adopt (<STD-nn>... [--remove] | --list) [--canon-url <url>] [--dir <dir>]`: the ids are added,
or with `--remove` dropped, all of them or none, as one audited change. Only the list's bytes
change (an id is appended after the last element; a removed one goes with its comma), so
comments and order elsewhere in `canon.toml` are kept. With no `[adopt]` table, or no
`canon.toml`, `--canon-url <url>` starts the table; `--canon` always means a local clone, as on
`sync`. An added id is looked up in the canon's mirror (section 5.2) at its default commit, and
refused when the canon lacks it (`standard_unknown`) or retired it (`standard_retired`). With no
mirror yet, `adopt` fetches it first, as `fetch` does; with one, it uses no network. A canon no
mirror can hold, such as one at a local path, is not read: the ids are written with a warning.
`--remove` reads no canon. `sync` still resolves each id at the commit it vendors. `--list` prints
what the canon offers and writes nothing anywhere (STD-01 R31): without a mirror it refuses
(`canon_not_fetched`), and `canon fetch --canon-url <url>` fills one before anything is declared.
Beside a declaration, `fetch` and `--list` refuse another URL than the declared one
(`canon_url_conflict`), so neither reads a canon the caller did not name.
Refusals, each writing nothing: `adopt_not_declared` (an addition with no table and no
`--canon-url`), `standard_invalid` (not `STD-nn`, a usage error), `standard_duplicate` (already
declared, or named twice), `standard_not_adopted` (`--remove` of an id not declared; with no table,
every removal, as nothing is declared), `adopt_ids_empty` (the MCP tool's
`ids` list is empty), and `adopt_remove_canon_url_conflict` (`remove` and `canon_url` are both
set in an MCP request). `adopt` reads the canon without a lock, then takes an advisory
lock on the repository directory, reads `canon.toml` again and holds the lock through
the durable write; a declaration that names another canon by then is `concurrent_edit`. The lock follows the directory inode, so path aliases and
separate data directories coordinate without adding a file. `concurrent_edit`
is retryable and means another operation holds the lock or the final byte check
detected an edit. `check` takes the same lock shared, only to read and stamp the vendor
generation before and after its script, so checks run together and only a writer's hold
refuses one (section 5.3). The command grammar was decided in formation request req-g-11-991e6853.

`canon lint` checks the declaration, alone or beside `[canon]` in one report, under the
standard `adopt`: `standard_invalid` (an id in `standards` or a `binds` key not `STD-nn`),
`standard_duplicate`, `gate_invalid` (a `gates` key not `STD-nn §Rn`, or no command),
`deviation_invalid` (a `rule` not `STD-nn@<version> §Rn`, or a `decision` not a path beneath
the root), `config_invalid` (an unknown key, an unsafe `path` or `instruction_file`, an empty
`canon` or glob), and the warning `not_adopted` (a bind, gate or deviation naming a standard
`standards` does not list). `lint` does not read the vendored copy: `check.sh` (section 5.3)
checks its integrity against `SHA256SUMS`, and `canon check` runs it.

### 5.2 `canon sync`

`canon sync [--to <commit>]` makes the vendored directory equal to the declaration at one
canon commit. It reads the canon from git objects, never from a working tree, so a vendored
copy always corresponds to a commit. Before it writes, it also asks the declared URL whether
that commit is published (below).

| Written under `path` | Content |
|---|---|
| `STD-nn-<slug>/` | A byte copy of the standard: the five prose files, `rules.toml`, `checks/` |
| `instructions/` | A byte copy, when the canon has it |
| `README.md` | Generated: the adopted standards and versions, the canon name and commit, how to deviate and how to re-sync |
| `canon.lock` | The canon url, name and commit, each `STD-nn@version` with its tree hash, the format, and the tool version that wrote it |
| `check.sh` | Generated, section 5.3 |
| `SHA256SUMS` | Over every other file |

It removes the directory of a standard that is no longer adopted, and it rewrites the managed
block in the instruction file between `<!-- canon:begin -->` and `<!-- canon:end -->`: a
heading with the canon's name, one line per adopted standard with its pin and a link, and the
sentences on deviations and review, and the sentence "If a vendored standards file is wrong,
attach a patch for the canon to the task and stop; never sync from a local canon clone." It
accepts today's `constellation-standards` markers and replaces them.

Where the canon comes from: `--canon <dir>` names a local clone; otherwise the tool uses its
mirror under `canons/` in its data directory (`--root`, else `CANON_ROOT`, else `~/.canon`),
which `canon fetch` fills, or the first `canon adopt`. `fetch` is the only command that moves an
existing mirror's refs; a sync's
publication check may add objects to the mirror or the `--canon` clone, never a ref. Before it
writes to the adopter, `sync` asks the canon's declared URL whether a branch or tag there reaches the commit it would
pin, and refuses one that none does (`canon_commit_unpublished`) or a URL it cannot read
(`canon_source_unreadable`): a lock never pins a commit that only a local clone has. That
check runs `git` in the operator's profile and, when the mirror or `--canon` clone lacks an
advertised tip, fetches those objects into it, writing no ref, tag or `FETCH_HEAD`, so a refusal
leaves the adopter untouched but may leave new objects in the source clone. A
caller with no network passes `--mirrors <dir>`, with or without `--canon`: the check then asks no
URL and reads the URL's mirror there, as of the last `canon fetch`. It refuses `canon_not_fetched`
without one, `mirror_mismatch` for one cloned from another URL, `canon_url_unsupported` for a local
path or `file://` URL, which no mirror holds, and `canon_commit_not_fetched` for a commit it does
not show on a branch or tag. Without `--mirrors`, a sync with `--canon` reads no mirror and asks the
URL. A shallow clone whose history cannot show a branch or tag reaching the commit is refused as
undecided (`shallow_clone`), never as unpublished.

Three properties are part of the design:

- **Deterministic.** The same tool version, canon commit and declaration produce the same
  bytes.
- **Nothing from the canon runs during a sync.** A canon's scripts run only in `check`.
- **A sync is a diff to review.** `sync` prints the changelog entries between the old pin and
  the new one, and lists every added check-script path, every retained check-script path whose
  bytes changed, and every removed check-script path. Rules are instructions that
  agents follow, and check scripts are code that CI runs, so adopting a new pin is a
  supply-chain step and gets a PR like any dependency bump.

As built, settled by formation-0-capt:

- **The mirror.** `fetch` clones with no checkout into `canons/<key>` in the data directory (cloned
  beside it in a fresh per-attempt staging directory and renamed into place, then its default is
  settled in the final directory, so path-scoped Git configuration applies as in an update; an
  unsettled marker hides the clone from readers until discovery succeeds, including after an
  interrupted first fetch; a clone whose discovery fails, or whose readiness transition (the
  marker's removal and the sync of its directory) fails, is renamed out of sight and removed
  when withdrawal succeeds. A leftover private staging directory alone does not block another
  fetch: the error names it and says the fetch can be retried without removing it. If the final
  key remains occupied, the error names that key and reports the unsettled marker only when its
  state was verified; inspect the entry before retrying. A clone whose rename landed but whose
  parent directory sync then failed is reported as published then removed only after withdrawal
  is confirmed. A concurrent mirror at the public key is left alone and reported as the remaining
  key occupant),
  the key
  being the URL made one directory name (scheme and user dropped, other characters folded to
  `-`, a trailing `.git` dropped) and the first 8 hex digits of the URL's SHA-256, so two URLs
  that fold alike keep two mirrors. It is not a bare clone, so the `git/` module reads it like
  any clone. A later `fetch` makes the mirror's branches and tags equal to the remote's: it moves
  what moved and drops what the remote no longer has. Neither a clone nor an update leaves a
  branch of the mirror's own, so `--to <name>` finds a branch only among `origin`'s, and
  `origin/<name>` never means a tag or branch the remote gave that name. `fetch` then discovers the remote's
  default: when Git can infer one from the remote's symbolic `HEAD` or a
  detached `HEAD` at exactly one branch tip, it sets `origin/HEAD` with
  `git remote set-head origin --auto`. If the remote is reachable but has no
  inferable default (empty, unborn, dangling, or detached at no branch tip or
  at several), it clears `origin/HEAD` instead of keeping an earlier default.
  Transport failures still fail the fetch.
  `fetch`, and each `sync` that reads a mirror (without `--canon`, or with `--mirrors` even
  with `--canon`), refuses a mirror whose `remote.origin.url` is not the declared URL
  (`mirror_mismatch`).
- **Transports.** A canon URL that `fetch`, a sync without `--canon`, or a sync with `--mirrors` reads must be
  `https://`, `ssh://`, `git://` or the ssh form `[user@]host:path` (its host may be a bracketed IPv6 address, `[::1]`), checked before any
  `git` runs; a local path, `file://` or a remote helper
  (`fd::`, `<helper>::`) is refused (`canon_url_unsupported`). A local clone is read with
  `--canon <dir>`, which `fetch` never touches; the provenance check below may still add objects
  to that clone. With `--canon` and no `--mirrors`, publication also accepts local paths. With
  `--mirrors`, the URL's mirror is read even with `--canon`, so a local path or `file://` URL is
  refused as `canon_url_unsupported`, and a remote helper as `canon_url_invalid`, which the
  `--canon` URL check refuses first.
  All declarations must omit passwords and HTTPS userinfo. Use Git credential
  helpers for HTTPS. SSH permits a login name. Percent escapes in the authority
  are refused. Invalid addresses, including remote helpers with `--canon`,
  fail with `canon_url_invalid` before publication. An accepted source that
  Git cannot read fails with `canon_source_unreadable`.
- **Names.** A canon file name holding a control character is refused, as one that leaves the
  root is (`path_outside_root`), so no name can split a `SHA256SUMS` line.
- **The canon side.** A sync reads `canon.toml` at the commit, refuses a `format` it does not
  know (`format_unsupported`, section 3.7), and takes `[canon] path` and `name` from it.
- **What a sync prints.** The old pin is read from the old `canon.lock`, else from each
  vendored `STD-nn.md` in either layout. The changelog entries between the pins come from the
  new `CHANGELOG.md`; a check script is reported as added, changed when its bytes differ from
  the old copy at a retained path, or removed when an old path is absent from the new copy; a
  deviation is listed when its rule's `added`, `changed` or `retired` version in the
  new `rules.toml` is later than the version it cites.
- **What a preview is.** `canon sync --dry-run` is the same flow stopped before its first
  write, so it refuses where a sync refuses and counts what a sync then writes. It lists each
  rule the sync brings once, from the two copies' `rules.toml` and rule text, and separates
  what needs a decision (a rule that applies here and that no script fully checks, a deviation
  whose rule changed, a retired standard) from what comes along. It only reports, so it is not
  audited and takes the lock shared, never exclusive (STD-01 R31). It names the check scripts
  that differ and runs none. A `sync` gives the same `rules` in its JSON.
- **check.sh** exits 2 when no SHA-256 tool is installed. An integrity failure exits 1, and
  no canon script runs after one. Otherwise each `checks/*.sh` runs from the repository root:
  any finding exits 1, else any other non-zero exit is 2, else 0.
- **Concurrency.** A sync stamps what it writes (`canon.toml`, the vendored directory and
  the instruction file, declared and resolved: each entry's kind, size and change identity,
  not its bytes) before it reads the adopter, then reads the canon from git, computes every
  file and asks the source for the commit without the adopter's lock, since those are slow
  work (STD-03 R1). It then takes the lock, exclusive, and refuses with `concurrent_edit`
  when another operation holds it, when `canon.toml` no longer holds the bytes read, or when
  the stamp differs; the writes follow under the lock. The instruction file is also replaced
  only while it holds what was read. Vendored files are staged and renamed one at a time, so
  a sync stopped part way leaves a tree `check.sh` fails, and the next sync repairs it.
- **Repair.** A sync removes what it owns and no longer vendors before it writes, including a
  directory on disk where a vendored file now goes (empty or not) and a file where a vendored
  directory goes (a stray `instructions` file, say), so a path that turned from a file into a
  directory, or back, is replaced. It prunes the directories its removals leave empty. A file
  whose bytes are unchanged but whose mode changed is removed and written anew, so an
  incremental sync equals a fresh one. A link, a special file or a name with a control
  character where a sync writes or removes is refused before anything is written
  (`vendored_link`).
- **SHA-256** comes from the RustCrypto `sha2` crate, already in the tree through the kit.

Four choices set new surface; the owner settled them in formation request
req-g-11-9b22c144 (option a). The default commit is the mirror's
`origin/HEAD`, or `HEAD` of `--canon <dir>`, and a sync that must read a mirror with none is
refused (`canon_not_fetched`): a sync never fills a mirror or moves its refs; its provenance check may
add objects to one. A fetch's `git`, and the `git` of
a sync's provenance check (which may fetch advertised objects into the mirror or `--canon`
clone, never a ref), run in the operator's profile
with an allow-listed environment (`PATH`, `HOME`, `USER`, `LOGNAME`, the ssh agent and
`GIT_SSH*`, the askpass helpers, the proxies and the certificate variables), so credential
helpers apply; every other `git` call stays sealed. A sync removes only what it owns,
listing each removal: the directory of a standard no longer adopted, a file gone from an
adopted standard or from `instructions/`, and the layout vendored before format 1
(single-file standards, the root `task-*.md`). It keeps any other file, which `check.sh`
then fails as unlisted. `canon.lock` is the
TOML in format.md §7, with no date.

### 5.3 `check.sh`

Generated, POSIX `sh`, with no dependency on the tool, so an adopter's CI needs nothing
installed. Today's Makefile targets (`sh docs/standards/check.sh`) keep working unchanged.

1. **Integrity:** every file matches `SHA256SUMS`, no file is unlisted, and the instruction
   file holds the generated managed block matching the digest embedded in `check.sh`, and
   `canon.lock` matches the lock digest embedded in `check.sh` (`# canon-lock-sha256:`), so
   a lock edited after the sync fails offline. This stage needs no network and runs no git; a
   commit's provenance is settled when `sync` writes the lock (section 5.2).
2. **Portable checks:** each adopted standard's `checks/*.sh`, run from the repository root
   after integrity holds. The scripts keep their own dependencies: one may call `git` or
   reach a network, which `check.sh` neither provides nor blocks.

`.DS_Store`, which macOS writes and a sync's tree read skips, is never reported as unlisted.

It exits 0 (intact and clean), 1 (tampered or findings) or 2 (cannot run). `canon check` runs
the same script and adds the pin's distance from the canon when the canon is reachable.

As built, settled by formation-0-capt:

- **Running the script.** The core's `script/` module runs `sh <path>/check.sh` from the
  adopter's root under the kit's supervisor (`cw-supervise`): its own process group, swept
  when it ends, a 600-second deadline, stdout and stderr merged and capped at 1 MiB. It is
  the one module of the core that runs a child other than `git`.
- **The environment.** The script gets only `PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR`
  from the captured environment (STD-05). `TERM` is left out: the output is captured, never a
  terminal, and terminal variables belong to the output layer.
- **Distance never fetches.** The pins in `canon.lock` are measured against the mirror's
  `origin/HEAD`, `HEAD` of `--canon <dir>`, or `--to <rev>` in either, read from git objects.
  With no mirror the distance is left out with a notice to run `canon fetch`; with `--to` and
  no mirror the check is refused (`canon_not_fetched`). Distance is reported even when the
  script fails.
- **Lock, pin recheck and stamp around the script.** After optional canon measurement,
  `check` takes the adopter repository's lock, shared with other checks and excluding `sync`
  and `adopt`, rechecks the pins and stamps the vendor generation as `sync` does (section
  5.2), and releases the lock; the script runs without it (STD-03 R1). If a writer already
  holds the lock, or the pins in `canon.lock` changed during measurement, `check` refuses
  before launching the script. After the script it takes the shared lock again and stamps
  again: if a writer holds the lock then, or anything the stamp covers was written, created
  or removed while the script ran, the run is refused and its result withheld. Each refusal
  is retryable `concurrent_edit` (exit 1) and prints no script payload. Wait for the writer
  to finish, review any intervening changes, then run `canon check` again. A sync that
  writes nothing during the script leaves the stamp, and the result, standing.

The owner settled the exit codes and the JSON shape in formation request req-g-11-6f1000e1,
and the `ahead` distance in req-g-11-107312d8 (option a: reported, never refused). Exit 1 is
`check_failed`, and anything else that is not 0 (an exit of 2 or more, a signal, the deadline,
or no `check.sh`) is `check_cannot_run`, exit 2. When the script runs, each is raised after
the payload is printed; refusals before it runs (no `check.sh`, a declaration lint rejects,
an explicit canon selection cannot be read, or `concurrent_edit`, before or after the
script) print none. A missing
`check.sh` exits 2, as does an explicit `--to` whose canon URL uses an unsupported
mirror transport (`canon_url_unsupported`), or an explicit `--to` or `--canon` with an
invalid canon URL (`canon_url_invalid`: a usage error, `Kind::Usage`). An unsupported
mirror transport matters when `check` must look up a mirror: for
`ftp://example.invalid/example`, `--to HEAD` alone exits 2 with
`canon_url_unsupported`, while `--canon <readable clone> --to HEAD` reads the clone
and runs the script. With `--canon`, the declared URL is still validated before the
clone is read, so an invalid URL refuses (exit 2, no payload) even when the clone is
readable. The
other refusals exit 1, the code findings use. Without `--to` or `--canon`, an unreadable
canon only produces a notice; check continues toward the script
unless the later lock, pin or stamp recheck refuses with `concurrent_edit`. The payload is
`{root, path, exit, lines,
canon, standards}`: `exit` is `null` when the script did not exit on its own, `canon` is
`{url, commit}` or `null`, and each standard is `{id, pinned, current, distance}`, with
`distance` one of `current`, `behind`, `editorial` (same version, other tree hash), `ahead`
(the canon commit has an earlier version, as a `--to` into the canon's history gives),
`missing` (no such standard) or `unreadable` (a version this tool cannot read). A pin that is not `current` is also a warning, and none of them fails the check.

## 6. Applying

### 6.1 Finding the rules for a change

The managed block stays as the backstop: one line per adopted standard.

`canon resolve --paths <files> [--tags <tags>] [--text <words>]` answers which adopted
standards bind a change, with each standard's rule index (number, cluster, first sentence,
check kind). It is a pure read of the vendored copy and the declaration. A citation in
`--text` (`STD-nn §Rn`) is returned as cited; a retired rule returns its `merged_into`; a rule
the pin lacks or a standard not adopted returns an error entry, as today.

**A change from the plugin.** `standards.resolve` reads `binds` from the canon at its current
ref, not from the pin. Here `binds` come from the vendored copy, plus the adopter's own
additions. Reason: principle 6. An adopter with no canon checkout must resolve the same way as
one beside the canon, and the README already says only the vendored versions bind a
repository. The cost is that a change to `binds`, which is editorial, reaches an adopter at
its next sync and not at once. To make that visible, `canon status` compares each standard's
tree hash as well as its version and reports `behind: editorial`.

**As built.** The owner accepted the six choices below as proposed, in formation request
req-g-11-866f5595 (option a), then confirmed two later additions: an index rule is
`{id, text, check}`, and each error entry carries its own code. `--paths` takes a bare path, read as a file, and also the plugin's `file:`,
`dir:` and `symbol:` selectors, so a task's `context_files` pass through unchanged.
`--paths` and `--tags` repeat or take a comma list. A bare path ending in `/` is a directory, an
absolute path beneath the root is read relative to it, and a path outside the root, one
holding `..`, or an empty `file:` or `dir:` is a `path_invalid` error entry. The plugin's bound stays: over 60 live
rules across the binding standards, each index is its cluster headings with counts and
ranges, and `--standard <id>` answers for one standard with its whole index. An index lists
live rules only, each with `check` from the vendored `rules.toml` (`null` when the copy has
none). A cited retired rule is still a citation, carrying `retired`, `retired_in` and
`merged_into`, with the chain followed to a live rule. A declared standard with no vendored
copy, two vendored copies, or a vendored version that is not a canonical positive `u32`
decimal (ASCII digits from `1` through `4294967295`, with no sign or leading zero; missing,
zero, non-digits and out-of-range values are rejected), a `binds` the format rejects or a
`rules.toml` that does not parse are error entries (`standard_not_vendored`,
`standard_ambiguous`, `standard_invalid`, `binds_invalid`, `rules_invalid`); the rest is
answered. A rejected vendored version produces `standard_invalid` for that standard while
results for the other standards are still returned. Retired state is
read from `rules.toml` when it has the rule. `--standard` reads its id as a citation's, and
one not adopted or not an id is an error entry. A cited rule number too large to be a rule is
`rule_not_defined`. A malformed range (`R14 to R11`) names no rule and is `citation_range_invalid`, with no `rule`. The plugin's `workspace` input is gone: the adopter
is `--dir`. The surface is in [reference/resolve.md](../../reference/resolve.md).

### 6.2 Deviations

A deviation stays a decision in the adopter's own design docs. `[[adopt.deviation]]` is its
index entry: the rule at the version it was decided against, and a pointer to the decision.
The reason stays in the decision, so it is stated once.

The index exists for two readers. `canon sync` lists every deviation whose rule changed
between the old pin and the new one, so the sync PR re-reads it. The upkeep pass counts
deviations per rule across adopters: a rule many repositories deviate from is a rule to change.

### 6.3 Local gates

`[adopt.gates]` maps a `local` rule to the command or CI job that enforces it in this
repository. The tool does not run it; CI already does. The tool reads the map to report, for
each adopter, which rules a machine enforces there: the `portable` rules of its adopted
standards plus the `local` rules it has a gate for.

The declaration is trusted, not verified. It is in the repository, so a reviewer sees it.

## 7. Learning: the inbox

Today a gap is an Orbit friction with a title convention, a miss is a friction plus a note on
a task, and a correction is a scribe entry that becomes two Orbit tasks. Each works, and none
exists without Orbit or scribe. The inbox is the one record of all three.

| Kind | Filed when | By |
|---|---|---|
| `gap` | No rule covers a case, or a rule proved wrong, ambiguous or impractical in a real change | An agent or the owner |
| `miss` | A rule was violated and the change had not been pointed at it | A reviewer |
| `correction` | The owner said something that amounts to a rule or a change to one | The agent in the session, with the owner's words and where they were said |

An item holds the canon it is for, the kind, the rule (`STD-nn@version §Rn`, `STD-nn@version
new` for a rule the standard lacks, or `new`), where it surfaced (the repository and a task,
PR or `file:line`), the text, for a correction the quote and its source, optionally a drafted
change (an `amend` input), and its state:

```
open ─► drafted ─► applied (STD-nn@version)
   └──────────────► rejected (reason) | covered (STD-nn §Rn already says it)
```

Commands: `canon gap` files an item (with `--miss` or `--correction` for the other kinds);
`canon inbox list` and `canon inbox show <id>` read; `canon inbox draft <id> --input
change.json` attaches a change, checked as `amend` checks it; `canon amend --item <id>` writes
the attached change and leaves the item drafted; `canon inbox resolve <id>` records the
outcome (`--applied STD-nn@version`, which needs a draft, `--rejected <reason>` or `--covered
'STD-nn §Rn'`), after which the item never changes. Each item is for one canon, named by the
directory's `canon.toml` or lock, or by `--canon`, and `status` counts only that canon's.
Filing a gap never licenses working around a rule: until the item is resolved the adopter
follows the rule or records a deviation, as the README says today.

**A correction's quote stays with its inbox item.** In the built-in inbox backend, the quote
and its source are stored with the item in the local SQLite database. A configured command
backend receives item data including the quote and source on `add`, `draft` and `resolve`
(`add` leaves id assignment to the backend); this also applies when a correction imported
from scribe (12.2) is filed. The quote guard is separate from storage: `inbox draft` and
`amend --item` refuse a draft if any of its strings or keys contain the item's quote,
ignoring case and runs of whitespace
(`item_quote_in_draft`), because the draft can be written into a canon file (`why.md`, the
changelog, refs or `rules.toml`). The draft restates the rule in the canon's own words. An
imported correction quotes the verbatim words the entry holds: scribe's `quote` when it is
set, else an owner's entry's content, never the `#scribe` line. Its text is that entry's
content. A draft is refused when, ignoring case and runs of whitespace, it contains the
item's quote (`item_quote_in_draft`): for an owner's entry whose content is also its quote,
a draft copying the text holds the quote and is refused, while for an entry where scribe
keeps a quoted turn apart from its statement, the text is the statement, and a draft copying
it is refused only when the statement holds the separate quote after the same folding. A
statement that excludes the normalized quote is allowed, and one that contains it is refused
even though the quote has its own field. A draft copying the quote is refused in either case.

**Where items live.** By default in the tool's own store in its data directory (`--root`,
else `$CANON_ROOT`, else `~/.canon`), one SQLite file with owner-only access. A row the
store's checks refuse is isolated as a bad row: listed, counted, and refused by every command
that names it, while the other items work. A deployment can instead name a command
as the inbox backend, in `[inbox]` of the data directory's `config.toml`. The command speaks
a small JSON protocol (`add`, `list`, `show`, `draft`, `resolve`; docs/reference.md), and the
Orbit adapter ships one that keeps items as frictions and tasks. canon keeps every rule,
the quote guard included, and the command only stores; a write (`draft` or `resolve`) names
the state and update time canon read, so a command shared by hosts refuses one another host
overtook. The
command assigns ids: a decimal, as the built-in store issues, or its own token of 1 to 64
letters, digits and `.`, `_`, `:` or `-` that does not start with `-`. The command runs with a fixed argv, no shell, a deadline and only the variables
the deployment allows. There is one backend per deployment, so an item is never recorded
twice: with a command named, the store is not read for items, and unresolved items left in it
are reported, not moved. The built-in store is local
to a host; a fleet across hosts uses the Orbit backend.

## 8. Upkeep: keeping the canon small

No rule has been retired in 69 version bumps. The amend path makes adding one call; nothing
makes removing a habit. Two mechanisms do.

### 8.1 The budget

`[canon.budget]` gives a standard a line: a number of live rules. Passing it is a warning in
`amend` output and in `lint`, never a refusal (section 4). The migration sets each
standard's line to its live rule count on that day, as the owner chose. After that the owner
raises a line or asks for a merge.

### 8.2 The upkeep pass

`canon status` says a pass is **due** when the number of normative changes since the last
pass reaches `[canon.upkeep] every`. The trigger counts changes, not days: November had 57
bumps and October had 3, so a calendar would fit neither. The number is the owner's; the 20 in
section 3.1 is an example, not a recommendation.

`canon upkeep` computes candidates. It starts no model and decides nothing.

| Candidate | Rule of selection | Likely outcome |
|---|---|---|
| Unused | `review` rules with no signal since the last pass | Retire, or gate |
| Unproven | `seeded` or `unrecorded` rules with no signal ever | Retire, or record the origin |
| Contested | Rules with deviations in two or more adopters, or two or more open gaps | Change |
| Overlapping | Pairs of live rules in the canon whose wording overlaps past a threshold, or that are cited together most of the time | Merge |
| Missed | `review` rules with misses | Give it a gate |

A **signal** is evidence a rule was used: a citation `STD-nn §Rn` in an adopter's tree or in
its commit messages, an inbox item naming the rule, a deviation, or a citation the adapter
reports from tasks. A `portable` or `local` rule is used by its gate and is never an unused
candidate.

The owner and an agent go through the candidates in a session. Every outcome is an ordinary
`amend` (`retire`, `merge`, `change`). For a candidate the owner keeps, `canon upkeep keep
STD-nn §Rn --reason <why>` writes `kept` on the rule in `rules.toml`, and the next passes skip
it until a new signal against it arrives. That is what stops the same rule from being argued
at every pass. `canon upkeep close` appends one line to `UPKEEP.md` in the canon's `path`
directory: the date, the change count, and how many rules were retired, merged, gated and
kept.

The overlap threshold is set by the build task from a run over the constellation canon, and
the task reports the pairs it finds. The measure is lexical. Whether two rules are one
principle is the owner's judgement.

**As built.** The owner settled the surface and eight choices in formation request
req-g-11-22daf5e7 (option a). The build waited for the inbox (section 7), so no pass
shipped without it. A pass reads the canon's items through the inbox app's list read, every
state included. The inbox is therefore always present: a store with no items reads as
empty, and one that cannot be read fails the pass with the inbox's code, as `inbox list`
does. An item naming no rule (`new`, or a new rule in a standard) is not a signal.

- **Surface.**
  - `canon upkeep [DIR] [--rev] [--clones]` reads the canon from git objects at `--rev`, as
    `status` does. It is not audited. It is the read-only MCP tool `upkeep`.
  - `canon upkeep keep <STD-nn §Rn> [DIR] --reason` and `canon upkeep close [DIR]` write
    the working tree under `amend`'s lock and are audited. They are the mutating MCP tools
    `upkeep_keep` and `upkeep_close`, and these write only the working tree, as `amend` does
    (formation request req-g-11-f6b2b8826, option a).
  - A kind is computed only when every source it reads is present at run time. Otherwise it
    is `not computed`, with the absent sources listed, never empty. An adopter that cannot be
    read is listed and does not stop the pass.
- **Signals and "since the last pass".**
  - A citation in an adopter's tree at its ref counts whenever present. The tree excludes
    the vendored copy.
  - A citation in a commit message counts when its committer date is after the date of the
    `since` commit, the one `status` names. An inbox item counts when it was filed after
    that date.
  - A deviation counts while it is declared.
  - Unproven reads the whole history.
- **`kept`.** A rule is skipped while every signal naming it is older than `kept.date`. A
  tree citation is dated by its file's last change, and a deviation by the first adopter
  commit whose `canon.toml` holds it.
- **Thresholds.**
  - Contested: deviations in two or more adopters at any version, or two or more gaps that
    are `open` or `drafted`.
  - Missed: one or more misses since the last pass, in any state but `rejected`.
  - Co-cited: in at least half the commit messages that cite either rule, with at least
    three such commits.
  - Wording: the Jaccard measure over each bullet's words, lower-cased, without code spans,
    citations, words of two letters or fewer, the requirement keywords and the commonest
    function words. A pair overlaps at 0.25 or more with at least three shared words.
    - The run over the constellation canon read 340 live rules. Pairs had a median of 0,
      p99 of 0.078 and p99.9 of 0.134.
    - At 0.25 it found 8 pairs. Seven read as one principle stated twice, and STD-12 R13 and
      R16 share only the wording of a check script.
    - Without the three-word floor, a pair of two-word rules passed on noise.
- **`UPKEEP.md`.** Each line is `- <date> · <n> changes · retired <n> · merged <n> · gated
  <n> · kept <n>`, under a `# Upkeep passes` heading.
  - `close` counts `rules.toml` at the `since` commit against the working tree, so the line
    can be committed with the pass's amends. Closing again before that commit replaces the
    uncommitted line, so a pass gets one line. Any other uncommitted change to `UPKEEP.md` is
    refused (`upkeep_uncommitted`).
  - It counts `kept` when a rule's `kept` value changed since the last pass, so it needs no
    commit date. This refines the proposal's comparison of dates, and was accepted after the
    settlement.
  - A shallow clone is refused.

## 9. Foresight questions

Learning from incidents is right for failures a project can afford. It is wrong for a leaked
credential, a deleted store or a message sent to the wrong people. For those the tool ships
**questions**, grouped by topic:

- secrets and credentials;
- destructive and irreversible operations;
- data loss and durability;
- publishing and sending;
- spending;
- what an agent may install or run;
- many agents on one checkout or one store;
- people named in public text.

A question asks what the canon's owner has decided, for example "What stops an agent from
printing or committing a credential it can read?" or "Which operations cannot be undone, and
who confirms each one?". It never says what the answer should be.

Each canon answers each question once, in `foresight.toml` at its root:

| Answer | Meaning |
|---|---|
| `rule = "STD-05 §R3"` | A rule covers it. A rule written for the question has origin `foresight` and a reason that says why the failure cannot be afforded here |
| `not_applicable = "<why>"` | The project cannot fail this way |
| `accepted = "<why>"` | The owner knows and takes the risk |
| No entry | Unanswered, and `canon health` says so |

`canon foresight` lists the questions and the answers. A question never becomes a rule by
itself, and the tool offers no rule text. This is how the design keeps to the owner's position
on borrowed rules: what moves between owners is the question.

The question lists ship with the tool and carry stable ids (`Q-secrets-1`). A release that
adds questions shows them as unanswered in every canon, which is the intended effect. The
first lists are written by a build task from the incidents behind the constellation canon's
security, concurrency and public-text rules, as questions.

The first lists hold 33 questions under eight topic ids: `secrets`, `destructive`,
`durability`, `publishing`, `spending`, `installing`, `concurrency` and `people`. Two pairs
of the first draft asked one thing twice and were merged before release. The environment and
secrets a started process sees are asked once, as `Q-secrets-3`. What serializes concurrent
writers, what refuses the second and what happens to a dead holder's lock are asked once, as
`Q-durability-2`. Ids are never reused, so the merged ids (`Q-installing-4` and
`Q-concurrency-2`) stay in the shipped file with `merged_into`, leaving gaps. They are not
listed, and an answer to one draws a warning that names the question to answer instead.
`foresight.toml` sits in the canon's root, the directory `[canon] path` names, and its shape
and lint codes are in [format.md §6.1](../../format.md#61-foresighttoml). A rule answer cites
a rule bare (`STD-nn §Rn`, no version) and names each rule once. `canon lint` fails a malformed
file (`foresight_invalid`) and a rule answer naming a rule the canon lacks
(`foresight_rule_unknown`) or has retired (`foresight_rule_retired`): for a merged rule the
message names the live rule its `merged_into` chain ends at, and for a retired standard the
standard its rules went to. `canon foresight` fails as `foresight_invalid` on a malformed file,
`canon_not_found` when `canon.toml` is missing or declares no `[canon]`, `layout_missing` when
`path` names no directory, and with the declaration's own lint code when `canon.toml` is not
UTF-8 or does not parse.

## 10. Status and health

`canon status` answers "is anything out of step right now?":

- the canon: its commit, the lint result, each standard's version;
- each adopter in `[[canon.adopter]]` with a local clone at `<clones>/<name>`, the directory
  `--clones` names, read at `origin/<branch>` (`origin/HEAD` when it names no branch): its
  pins, how far each is from the canon (`current`, `behind` by version, `editorial`, `ahead`,
  `missing` or `unreadable`, the one measure `check` shares), the integrity of its vendored
  copy read from git objects, and whether its instruction file holds the block; an adopter with
  no `--clones`, no clone, no commit at the ref, no `canon.toml` that parses to an `[adopt]`
  there, or that cannot be read is `unread`, with that reason, and never fails the command.
  Where the clones are is a flag, not a `canon.toml` key: a path in the file would break when
  the canon moves and would put one machine's layout in a public file;
  `status` fetches nothing and asks no URL: each adopter states the `ref` it compared and
  `fetched`, when the
  clone last set that ref by a fetch or clone (the ref's newest reflog entry; `null` when
  unknown), so a reading is as of that time (decision: "Status reads each clone as of its last
  fetch and says when that was");
- the inbox: the canon's unresolved (open and drafted) items by kind, the oldest, and the
  store's bad rows; a store that cannot be read is reported by its code and never fails the
  command;
- whether an upkeep pass is due: the normative changes since the last pass are the standards'
  version bumps since the last commit that changed `UPKEEP.md`, a standard added since
  counting its whole version; in a shallow clone, whose history stops at the graft, the count
  is unknown.

`canon health` answers "is the canon governing?", and replaces the measurement log that
`program.md` asks someone to fill by hand:

| Reading | From |
|---|---|
| Live and retired rules per standard, against the budget | `rules.toml`, `canon.toml` |
| Check coverage: `portable`, `local`, partial and `review`, per standard and per adopter | `rules.toml`, each adopter's `[adopt.gates]` |
| Origin mix | `rules.toml` |
| How often someone still had to ask: corrections filed per week, per adopter | The inbox |
| Misses and gaps by rule; time from filing to the version that answered | The inbox |
| Rules added, changed, merged and retired per month | `rules.toml` |
| Upkeep: changes since the last pass, and its result | `UPKEEP.md` |
| Foresight questions unanswered | `foresight.toml` |

Both commands read; neither files anything. Both take `--json`.

**As built.** The owner settled the surface and the choices below in formation request
req-g-11-8c0aa075 (option a), with formation-0-capt's change to the empty inbox accepted.
`docs/reference.md` gives the readings and their reasons.

- **Surface.** `canon health [DIR] [--rev] [--clones]` reads the canon from git objects at
  `--rev`, as `status` does, and the inbox through the inbox app's list read, every state
  included. It is not audited, creates no store, exits 0, and is the read-only MCP tool
  `health`. Its readings are `rules`, `coverage`, `origins`, `corrections`, `inbox_by_rule`,
  `rule_changes`, `upkeep` and `foresight`. Each is `{reading, available, reason,
  ...values}`; an unavailable one carries a stable reason and no values. Coverage per
  adopter and upkeep's last pass are parts of `coverage` and `upkeep`, each with its own
  availability and reason.
- **The inbox.** No inbox at all, meaning no `[inbox]` command and no store database, makes
  the inbox readings unavailable (`inbox_unused`). An inbox that exists but holds no item for
  this canon is a measured zero, not unavailable: the proposal's `inbox_unused` for an empty
  inbox was dropped in the settlement. An inbox that cannot be read makes only the inbox
  readings unavailable, with its code: health is a report of independent readings, unlike
  upkeep's pass.
- **Corrections per adopter.** By the item's `repo`, every state, rejected included: the
  reading counts how often someone had to ask. ISO weeks in UTC, the last 12 zero-filled, and
  the total.
- **Time to answer.** For `applied` items, the days from filing to the date of the version
  in the standard's `CHANGELOG.md`, the version's own date rather than when the item was
  resolved. A version with no date is `undated`, never 0, and one dated before filing is
  `early`; neither enters the median or the maximum per kind. Per kind, answered, undated
  and early add up to the applied items.
- **Coverage per adopter.** Needs `--clones`; portable rules count for every adopter, since
  the script ships with the canon; a gate naming no live rule is `stale`.
- **Rule changes from the history.** The history of each `rules.toml` is walked, both sides
  of every merge, and each distinct `(rule, changed.version)` counts once, so a rule changed
  twice counts twice. Renames are not followed. The history is not linted, so a date that is
  not a calendar `YYYY-MM-DD` counts as `undated`, in no month. Every valid date is counted,
  and every month with events is listed. Only the months from max(earliest event, current
  month − 119) through the current month are zero-filled, so the list stays bounded. A
  shallow clone makes the
  reading unavailable (`shallow_clone`), and so does a history git cannot read, with git's
  code.
- **Upkeep and foresight.** The last `UPKEEP.md` line is parsed, `no_pass` without the file.
  A missing `foresight.toml` is a runtime-missing source (`no_foresight`); with the file, a
  question with no entry counts as unanswered, as section 9 says.

## 11. The agent surface

- **The skill `canon`.** Its common path is applying a standard in an adopter: resolve, read
  the bound rules, cite, ship the gate, file a gap. References cover amending, adopting,
  triage of the inbox, the upkeep pass and answering foresight questions. It follows STD-11
  and is mirrored to each provider's plugin as scribe's is.
- **The managed block** in the instruction file (section 5.2).
- **Vendored instructions** (section 3.5), for a harness that injects files by task.
- **An MCP server** over the kit's surface: one tool per registered command that runs,
  `canon mcp`, `canon setup` and `canon completions` aside, each calling the same app and
  returning the payload `--json` prints, and failing with the command's code. `lint`,
  `status`, `health`, `upkeep`, `foresight`, `due`, `resolve`, `inbox list` and `inbox show`
  read; `init`, `upkeep keep`, `upkeep close`, `adopt`, `amend`, `fetch`, `sync`, `check`,
  `certify`, `baseline`, `gap`, `inbox draft`, `inbox import` and `inbox resolve` may write,
  `check` because it runs the vendored script. The tools are registered explicitly and checked
  against the command tree; docs/reference.md lists them, checked against `tools/list`, with
  the parameters a tool does not take
  ([4_decisions.md](4_decisions.md#the-mcp-surface)). `setup` and `completions` are the two
  documented exemptions and are not MCP tools. `setup` writes what an agent harness loads, and
  STD-05 keeps that choice away from an agent. `completions` prints a script for the owner's
  shell, which no MCP client runs.

The command line:

| Command | Does |
|---|---|
| `canon init` | Creates `canon.toml` with `[canon]` and the `_template/` |
| `canon lint` | Validates a canon's standards, an adopter's `[adopt]` declaration, or both; the declaration's codes are in section 5.1. It does not read the vendored copy, which `canon check` verifies (section 5.3) |
| `canon amend` | Writes one rule change into the canon's working tree. In a format 2 canon, an `editorial` change is also the [repair for a stale `INDEX.md`](../../reference/amend.md#repairing-a-stale-indexmd): it regenerates that standard's file and adds a changelog bullet, with no version bump |
| `canon adopt` | Edits the adopter's declared set: `<STD-nn>...`, `--remove`, `--canon-url <url>` to start `[adopt]`; `--list` prints what the canon offers (section 5.1) |
| `canon fetch` | Clones or updates the local mirror of the declared canon, or with no `[adopt]` table of the one at `--canon-url` (section 5.2) |
| `canon sync` | Vendors the declared set at one canon commit: `--to <rev>`, `--canon <dir>` (section 5.2) |
| `canon check` | Runs integrity and the portable checks, and each pin's distance from the canon: `--to <rev>`, `--canon <dir>` (section 5.3) |
| `canon resolve` | Says which rules bind a change |
| `canon gap`, `canon inbox` | File, list, draft, resolve and import inbox items |
| `canon upkeep` | Computes candidates, records `kept`, closes a pass |
| `canon foresight` | Lists questions and answers |
| `canon status`, `canon health` | Report |
| `canon setup` | Installs the skill the binary embeds for Claude Code, Codex or Antigravity, or removes it |
| `canon mcp` | Serves the MCP surface |

Output, refusals and exit codes follow STD-01 through the kit: a payload on stdout, `--json`,
a refusal as a JSON line with a stable `code`, and exits 0, 1 and 2.

**As built: the skill and the plugin.** The skill's source is `skills/canon/`. One `plugin/`
directory carries it for Claude Code, Codex and Antigravity, as formation's does, with a
byte-identical mirror in `plugin/skills/canon/`. Each provider's MCP entry runs `canon mcp`
from `PATH`, with no `--root`, so the server uses the same data directory as the command line.
The plugin ships no binary. Every manifest carries the workspace version, and `make
plugin-check` fails on a drifted mirror, version or MCP entry
([4_decisions.md](4_decisions.md#the-agent-plugin-and-its-setup)). canon has a setup
command modelled on formation's `init`: `canon setup` writes the embedded skill at user scope, keeps a
receipt in the store, preserves an edited file, and lists the MCP commands it never runs
itself; it is not an MCP tool ([4_decisions.md](4_decisions.md#the-mcp-surface)).

## 12. Adapters

### 12.1 Orbit

An Orbit plugin in the tool's repository. It keeps the Orbit-facing half of today's plugin and
calls `canon --json` for everything about standards.

| Today | Becomes | What the adapter adds |
|---|---|---|
| `standards.status`, `.resolve`, `.amend`, `.sync` | Calls to the core | The sandbox grants, and the task worktree for a sync |
| `standards.drift` and its routine | Adapter | One open sync task per workspace that is behind, filed only after `canon.sync`'s preflight reads the target commit from the declared source ([4_decisions.md](4_decisions.md#sandboxed-standards-work-reads-a-private-canon-only-through-the-adapter)) |
| `standards.bind` and the standards note | Adapter | The note on a task, the pilot's picks, the per-adopter report |
| `standards.misses` | Adapter | Reads review reports and files misses |
| `standards.gap` | The inbox backend command | Items kept as frictions, so they federate across hosts |
| `standards.intake` | Adapter | A correction becomes an amend task and a decision task; the owner's answer is the approval, or with `amend_approval = "text"` the amend task is held until the owner approves the exact text |

The adapter's tools are named `canon.*`. The umbrella plugin keeps the other intakes and is
renamed in the same reinstall.

### 12.2 Scribe

The [Scribe waiver](4_decisions.md#scribe-import-and-legacy-citations) covers both import transports.

`canon inbox import --from scribe` reads new scribe `standard` entries and files each as a
`correction`, with the verbatim words the entry holds as its quote (scribe's `quote` when it
keeps a quoted turn apart from its statement, else an owner's entry's content) and the entry
id as its source (`scribe:<id>`). An entry the owner can still cancel waits for its window to
pass. It notes the pickup on the entry under the author `canon`,
as the intake does today; an item that already holds an entry's source is not filed again,
so an import that stopped between filing and noting files nothing twice. An entry another
consumer has picked up is not new to it. With Orbit
present the adapter in 12.1 runs this on a routine; without Orbit it is run by hand or from a
timer. On a relay host the adapter passes `--scribe-source relay` and the spool root.
Canon imports from the relay's whole, fresh `standard` list, checks `outbox/` and `sent/`
for pickups the list does not show yet, and publishes notes atomically in `outbox/`.
The relay job that pulls lists and forwards pickups stays in the umbrella.

## 13. The tool's repository

- **A public repository** created from the Rust CLI template (`--kind cli`) and onboarded by
  the umbrella's repository-onboarding runbook (RB-20): crates `canon-store` (the inbox and host settings), `canon-core` (the format, lint,
  amend, vendoring, resolve, upkeep, health) and `canon` (the command line and MCP surfaces),
  on the kit crates the template pins.
- **Git through a subprocess.** The tool reads commits with `git show` and `git ls-tree`
  under the kit's process runner. It links no git library.
- **A repository's files through one core module.** `canon-core` reads and writes an
  adopter's or a canon's working tree through `worktree/` and reads commits through `git/`,
  beside `format/`. Every path is relative to a root the caller hands in, and a path that
  leaves it, crosses a link or names `.git` is refused. A write keeps the file's mode, and
  nothing is written until everything is validated in memory
  ([4_decisions.md](4_decisions.md#a-repositorys-files-are-read-and-written-in-the-core)).
- **The store** is the data directory, `--root`, else `$CANON_ROOT`, else `~/.canon`: the
  inbox database, the audit log and the canon mirrors. Nothing a canon or an adopter needs lives only there.
- **What ships beside the binary:** the format specification, `_template/`, the foresight
  question lists, a small example canon of two toy standards used by the tests and the
  documentation, the skill and the provider plugins, and the Orbit plugin.
- **Public wording.** The person who approves a rule is "the owner". No file names a person or
  quotes one, as STD-11 §R26 and STD-06 §R15 require.
- **It adopts standards like its siblings,** through itself.

The tool is a Rust port, not the extracted Python. The behaviours in section 15 are the
specification, and the existing Python tests' fixtures are the reference cases for parity.

## 14. Migration of the constellation setup

The order below is by dependency. Steps 1 to 7 need the tool; step 8 needs only the scrub.

1. **The canon gains `canon.toml` and `rules.toml`.** `canon migrate`, since removed (every known
   canon is migrated), filled what it could read:
   - state, number and cluster from the rule bullets;
   - the check kind from `checks.md`: a cell that is exactly `review-only`, or starts with it,
     becomes `review`; a cell that names a gate and also says review-only becomes `local` with
     `partial`; any other becomes `local`;
   - the origin from the reason entry: a scribe `standard` reference becomes `direction`, any
     other record becomes `incident`, none becomes `unrecorded`;
   - `added` and `changed` from changelog entries that name the rule, and `unknown` otherwise.

   The result is reviewed as one editorial change per standard, with no version bump. An
   `unrecorded` origin is a true statement about an old rule, not a task to chase.
2. **STD-11's lints leave the generator** and become scripts in STD-11's `checks/`; the rules
   they enforce become `portable`.
3. **The retired ids** (`STD-10`, `STD-13`) and the adopter list move into `canon.toml`.
   `repos.tsv` keeps its other uses.
4. **Each adopter gets `[adopt]`,** written from its current vendored set, and re-syncs once.
   The standard directories stay byte copies of the canon; the README, `check.sh`, the block
   markers and the new lock change. `orbit-decision-mail` (still vendored from polaris) and
   `orbit-office` (still on STD-11's old name) catch up in the same pass.
5. **The standards README, the runbooks RB-22 and RB-20, and the `constellation-standards` skill** are rewritten
   to route to `canon`. The README's sentence that a standard is exactly five files changes.
6. **The umbrella plugin** drops its standards tools once the adapter is installed and keeps
   the other intakes.
7. **`program.md`** keeps its baseline and stops asking for a hand-filled log.
8. **The canon moves** to its own public repository, without history, after the scrub of the
   eight files that name the owner.

## 15. Verification

The build tasks prove these with tests on fixtures, and the tasks' criteria point here.

- **Format.** The example canon and a copy of the constellation canon after `migrate` pass
  `lint`. Each lint code fires on a fixture made to break it. An unknown `format` is refused.
- **Amend.** Every op writes all files it must, in one call, and a refusal leaves the tree
  byte-identical. `add` without an origin or a check kind is refused. A second normative op
  before a commit joins the pending version. `merge` retires the absorbed rules with
  `merged_into`. Passing a budget line warns and still writes. Two concurrent amends cannot
  both win.
- **Sync.** Output is byte-identical across two runs. Vendored standard directories are byte
  copies of the canon commit. A standard dropped from the declaration is removed. Legacy block
  markers are replaced. A symlinked instruction file is followed and kept. A sync runs no
  script from the canon.
- **Check.** A changed, added or removed vendored file fails integrity. A portable check's
  findings fail `check.sh` with exit 1, and a script that cannot run gives 2. `check.sh` runs
  with only POSIX `sh` and a SHA-256 tool.
- **Resolve.** Tags match ignoring case; globs are anchored at the repository root; an
  adopter's globs add and never remove; a retired rule answers with `merged_into`; a rule the
  pin lacks is an error entry.
- **Inbox.** Each kind is filed, drafted and resolved to each end state. A command backend
  receives the same calls the store does. An item is never written to two backends.
- **Upkeep.** Each candidate kind is selected on a fixture built for it and not otherwise. A
  gated rule is never unused. A `kept` rule is skipped until a new signal names it. `close`
  appends one line.
- **Foresight.** An unanswered question is reported. Each answer kind is read. A `rule` answer
  naming a retired or unknown rule fails `lint`.
- **Status and health.** Each reading equals a count made by hand on the fixture.
- **Parity.** On the fixtures of today's Python tests for `amend`, `sync`, `status` and
  `resolve`, the tool gives the same result, except where this design names a change.

## 16. Limitations

- **One canon per adopter.** Two canons would make `STD-nn §Rn` ambiguous.
- **`STD` is fixed** as the id prefix in format 1.
- **Run alone, the tool cannot prove the owner approved a change.** It records the claim. The
  owner's commit, branch protection and the adapters carry the proof.
- **The built-in inbox is local to one host.**
- **An adopter's local gates are declared, not verified.**
- **Signals undercount.** A rule an agent read and followed without citing leaves no trace, so
  the unused list is a list of candidates, never a verdict.
- **The overlap measure is lexical.** It finds rules that sound alike, not rules that mean the
  same.
- **The migration cannot recover every rule's first version or origin.** Those read `unknown`
  and `unrecorded`.
- **A private canon stays unreadable to outsiders.** Vendored copies are whole, but their
  links into the canon's repository resolve only for people who can open it.
- **A foresight list is only as good as its questions,** and an answer of `accepted` or
  `not_applicable` is the owner's word.

## Task References

No task is filed yet. The design draws on the private tasks that designed the standards plugin,
added the vendored gate that STD-11's checks name, and approved standards on the task; none is
cited here.
