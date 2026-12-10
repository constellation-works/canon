---
type: architecture
summary: "The canon-core library as it is: the apps, their flows and rules, composition and the environment capture."
created_date: 2026-11-25
updated_date: 2026-12-10
---

# canon-core

The library that holds what the program does. The [shared rules](../../ARCHITECTURE.md#module-rules) and [dependency table](../../ARCHITECTURE.md#crates)
apply to this component; its module tree is [below](#canon-core-library).
Why it is shaped this way is in the feature design docs listed on the
[feature board](../design/FEATURES.md).
For the template's own example, start with
[2_design.md](../design/_archived/scaffold/2_design.md).

## What it owns

- The apps: one per subject a user names on the command line, each a
  `cw_app::App` with its `Command`, `Outcome`, typed `Error`, flows and
  pure rules.
- Composition: the runtime every command runs against (the data
  directory, the `State` of the store and the search path `git` is found
  on, the clock and the audit log), built from the captured environment.
- The canon format, versions 1 and 2, and its lint, as pure functions over a file tree.
- A repository's files: its working tree, read and written beneath a root,
  and its commits, read from git objects through a `git` child.
- The one read of the process environment (`capture_env`).
- The re-exports a surface needs, so a surface names only this crate: the
  store's record shapes, the kit's error type, and the `cw-app` types.

## Main modules

- [app/](../../crates/canon-core/src/app/): one directory per app;
  `adopt` edits the standards an adopter declares in `canon.toml` under an
  advisory lock on the repository directory;
  `audit` counts a repository's findings per rule: it runs the generated
  `check.sh` through `check`'s run (`check::execute`: the same guards,
  stamps and containment), reads the finding lines the scripts print and
  `canon.baseline`, and takes the rules with a script from `resolve`'s
  `RuleSets`; it writes and stores nothing;
  `check` runs an adopter's `check.sh` without a lock, between two stamps of
  the vendor generation taken under a shared advisory lock on the repository
  directory, so checks overlap, a sync may write meanwhile, and a run whose
  stamps differ is refused; it measures each pin against the canon;
  `fetch` clones or updates the mirror of the declared canon, and holds the
  reading of the declaration `sync` shares;
  `init` starts a canon (its `canon.toml` and the shipped template);
  `lint` reads a canon from its working tree or a commit and lints it, and
  holds the missing-directory problem `status` shares;
  `status` reads a canon at one commit and each adopter's clone at its ref,
  for the pins' distance, the copy's integrity, the block and the upkeep,
  and the inbox's unresolved items, and with `--report` the pages written from it;
  `inbox` files, lists, shows, drafts and resolves inbox items in the
  store or the command backend the data directory's config.toml names,
  with bad rows isolated and refused by id, imports scribe's `standard`
  entries as corrections, and writes a drafted change through `amend`
  (`canon amend --item`);
  `migrate` gives a canon in the old layout its `canon.toml` and each
  standard its `rules.toml`, read from the prose by its pure `rule.rs`;
  `reindex` rewrites a format 2 canon's generated `INDEX.md` files from the
  current rules, through `amend`'s lock and guarded write, with no version
  bump;
  `amend` writes one change (create, add, change, retire, merge or editorial,
  and in a format 2 canon convert, place, transfer, split, subgroup, status,
  principle, retire-standard or the one renumber) to the canon's files in the
  working tree, linted first, under a lock in the data directory; its pure
  `text/` writers edit the prose;
  `sync` vendors the declared standards at one canon commit: it reads and
  computes without a lock, then writes under an exclusive advisory lock on the
  repository directory, shared across data directories, only while the stamp
  of what it writes is unchanged; it holds the reading of a canon commit and
  the generation stamp `check` shares;
  `foresight` lists each shipped foresight question with the canon's
  answer from its foresight.toml;
  `resolve` says which adopted standards bind a change, read from the
  declaration and the vendored copy, its pure `rule.rs` matching globs
  and summarising rules;
  `certify` writes one row per file to a standard's certification ledger,
  with each file's rule set read as `resolve` reads it (`RuleSets`), every
  file checked before the ledger is written whole under the worktree lock
  `sync` takes;
  `due` reads, without a lock and writing nothing, each standard's ledger
  against git's index, the working tree's blob ids and the history, counts
  the rows that hold, and picks the batch of due files coldest first, a
  directory's files together, with each file's rule set read as `resolve`
  reads it;
  `setup` installs the skill the binary embeds from `plugin/` into each
  agent harness's user-scope directories, keeping its receipt in the
  store's `setup` table, and removes what it installed;
  `upkeep` computes an upkeep pass's candidates from the canon at one
  commit, read as `status` reads it, with the inbox's items through the
  inbox app's list read, and writes `kept` and the line that
  closes a pass under `amend`'s lock and through its guarded write;
  `health` reports the readings of design §10 at one commit, read as
  `status` reads it, with the history of each `rules.toml`, each
  adopter's `[adopt.gates]` and the inbox's items; a reading whose source
  is missing is unavailable with its reason.
- [format/](../../crates/canon-core/src/format/): `canon.toml`, the rules
  file's frontmatter and bullets, `rules.toml`, the `YYYY-MM-DD` date form
  (`date`, a leaf the others share), the one-line-per-block rule,
  foresight.toml, its shipped questions and the lint of its answers, `lint::canon`, which reports
  every problem as a stable code, and `vendor`, every byte a sync writes.
- [worktree/](../../crates/canon-core/src/worktree/): `Worktree`, the one
  module that touches a file (STD-02 R47): reads, mode-keeping writes,
  `tree` and `stamp`, refusing a path that leaves the root, crosses a link or names
  `.git`.
- [git/](../../crates/canon-core/src/git/): `Repository`, the full id of a
  commit, one file at it and the files under a directory at it, the files
  the index tracks, a blob id of bytes or of working-tree files, and the
  last commit time of each path in one history walk: canon's
  adapter over the kit's sealed `cw_git::Git`, keeping canon's names, size
  caps and error codes; and `mirror::Mirror`, a canon's clone under the data
  directory, the one `git` that runs with the operator's profile.
- [script/](../../crates/canon-core/src/script/): `Script`, an adopter's
  `check.sh` run under the kit's supervisor `cw_supervise::Run`: from the
  root, in its own process group, with a deadline, capped output and the
  allow-listed environment `VARS`; and `Call`, a configured program (an
  inbox backend, scribe) given one JSON request on stdin, with a fixed argv,
  no shell, a deadline and only the variables its caller allows. The only
  children of the core that are not `git`.
- [composition.rs](../../crates/canon-core/src/composition.rs): `start`,
  the `Runtime`, and the data-directory resolution.
- [environment.rs](../../crates/canon-core/src/environment.rs):
  `capture_env`.

## Dependencies

`canon-store`, and the kit's `cw-base` (the one error type), `cw-app`
(the chokepoint, the environment and the audit log), `cw-git` (running
`git`) and `cw-supervise` (running an adopter's `check.sh`); `serde` and `toml` for the format, and `sha2` for the
`SHA256SUMS` a sync writes. It parses no argument
and touches no terminal; the full list is the table in
[ARCHITECTURE.md](../../ARCHITECTURE.md#crates).

## Entry points

- `capture_env()`: the process environment, once, for `main`.
- `format::lint::canon(config, tree)`: the lint of a canon, in format 1 or 2,
  `format::lint::view(canon, tree)` what a format 2 canon says to an adopter's
  record, the checks of `format::lint::adopter` over that record, and
  `format::foresight::lint(text, canon, tree)` the lint of its answers, and
  `format::foresight::citing(text, canon, tree, standard)` the citation errors for one
  standard's rules, which `amend` checks before it writes.
- `format::foresight::question::questions()`: the shipped questions, in order.
- `worktree::Worktree::new(root)` and `git::Repository::new(root, path)`:
  a repository's files, from a root composition resolved.
- `start(env, root)`: the runtime for a surface.
- `app::<app>::exec(runtime, origin, command)`: each app's one entry,
  forwarding to `cw_app::exec`.

## `canon-core` (library)

```
lib.rs               Exports the apps, runtime, environment and contracts; imports app, composition and environment.
app/                 Defines one app per subject; imports composition, format, git, script and worktree.
  adopt/
    mod.rs           Command, Outcome, Error, exec, as for init; AdoptApp: cw_app::App (audited)
    declare.rs       one flow: canon.toml read, [adopt] standards changed in memory, written whole
  audit/
    mod.rs           Command, Outcome, Refusal, Error, exec, as for init; AuditApp (nothing audited); the bound on the listed findings
    read.rs          one flow: the standards asked for, the declaration and vendored copy, check.sh run as check runs it, its finding lines and the baseline read, then the counts
    rule.rs          pure: the finding line's grammar, the counts per rule with the baseline's total, the bounded list
  check/
    mod.rs           Command, Outcome, Error, exec, as for init; CheckApp (nothing audited); execute, the run audit shares
    run.rs           one flow: declaration, each pin measured against the canon when reachable, then the shared repository lock with the pins re-read (refused as concurrent_edit if changed) and the generation stamped, then check.sh unlocked, then the stamp again under the lock (refused as concurrent_edit if changed)
  fetch/
    mod.rs           Command, Outcome, Error, exec, as for init; FetchApp (audited); the declaration's reading
    update.rs        one flow: the declared URL, then its mirror cloned or updated
  init/
    mod.rs           Command, Outcome, Error, exec (forwards to cw_app::exec); InitApp: cw_app::App (audited)
    create.rs        one flow: canon.toml and the template, validated in memory, then written
    template/        the five files a new standard starts from, shipped in the binary
  lint/
    mod.rs           Command, Outcome, Error, exec, as for init; LintApp: cw_app::App (nothing audited)
    canon.rs         one flow: a canon's canon.toml, standards and foresight.toml, from its working tree or a commit, linted
  amend/
    mod.rs           Command, Outcome, Error, exec, as for init; AmendApp: cw_app::App (audited)
    change.rs        the change: its JSON, the fields each op needs, the facts a new rule enters with
    canon.rs         the canon being amended: its lock, config, HEAD, trees, and the all-or-nothing write of one standard or of a list of steps
    edit.rs          one flow: add, change, retire, merge or editorial on one standard, in the part that holds the rule, linted, then written
    shape.rs         pure: the fields each format 2 op needs and takes
    draft.rs         Draft and Book: a format 2 canon's working tree edited in memory, versioned, linted, then written all or nothing
    convert.rs       one flow: a format 1 standard made a format 2 one, split along its own Applies to
    relocation.rs    three flows: place, transfer and split, a rule moved between parts, clusters or standards
    subgroup.rs      two flows: a subgroup created or moved along its lifecycle, and a standard's status moved forward
    own.rs           one flow: a standard's own principle added, changed or retired
    principle.rs     one flow: a canon principle added, reworded, moved or retired
    retire.rs        one flow: a standard retired, its rules map checked whole, its last text moved to retired/
    renumber.rs      one flow: the canon's one renumbering, refused while a readable adopter cites a reissued number unversioned
    create.rs        one flow: a new standard from _template/, linted, staged, then renamed into place
    seed.rs          one flow: create with from, a standard copied from another canon's git objects, every rule seeded
    text/            pure writers of a standard's prose: rule bullets, why.md, checks.md, exemplars, changelog, template
  reindex/
    mod.rs           Command, Outcome, Status, exec, as for init; ReindexApp (audited); its Error is amend's
    write.rs         one flow: the canon opened through amend's reader, each standard's INDEX.md rendered, the result linted, then the files that differ written
  inbox/
    mod.rs           Command, Outcome, Error, exec, as for init; InboxApp (gap, draft, resolve, import and amend --item audited); unresolved() (crate-private) for status; transition(), the existing-item move draft and resolve share
    backend.rs       Inbox: the store or the configured command, never both; protocol 1's add, list, show, draft and resolve
    host.rs          pure: the data directory's config.toml, its [inbox] command, timeout and allowed variables
    file.rs          one flow: the item checked, its canon read from the directory, then the next id assigned and stored in one write
    import.rs        one flow: scribe's new standard entries filed once as corrections, each pickup then noted
    relay.rs         reads the local scribe relay's list and pickup queues, and publishes pickup notes through Worktree
    scribe.rs        pure: what the import reads of scribe, and an entry as a correction
    read.rs          list and show: read-only, bad rows returned beside the items
    draft.rs         one flow: the change checked by amend's own checks, the item's transition checked, then stored
    resolve.rs       one flow: the transition checked before the store is created, then decided again inside the write
    write.rs         one flow: a drafted item's change handed to amend; the item does not change
    redact.rs        pure: the one redactor every inbox write and inbox-to-amend draft passes through: live secret values, bearer tokens and provider key shapes masked in free text (STD-05 R13, R14)
    rule.rs          pure: an item's fields, the next id, the legal transitions, list selection, status's counts
  status/
    mod.rs           Command, Outcome, Error, exec, as for init; StatusApp (a plain read not audited, a report write audited)
    read.rs          one flow: the canon at one commit, linted, then each adopter's clone at its ref, found by locate, shared with upkeep; a report written from that reading
    report.rs        the destination checked against every standard's directory, then one page per standard and the adopter matrix written from the reading
    rule.rs          the pins' distance and the version bumps since the last upkeep pass
  sync/
    mod.rs           Command, Outcome, Error, exec, as for init; SyncApp (audited)
    vendor.rs        one flow: declaration, generation stamp, canon commit, every file in memory and the publication probe without a lock, then under the repository's lock the stamp compared and changed files, removals, block written; locate, head and generation, shared with check
  resolve/
    mod.rs           Command, Outcome, Error, exec, as for init; ResolveApp (nothing audited); RuleSets (crate-private), a file's rule set, with each rule's index line and last added or changed version, for certify and due, and the rules a portable script enforces, for audit
    read.rs          one flow: declaration, each vendored standard, then binds, citations and indexes, each citation read as written on --as-of; the loaded reading a rule set is asked of
    rule.rs          pure: path selectors, bind globs, rule summaries, rule ranges, a citation as written before the renumbering, a path inside the vendored directory
  certify/
    mod.rs           Command, Outcome, Refusal, Error, exec, as for init; CertifyApp (audited)
    write.rs         one flow: under the worktree lock, the declaration, the vendored copy, git's index and each file's blob id, then the ledger read, merged and written whole only while unchanged
    rule.rs          pure: the reader label, the --open rules, a row's path, and the merge of earlier and written rows
  due/
    mod.rs           Command, Outcome, Refusal, Error, exec, as for init; DueApp (nothing audited); the default bounds
    read.rs          one flow: the declaration, the vendored copy, git's index and each ledger, the blob ids of the files with rows in one git run, then the history walk and the batch's line counts
    rule.rs          pure: whether a row holds (the four conditions), the skips, the coldest-first order grouped by directory, the batch within its bounds, a line count
  setup/
    mod.rs           Command, Outcome, Error, exec, as for init; Provider; SetupApp (audited)
    flow.rs          install and remove: under the setup lock, the receipt read, each file decided and written, each provider's receipt stored in one write as it finishes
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
    rule.rs          pure: rule counts, coverage, origins, gates, corrections by week, gaps and misses by rule and their waits, changes by month, the last pass's line
  foresight/
    mod.rs           Command, Outcome, Error, exec, as for lint; ForesightApp: cw_app::App (nothing audited)
    list.rs          one flow: canon.toml, then the foresight.toml under its path, each shipped question paired with its answer
format/              Defines the canon format, versions 1 and 2, and its lint; imports no sibling modules.
  config.rs          canon.toml: [canon] and [adopt]; parse reads format 1, read formats 1 and 2
  adopt.rs           [adopt]: its lint findings, citations, and the spliced edit of its standards list
  baseline.rs        canon.baseline: its entries, malformed lines and repeated keys
  ledger.rs          canon.certified/STD-nn.tsv: its rows, the faults of a header, a row, an order and a repeat, and the file rendered from rows
  cite.rs            citations of rules in free text, STD-nn §Rn in its spellings, a standard id alone, and CP-n
  frontmatter.rs     a rules file's frontmatter fields, lists and binds
  rule.rs            the rule and principle bullets and clusters; the numbers why.md, checks.md and CHANGELOG.md name; a rule's summary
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
  vendor/            what a sync writes: byte copies, README.md, canon.lock, check.sh, SHA256SUMS, the block, the report; a copy's integrity and a pin's distance
  foresight/         foresight.toml: the answers, parsed, and the lint of the rules they name
    mod.rs           answers and lint
    question.rs      Question, TOPICS, questions(), parsed from the file below
    questions.toml   the shipped question lists, one [[question]] per question
    tests/           unit tests for foresight and its questions
git/                 Reads a repository's files at a commit from git objects; imports format and worktree.
  mirror.rs          a canon's mirror under the data directory (clone and fetch) and `published` (is a commit on a canon's URL); the only networked git
  history.rs         citations in a tree and in commit messages, when a commit, a file or a line was made, and the commits that changed a path
script/              Runs check.sh and configured programs under the kit's supervisor; imports no sibling modules.
  call.rs            Call: a fixed argv, one JSON request on stdin, a deadline, capped output, only the allowed variables
worktree/            Reads and writes a repository's working tree beneath a root; imports format.
  mod.rs             Worktree: the root, containment of a path, following a link; Mode, FILE_CAP, TREE_CAP
  error.rs           Error: its codes and kinds, its translation into the kit's error, the classifying of an OS error
  read.rs            read, tree, names, exists, exists_unlinked, is_file, is_dir, exists_at and is_executable
  stamp.rs           Stamp and stamp: each entry's kind, size and change identity at and beneath some paths, compared to detect a write
  dir.rs             make and remove the root, and whether others may write to it; create, rename, remove and prune a directory
  write.rs           write, replace_unchanged, create, remove_file and remove_unchanged: staged temporaries, the rollback of a failed create, permissions
  lock.rs            the root's advisory lock, its key and its holder
  probe.rs           test-only failure injection for the write path, with its no-op production twins
  tests/mod.rs       the test modules, one per source file
  tests/stamp.rs     the tests of stamp: equal until a write, changed by a same-bytes rewrite, a creation or a removal, a link stamped not followed
  tests/worktree.rs  the test of follow: a link at the last component is followed within the root
  tests/write.rs     the four tests of create and replace_unchanged, with their fixtures
environment.rs       Captures the process environment once; imports no sibling modules.
composition.rs       Builds the runtime from the captured environment; imports script.
```

- An app's public surface is `Command`, `Outcome`, its typed `Error` and
  `exec(runtime, origin, command) -> Finished<Outcome>`. `exec` is one line:
  it forwards to the kit's chokepoint, `cw_app::exec`, which starts the
  audit record of a mutating command (as a failure until the command reports
  otherwise), runs it, translates its error once and returns the result with
  the pending record. The surface renders the result, then settles the
  record. The app supplies what differs by implementing `cw_app::App` on a
  crate-private marker: its state (the `Store`), whether a command is
  audited, its dispatch (`run`), and its outcome's record id for the audit
  line. Nothing calls `run` but the chokepoint
  (`scripts/check-dependency-direction.sh`). A flow receives the kit's
  `Ctx` over the store, and reads the clock and the actor from it.
- A flow loads from one `store.read()`, decides with the app's pure `rule`,
  and commits in one `store.write(|tx| …)`, re-checking inside the closure
  anything that must be atomic with the write.
- An app may call another only through what its `mod.rs` exports. There is
  no common, shared or util app: code two apps need goes to the lower app.
- Errors: each unit keeps a typed enum for its own matching (the app's
  `Error`, composition's, the store's) and translates it into
  `cw_base::Error` in one `From` impl beside the enum, naming its `Kind` and
  its stable code. `exec` returns that type, whatever the app; `run` returns the app's typed one. An
  app's enum holds its own refusals and one `Store(#[from] cw_base::Error)`
  variant, so a flow uses `?` on a store call with no hand-written
  conversion. What crosses a crate boundary is `cw_base::Error`: every public
  store operation returns it, translated at the store's edge, and a caller
  that needs the store's variant gets it back with `downcast_ref`.
- `format/` is the canon format ([docs/format.md](../../docs/format.md)) as pure
  functions over bytes: a caller hands in a `Tree` of a canon's files, so a
  working tree and a git commit are linted alike. It reads no file and
  names no store type.
- `composition.rs` builds the runtime from the captured `Env`: the data
  directory is the kit's pure function of it (`--root` > `CANON_ROOT` >
  `$HOME/.canon`). Nothing in the core but `environment.rs` reads the
  process environment, and nothing discovers a path: the records are reached
  through the store and the audit log through the kit.
- `worktree/` is the one module of the core that touches a file: a canon's
  or an adopter's working tree is the core's subject, so finding, reading and
  parsing it live together (STD-02@11 §R47). It takes the root from its
  caller, reads no environment, never imports `app/`, and refuses a path that
  leaves the root or crosses a link (STD-05). The data directory stays the
  store's, through `cw_fs`.
- `git/` reads a commit's files from git objects, as canon's adapter over the
  kit's `cw_git::Git::sealed` (the child, its cleared environment, deadline,
  capped output and discovery confined to the root are the kit's). It takes
  the root and the search path from its caller and keeps canon's rules: the
  working tree's names, `.DS_Store` skipped, the size caps checked before any
  blob is read, the mapping to `Tree` and canon's error codes.
- `script/` is the one module of the core that runs a child other than
  `git`, and the only one that names `cw_supervise`
  (`scripts/check-dependency-direction.sh` enforces it). It runs
  `<path>/check.sh` from the adopter's working tree — expected to be the copy
  a sync generated, which the launcher does not verify; it refuses only a
  link at the script or on the way to it. The child's process group,
  deadline, output cap and allow-listed environment (`VARS`) bound the run
  without authenticating the script: the integrity checks happen inside the
  script before it runs any canon check, so the caller must trust that script
  and the checkout. A sync runs nothing. `Call` runs a program the
  operator configured (an inbox backend in config.toml, or scribe) the
  same way, with no shell and an environment of `PATH`, `HOME` and the
  names its caller allows, and refuses an answer past its cap.
