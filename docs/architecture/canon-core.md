---
type: architecture
summary: "The canon-core library as it is: the apps, their flows and rules, composition and the environment capture."
reader: "Someone adding or changing an app, format rule, git adapter, worktree operation or composition wiring in canon-core"
question: "What does canon-core own, where does each app and support module live, and how do apps compose with the kit and store?"
created_date: 2026-11-25
updated_date: 2026-12-24
---

# canon-core

The `canon-core` library holds all 17 domain apps, the pure canon format parser and linter, repository working-tree and git adapters, supervised subprocess runners, and runtime composition.

The [shared rules](../../ARCHITECTURE.md#module-rules) and [dependency table](../../ARCHITECTURE.md#crates) apply here, and the crate's module tree is [below](#canon-core-library). For design intent, see the [feature board](../design/FEATURES.md) or the scaffold [design](../design/_archived/scaffold/2_design.md).

## Contents

- [What it owns](#what-it-owns)
- [Main modules](#main-modules)
- [Dependencies](#dependencies)
- [Entry points](#entry-points)
- [`canon-core` (library)](#canon-core-library)

## What it owns

- **Apps:** One module per command subject (`app/<app>/`), each implementing `cw_app::App` with its `Command`, `Outcome`, typed `Error`, flows, and, where one has them, pure rules in `rule.rs`.
- **Composition:** The `Runtime` every command runs against — `State` (store, `PATH`, mirror directory with fetch variables, `check.sh` variables, and captured `Env`), the clock, and the audit log.
- **Canon format and lint:** Formats 1 and 2, plus foresight and adopter lint checks, as pure functions over an in-memory file `Tree`.
- **Repository access:** Working-tree reads and writes beneath a contained root (`worktree/`), and commit/history reads from git objects (`git/`).
- **Subprocess execution:** Supervised runs of an adopter's `check.sh` and configured JSON programs (`script/`).
- **Environment capture and re-exports:** The single read of process environment (`capture_env`), plus re-exports of store shapes, `cw-base` errors, and `cw-app` types so surfaces depend only on `canon-core`.

## Main modules

| Module | Role |
|---|---|
| [app/](../../crates/canon-core/src/app/) | One directory per domain app (17 apps, listed below) |
| [format/](../../crates/canon-core/src/format/) | Pure format 1 and 2 parsers (`canon.toml`, frontmatter, rule bullets, `rules.toml`, `date` leaf), one-line-per-block check, foresight questions and lint, `lint::canon` (stable codes), and `vendor` sync bytes |
| [worktree/](../../crates/canon-core/src/worktree/) | `Worktree`, the core's sole file-access module (STD-02 R47): reads, mode-keeping atomic writes, `tree`, `stamp`, and root locks; refuses escapes, links (but for `follow`), and `.git` |
| [git/](../../crates/canon-core/src/git/) | `Repository` over sealed `cw_git::Git` (commits, trees, blobs, index, blob ids, history walks) plus crate-private `mirror::Mirror` (operator-profile canon clones under the data dir) and `mirror::published` (operator-profile sync provenance check); outside the crate only `Repository::{new, commit, tree}` and `Error` are public |
| [script/](../../crates/canon-core/src/script/) | Crate-private `Script` (adopter `check.sh` with deadline, process group, capped output, `VARS`) and `Call` (no-shell programs answering JSON on stdout: inbox backends, which take JSON on stdin, and scribe, which takes arguments; redacts stderr diagnostics and, for commands that write, saves those it shortens); public are `DEADLINE`, `Ended`, and `Error`, `CallError` and `Why`, which the public app errors carry |
| [redact.rs](../../crates/canon-core/src/redact.rs) | Pure single redactor (`Redactor`, `SECRET_VARS`) shared by inbox persistence and subprocess diagnostics |
| [composition.rs](../../crates/canon-core/src/composition.rs) | `start`, `Runtime`, `State`, and data-directory resolution (`--root` > `CANON_ROOT` > `$HOME/.canon`) |
| [environment.rs](../../crates/canon-core/src/environment.rs) | `capture_env`, the single process-environment snapshot |

### Apps in `app/`

Each app declares the sibling apps it may import directly. The declared graph is acyclic, reaching a sibling transitively grants no edge, and `scripts/check-dependency-direction.sh` rejects any undeclared import, alias, qualified path or re-export (STD-02 R61).

| App | Audited | Allowed sibling imports | What it does |
|---|---|---|---|
| `adopt` | mutating | `fetch`, `sync` | Edits declared standards in `canon.toml` under an exclusive advisory lock on the repository directory, after looking added ids up in the canon without it; lists what the canon offers. Reads the mirror through `sync`'s `locate` and `head`, and to add ids fills a missing one through `fetch`'s `fill`; a listing only reads, and a removal reads no canon |
| `amend` | yes | none | Writes one linted change to a canon's working tree under a data-dir lock; pure `text/` writers edit prose |
| `baseline` | yes | `check`, `fetch` | Runs the scripts through `check`'s scan, then lowers each `canon.baseline` entry to the current count, removes one at zero, and, for a rule `--admit` names that has a deviation, records its current counts; the file is stamped and read without a lock and written whole under the worktree lock only while unchanged |
| `certify` | yes | `fetch`, `resolve` | Writes certification ledger rows using `resolve`'s `RuleSets`, checking every file before writing whole; reads and `git` run unlocked after the paths they read are stamped, and the worktree lock (the one `sync` takes) is held only to compare the stamps and write |
| `check` | no | `fetch`, `lint`, `resolve`, `sync` | Runs `check.sh` unlocked between two shared-lock generation stamps (refusing if stamps differ), reports adopter declaration problems via `lint::adopter_problems`, and measures pin distance; with `--base`, refuses a `canon.baseline` entry new or higher than there while its standard's pinned tree is unchanged; with `--by-rule`, counts findings, files and baseline totals per rule, stamping `canon.baseline` before the scripts and refusing `concurrent_edit` when it differs from that stamp after a scan that ran to a count (a baseline the checker cannot read or parse is `check_cannot_run` first; a file absent at both points is not seen) |
| `due` | no | `resolve` | Reads ledgers against git's index, working-tree blob ids, and history without a lock; picks due batches coldest first by directory |
| `fetch` | yes | none | Clones or updates the mirror of the declared canon, or of one at a given URL when none is declared, and owns the declaration reader shared with `sync` and `adopt`, and the fill `adopt` runs when there is no mirror |
| `foresight` | no | none | Lists each shipped foresight question paired with the canon's answer from foresight.toml |
| `health` | no | `inbox`, `status` | Computes design §10 readings at one commit from `rules.toml` history, adopter `[adopt.gates]`, and inbox items; missing sources report unavailable |
| `inbox` | mutating | `amend` | Files, lists, shows, drafts, resolves, imports scribe `standard` entries as corrections, and runs `amend --item` via store or command backend |
| `init` | yes | none | Initializes a new canon with `canon.toml` and the shipped standard template |
| `lint` | no | none | Reads a canon from its working tree or a git commit and lints it; owns the missing-directory check shared with `status` and the adopter-record check shared with `check` |
| `resolve` | no | `fetch` | Resolves which adopted standards bind a change from declaration and vendored copy; pure `rule.rs` reads path selectors and matches bind globs |
| `setup` | yes | none | Installs embedded `plugin/` skill files into agent harness user-scope directories, records receipts in the store's `setup` table, or removes them |
| `status` | no | `inbox`, `lint`, `sync` | Reads a canon at one commit and adopters at their refs for pin distance, integrity, block, upkeep, and unresolved inbox items |
| `sync` | yes, except a preview | `fetch` | Computes vendored files unlocked, then writes under an exclusive repo lock (shared across data dirs) while generation stamp holds; a preview compares the stamp under a shared lock and writes nothing |
| `upkeep` | `keep`, `close` | `amend`, `inbox`, `status` | Computes upkeep candidates from canon commit, `inbox::list`, and, when clones are given, adopters; writes `kept` and closing UPKEEP.md lines via `amend`'s lock and guarded write |

### Subdomains in `format/`

`format/` keeps three multi-file subdomains beside its single-file format parsers. None of the single-file parsers imports a subdomain, and between the subdomains the allowed direct sibling imports are acyclic and enforced by `scripts/check-dependency-direction.sh` (STD-02 R61):

| Subdomain | Allowed sibling subdomains | Role |
|---|---|---|
| `foresight` | `lint` | Parses foresight.toml, ships the foresight questions, and lints rule citations |
| `lint` | none | Lints format 1 and 2 canons and adopter records with stable problem codes |
| `vendor` | `lint` | Renders vendored copies, README.md, canon.lock, check.sh, SHA256SUMS, managed blocks, and integrity and distance reports |

Additional per-app details:

- **`amend` operations:** Supports `create`, `add`, `change`, `retire`, `merge`, and `editorial`, plus format 2 operations `convert`, `place`, `transfer`, `split`, `subgroup`, `status`, `principle`, `retire-standard`, and the single `renumber`.
- **`check` and `sync` concurrency:** `check` never holds its shared advisory lock while `check.sh` runs. It holds it once before, to read the pins, check that a format 2 `check.sh` is current, compare `--base` and take the generation stamp, and once after, to take the second stamp. Checks therefore overlap, and a `sync` that writes between the stamps is detected and refused. `sync` owns the canon-commit reader and generation stamp shared with `check`.
- **`inbox` backends and isolation:** Uses either `canon-store` or the command named by `<root>/config.toml`, never both; bad rows are isolated and refused by id. `inbox` exports `unresolved()` for `status`, `list()` for `upkeep` and `health`, and `unused()` for `health`.
- **`certify` and `due`:** Both resolve each file's rule set through `resolve`'s `RuleSets`. `due` writes nothing, counts rows that still hold, and groups the coldest-first due batch by directory.
- **Format leaf (`date`):** `format/date.rs` holds the `YYYY-MM-DD` date parser shared as a leaf by the other `format/` modules.

## Dependencies

`canon-core` depends on `canon-store` and the kit's `cw-base` (shared error type), `cw-app` (chokepoint, environment, audit log), `cw-git` (running `git`), and `cw-supervise` (running `check.sh` and configured JSON programs).

It also uses `serde`, `serde_json`, and `toml` for formats and JSON changes, `sha2` for `SHA256SUMS`, `thiserror`, `time`, and `tracing`. It parses no CLI arguments and touches no terminal; see [ARCHITECTURE.md](../../ARCHITECTURE.md#crates) for the full table.

## Entry points

| Entry point | Purpose |
|---|---|
| `capture_env()` | Captures the process environment once, called by `main` |
| `start(env, root)` | Builds the `Runtime` for a surface from captured `Env` and optional `--root` |
| `app::<app>::exec(runtime, origin, command)` | Single entry point per app, forwarding to `cw_app::exec` |
| `format::lint::canon(config, tree)` | Lints a format 1 or 2 canon in memory, returning stable problem codes |
| `format::lint::view(canon, tree)` | Builds the format 2 canon view checked against an adopter's record |
| `format::lint::adopter` | Runs format 2 checks over an adopter's declaration, profile, baseline, ledgers, and citations |
| `format::foresight::lint(text, canon, tree)` | Lints foresight.toml answers against a canon's rules |
| `format::foresight::citing(text, canon, tree, standard)` | Reports citation errors in foresight.toml answers for one standard's rules; `amend` runs the same scan through the crate-private `citation_problems` and keeps only what its change adds |
| `format::foresight::question::questions()` | Returns the shipped foresight questions in order |
| `worktree::Worktree::new(root)` | Opens a contained working-tree handle for a resolved root |
| `git::Repository::new(root, path)` | Opens a sealed git-object reader for a resolved root and search path |

## `canon-core` (library)

```
lib.rs               Exports the apps, runtime, environment and contracts; imports app, composition and environment.
app/                 Defines one app per subject; imports composition, format, git, redact, script and worktree.
  adopt/
    mod.rs           Command, Outcome, Error, exec, as for init; AdoptApp: cw_app::App (audited)
    canon.rs         the canon both flows read, without the worktree lock: its mirror's default commit, and for ids to add the first fetch when there is no mirror
    declare.rs       one flow: ids to add looked up in the canon, then under the worktree lock canon.toml read, [adopt] standards changed in memory, written whole
    list.rs          one flow: the declared canon, or the one at a given URL, and the standards it offers
    rule.rs          pure: refuses an id the canon lacks or retired, and lists the ones it offers
  baseline/
    mod.rs           Command, Outcome, Refusal, Error, exec, as for init; BaselineApp (audited)
    write.rs         one flow: --admit and its deviation checked, the declaration, baseline and vendored copy stamped and read, the scripts run through check's scan without a lock, then under the worktree lock the stamps compared and the file written whole, or removed when empty
    rule.rs          pure: the admitted rule, whether a deviation allows it, the counts by rule and path, the rewrite that only lowers but for the admitted rule
  check/
    mod.rs           Command, Outcome, Error, exec, as for init; CheckApp (nothing audited); the bound on listed findings; scan (shared with baseline)
    base.rs          with --base: the baseline and the lock's pinned trees at the base commit, read from git objects, then compared with the working tree's under the shared lock
    report.rs        with --by-rule: check.sh run via execute, its finding lines (scan, shared with baseline), the baseline stamped and read before it and refused as concurrent_edit if it differs from the stamp after a scan that ran to a count, then the counts
    rule.rs          pure: the ratchet for --base, and for --by-rule the finding line's grammar, the counts per rule with the baseline's total, and the bounded list
    run.rs           two flows: check (declaration, each pin measured against the canon when reachable, then the shared repository lock with the pins re-read (refused as concurrent_edit if changed) and the generation stamped, then check.sh unlocked and the declaration's problems read, then the stamp again under the lock (refused as concurrent_edit if changed)); execute, the run without the measuring or --base, for --by-rule and baseline
  fetch/
    mod.rs           Command, Outcome, Error, exec, as for init; FetchApp (audited); the declaration's reading
    update.rs        one flow: the declared URL or the given one, then its mirror cloned or updated (fill, shared with adopt)
  init/
    mod.rs           Command, Outcome, Error, exec (forwards to cw_app::exec); InitApp: cw_app::App (audited)
    create.rs        one flow: canon.toml's text built and parsed in memory, then the template staged and renamed into place and canon.toml written
    template/        the five files a new standard starts from, shipped in the binary
  lint/
    mod.rs           Command, Outcome, Error, exec, as for init; LintApp: cw_app::App (nothing audited)
    canon.rs         one flow: a canon's canon.toml, standards and foresight.toml, and a format 2 [adopt] record beside them, from its working tree or a commit, linted
  amend/
    mod.rs           Command, Outcome, Error, exec, as for init; AmendApp: cw_app::App (audited)
    change.rs        the change: its JSON, the fields each op needs, the facts a new rule enters with
    canon.rs         the canon being amended: its lock, config, HEAD, trees, and the guarded write of a list of files or steps, rolled back when one fails (the error names what may differ if the restore fails too)
    edit.rs          one flow: add, change, retire, merge or editorial on one standard, in the part that holds the rule, linted, then written
    shape.rs         pure: the fields each format 2 op needs and takes
    draft.rs         Draft and Book: a format 2 canon's working tree edited in memory, versioned, linted, then written through canon.rs's guarded write
    convert.rs       one flow: a format 1 standard made a format 2 one, split along its own Applies to
    relocation.rs    three flows: place, transfer and split, a rule moved between parts, clusters or standards
    subgroup.rs      two flows: a subgroup created or moved along its lifecycle, and a standard's status moved forward
    own.rs           one flow: a standard's own principle added, changed or retired
    principle.rs     one flow: a canon principle added, reworded, moved or retired
    retire.rs        one flow: a standard retired, its rules map checked whole, its last text moved to retired/
    renumber.rs      one flow: the canon's one renumbering, refused while a readable adopter cites a reissued number unversioned
    create.rs        one flow: a new standard from _template/, linted, staged, then renamed into place
    seed.rs          one flow: create with from, a standard copied from another canon's git objects, every rule seeded
    text/            pure writers of a standard's prose: standard, subgroup, why.md, checks.md, exemplars, changelog, template
  inbox/
    mod.rs           Command, Outcome, Error, exec, as for init; InboxApp (gap, draft, resolve, import and amend --item audited); unresolved() for status, list() for upkeep/health, unused() for health; transition() shared by draft and resolve
    backend.rs       Inbox: the store or the configured command, never both; protocol 1's add, list, show, draft and resolve
    host.rs          pure: the data directory's config.toml, its [inbox] command, timeout and allowed variables
    file.rs          one flow: the item checked, its canon read from the directory, then the next id assigned and stored in one write (a command backend assigns the id itself)
    import.rs        one flow: scribe's new standard entries filed once as corrections, each pickup then noted
    relay.rs         reads the local scribe relay's list and pickup queues, and publishes pickup notes through Worktree
    scribe.rs        pure: what the import reads of scribe, and an entry as a correction
    read.rs          list and show: read-only, bad rows returned beside the items
    draft.rs         one flow: the change checked by amend's own checks, the item's transition checked, then stored
    resolve.rs       one flow: the transition checked before the store is created, then decided again inside the write
    write.rs         one flow: a drafted item's change handed to amend; the item does not change
    redact.rs        pure: the one redactor every inbox write and inbox-to-amend draft passes through: live secret values, header credentials, bearer tokens and provider key shapes masked in free text (STD-05 R13, R14)
    rule.rs          pure: an item's fields, the next id, the legal transitions, list selection, status's counts
  status/
    mod.rs           Command, Outcome, Error, exec, as for init; StatusApp (read-only, not audited)
    read.rs          one flow: the canon at one commit, linted, then each adopter's clone at its ref, found by locate, shared with upkeep and health
    rule.rs          the pins' distance and the version bumps since the last upkeep pass
  sync/
    mod.rs           Command, Outcome, Error, exec, as for init; SyncApp (audited, except a preview); Effect, write or preview
    vendor.rs        one flow: declaration, generation stamp, canon commit, every file in memory and the publication probe without a lock, then under the repository's lock the stamp compared and changed files, removals, block written, or for a preview nothing; locate, head and generation, shared with check
  resolve/
    mod.rs           Command, Outcome, Error, exec, as for init; ResolveApp (nothing audited); RuleSets (crate-private), a file's rule set, with each rule's index line and last added or changed version, for certify and due, and the rules a portable script enforces, for check --by-rule
    read.rs          one flow: declaration, each vendored standard, then binds, citations and indexes, each citation read as written on --as-of; the loaded reading a rule set is asked of
    rule.rs          pure: path selectors, bind globs, rule ranges, a citation as written before the renumbering, a path inside the vendored directory
  certify/
    mod.rs           Command, Outcome, Refusal, Error, exec, as for init; CertifyApp (audited)
    write.rs         one flow: the declaration, the vendored copy, each file and the ledger stamped and read, git's index listed, blob ids computed and the rows merged, all without a lock, then under the worktree lock the stamps compared and the ledger written whole only while unchanged
    rule.rs          pure: the reader label, the --open rules, a row's path, and the merge of earlier and written rows
  due/
    mod.rs           Command, Outcome, Refusal, Error, exec, as for init; DueApp (nothing audited); the default bounds
    read.rs          one flow: the declaration, the vendored copy, git's index and each ledger, the blob ids of the files with rows in one git run, then the history walk and the batch's line counts
    rule.rs          pure: whether a row holds (the four conditions), the skips, the coldest-first order grouped by directory, the batch within its bounds, a line count
  setup/
    mod.rs           Command, Outcome, Error, exec, as for init; Provider; SetupApp (audited)
    file.rs          conditional file writes, removal, pruning and directory guards
    flow.rs          install and remove under the setup lock, recovering before reading receipts
    recovery.rs      persist and replay a provider decision before publishing its receipt
    provider.rs      pure but for one read: each provider's directories from the captured environment, and whether its own plugin holds canon
    payload.rs       the plugin/ files embedded with include_bytes!, SKILL.md last
    rule.rs          pure: a file's step from what is there, what ships and what the receipt recorded; the SHA-256 digest
  upkeep/
    mod.rs           Command, Outcome, Error, exec, as for init; UpkeepApp (keep and close audited)
    read.rs          one flow: the canon at one commit, its live rules, each adopter's signals, the inbox's items, then each kind whose sources are present
    keep.rs          one flow: kept on one live rule in the working tree's rules.toml
    close.rs         one flow: what changed since the last pass, then one line appended to UPKEEP.md
    rule.rs          pure: each kind's selection, signals since a pass, kept skips, overlap by wording and citation, a rule id, a closed pass's line
  health/
    mod.rs           Command, Outcome, Error, Reading, exec, as for init; HealthApp (nothing audited)
    read.rs          one flow: the canon at one commit, then its rules.toml history, each adopter's gates, the inbox, UPKEEP.md and foresight.toml, each reading or its reason
    rule.rs          pure: rule counts, coverage, origins, gates, corrections by week, gaps and misses by rule and their waits, changes by month, the last pass's line, the foresight questions answered
  foresight/
    mod.rs           Command, Outcome, Error, exec, as for lint; ForesightApp: cw_app::App (nothing audited)
    list.rs          one flow: canon.toml, then the foresight.toml under its path, each shipped question paired with its answer
format/              Defines the canon format, versions 1 and 2, and its lint; imports no sibling modules.
  config.rs          canon.toml: [canon] and [adopt]; parse reads format 1, read formats 1 and 2
  date.rs            the YYYY-MM-DD date parser and validator shared across format modules
  adopt.rs           [adopt]: its lint findings, citations, and the spliced edit of its standards list
  baseline.rs        canon.baseline: its entries, malformed lines and repeated keys
  ledger.rs          canon.certified/STD-nn.tsv: its rows, the faults of a header, a row, an order and a repeat, and the file rendered from rows
  cite.rs            citations of rules in free text, STD-nn §Rn in its spellings, a standard id alone, and CP-n
  frontmatter.rs     a rules file's frontmatter fields, lists and binds
  rule.rs            the rule and principle bullets and clusters; the rule numbers why.md and checks.md name; CHANGELOG.md's versions; a rule's summary
  glob.rs            the path globs of binds and detect, shared by resolve and the format
  index.rs           rules.toml, the facts of each rule, and format 2's reach and principle tables
  part.rs            format 2: a standard's common part and its subgroups
  listing.rs         format 2: INDEX.md, generated
  vocabulary.rs      format 2: vocabulary.toml, the profile and topic keys
  principle.rs       format 2: principles/, the CP-n ids and what a CP-n citation resolves to
  retire.rs          format 2: the spliced edit of [canon] retired and [canon.renumbering] in canon.toml
  wrap.rs            the one-line-per-block rule of a canon's Markdown
  lint/              the lint of a canon: every problem as a stable code and one line
    mod.rs           canon(): the declaration, then each standard by its format; Report, Problem, Severity
    structure.rs     format 2: the root, each standard's parts and facts, forwarding across the canon; view()
    adopter.rs       format 2: an adopter's record against its vocabulary, decisions, check.sh and the canon's view
  vendor/            what a sync writes: byte copies, README.md, canon.lock, check.sh, SHA256SUMS, the block, the report, the rules it brings (incoming.rs); a copy's integrity and a pin's distance
  foresight/         foresight.toml: the answers, parsed, and the lint of the rules they name
    mod.rs           answers and lint
    question.rs      Question, TOPICS, questions(), parsed from the file below
    questions.toml   the shipped question lists, one [[question]] per question
    tests/           unit tests for foresight and its questions
git/                 Reads a repository's files at a commit from git objects; imports format and worktree.
  mirror.rs          a canon's mirror under the data directory (clone and fetch) and `published` (is a commit on a canon's URL); the only networked git
  history.rs         citations in a tree and in commit messages, when a commit, a file or a line was made, and the commits that changed a path
redact.rs            Masks secret values, header credentials and key shapes in text; imports no sibling modules.
script/              Runs check.sh and configured programs under the kit's supervisor; imports redact.
  call.rs            Call: a program and its arguments, the caller's bytes on stdin (an inbox backend's JSON request; nothing for scribe), a deadline, capped output, only the allowed variables, and redacted bounded diagnostics
worktree/            Reads and writes a repository's working tree beneath a root; imports format.
  mod.rs             Worktree: the root, containment of a path, following a link; Mode, FILE_CAP, TREE_CAP
  error.rs           Error: its codes and kinds, its translation into the kit's error, the classifying of an OS error
  read.rs            read, tree, names, file_names, exists, exists_unlinked, is_file, is_dir, exists_at and is_executable
  stamp.rs           Stamp and stamp: each entry's kind, size and change identity at and beneath some paths, compared to detect a write
  dir.rs             make and remove the root, and whether others may write to it; create, rename, remove and prune a directory
  write.rs           write, replace_unchanged, create, remove_file, remove_unchanged and setup's replayable removal through an aside name: staged temporaries, the rollback of a failed create, permissions
  lock.rs            the root's advisory lock, its key and its holder
  probe.rs           test-only failure injection for the write and stamp paths, with its no-op production twins
  tests/mod.rs       the test modules, one per source file
  tests/stamp.rs     the tests of stamp: equal until a write, changed by a same-bytes rewrite, a creation, an absent-path arrival or a removal, a link stamped not followed
  tests/worktree.rs  the tests of follow (a link at the last component is followed within the root) and of which links are protected
  tests/write.rs     the four tests of create and replace_unchanged, with their fixtures
environment.rs       Captures the process environment once; imports no sibling modules.
composition.rs       Builds the runtime from the captured environment; imports script.
```

### App surface and command lifecycle

An app's public surface is `Command`, `Outcome`, its typed `Error`, and `exec(runtime, origin, command) -> Finished<Outcome>`. `exec` is a one-line forward to `cw_app::exec`, which writes the start audit line for mutating commands (recorded as failed until settled), runs the app, translates its error once, and returns the pending record for the surface to settle after rendering.

Each app implements `cw_app::App` on a crate-private marker naming its runtime state (`State`), which commands are audited, its `run` dispatch, and the audit target id. `scripts/check-dependency-direction.sh` forbids calling `run` outside the chokepoint.

A flow receives `Ctx` (`cw_app::Ctx<'_, State>`) for `State`, the clock, and the actor. Store-backed flows (`inbox` with the built-in store, and `setup`) read earlier state from `store.read()` or `read_before_write()` and commit in `store.write(|tx| …)`. `inbox` assigns ids and re-decides transitions inside the closure; `setup` instead holds the store's `setup` lock across its reads and writes.

An app may call another app only through what the other app's `mod.rs` exports. Every app declares its submodules private (`mod name;`) and re-exports what other apps need with `pub(crate) use`; `scripts/check-dependency-direction.sh` rejects a `pub` or `pub(crate)` submodule in any `app/*/mod.rs`. Each app may import only the sibling apps declared in [Apps in `app/`](#apps-in-app), and each `format/` subdomain only the sibling subdomains declared in [Subdomains in `format/`](#subdomains-in-format); `scripts/check-dependency-direction.sh` rejects any undeclared import, alias, qualified path or re-export and any declared cycle (STD-02 R61). There is no `common`, `shared`, or `util` app: shared code belongs in the lower app.

### Error translation

Each unit keeps a typed error enum for internal matching (an app's `Error`, composition's `Error`, the store's `Error`) and translates it into `cw_base::Error` in one `From` impl beside the enum, pairing a `Kind` with a stable code.

`run` returns the app's typed `Error`; the `Finished` that `exec` returns carries `cw_base::Error`. `inbox` and `setup` hold `Store(#[from] cw_base::Error)` beside their own refusals so flows propagate store calls with `?`; `amend` maps a failed data-dir lock into its `Store` variant. Every public store call returns `cw_base::Error`, and callers needing a specific store variant recover it with `downcast_ref`.

### Format, composition, and environment

`format/` implements the [canon format](../../docs/format.md) as pure functions over bytes. Callers hand in an in-memory `Tree` of files so working trees and git commits are linted identically; `format/` reads no files and names no store types.

`composition.rs` builds `Runtime` from the captured `Env`, resolving the data directory purely (`--root` > `CANON_ROOT` > `$HOME/.canon`). Only `environment.rs` reads the process environment, and nothing discovers paths on its own: records go through `Store`, and the audit log goes through `cw-app`.

### Working tree, git, and subprocess boundaries

- **`worktree/`:** The core's one file-access module (STD-02 R47), because a canon's or adopter's working tree is the core's subject. It takes the root from its caller, reads no environment, never imports `app/`, and refuses paths leaving the root or crossing links (STD-05); the one exception is `follow`, which resolves a link at a path's end within the root for `sync`'s instruction file. The store's files in the data directory stay `canon-store`'s through `cw-fs`; canon mirrors under `<data dir>/canons` are reached through `worktree/` and `git`.
- **`git/`:** Canon's adapter over `cw_git::Git::sealed` (cleared env, deadline, capped output, discovery confined to root). It takes the root and search path from its caller, skips `.DS_Store`, checks size caps before reading blobs, maps trees to `Tree`, and assigns canon error codes. Only two crate-private networked paths use `cw_git::Git::operator` with the allow-listed fetch variables (operator git config, credential helpers, ssh agent, proxies): `mirror::Mirror` (canon clones and fetches under the data dir) and `mirror::published` (sync's provenance check — `ls-remote` plus an objects-only fetch of missing tips).
- **`script/` (`<path>/check.sh`):** The only core module that names `cw_supervise` (`scripts/check-dependency-direction.sh` enforces this). It expects the sync-generated copy but does not verify it. `check`, not `script/`, refuses a `<path>/check.sh` that leaves the root or crosses a link before launching it. `cw-supervise` bounds process group, deadline, and output cap, and the child gets only `VARS`; integrity checks run inside the script, so callers must trust the checkout. `sync` runs no script.
- **`script/` (`Call`):** Runs an operator-configured program (an inbox backend in `<root>/config.toml`, or scribe) under `cw-supervise` with no shell, an argv the caller builds, JSON on stdin for an inbox backend (scribe takes its request as arguments), an environment limited to `PATH`, `HOME`, and caller-allowed variables, and an answer size cap.
