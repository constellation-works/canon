---
type: guide
summary: Command reference for canon adopt, canon fetch and canon sync, declaring adopted standards, mirroring a canon and vendoring pinned copies.
reader: "Someone adding, updating or removing canon standards in an adopting repository"
question: "How do you declare adopted standards, mirror a canon, and vendor pinned copies into your repository?"
created_date: 2026-12-10
updated_date: 2026-12-31
---

# Adopt, fetch and sync

Declare standards in `canon.toml` with `canon adopt`, mirror the canon repository with `canon fetch`, and vendor pinned copies into your working tree with `canon sync`.

A *canon* is a git repository that stores versioned engineering standards. An *adopter* is a repository that follows selected standards and keeps a pinned *vendored copy* of them under its declared directory (default `docs/standards`).

## Contents

- [Adopt](#adopt)
- [Fetch and sync](#fetch-and-sync)
- [Publication check and worktree locking](#publication-check-and-worktree-locking)
- [Audit log](#audit-log)
- [Sync refusal codes](#sync-refusal-codes)

## Adopt

Use `canon adopt` to add standards to `[adopt] standards` in `canon.toml`, or pass `--remove` to drop them. Pass `--list` to see the standards the canon offers; it reads the mirror `canon fetch` keeps, and writes nothing.

```sh
canon fetch --canon-url https://example.invalid/canon
canon adopt --list --canon-url https://example.invalid/canon
canon adopt STD-03 --canon-url https://example.invalid/canon
canon adopt STD-04 --dir .
canon adopt --remove STD-03 STD-04
```

`adopt` edits only `canon.toml` and vendors nothing; run `canon sync` afterwards to copy the standards into your repository.

`adopt` reads formats 1 and 2, in `[adopt]` and in `[canon]`, and edits both formats of `[adopt]` the same way. It edits only `[adopt]`: a `[canon]` table in the same file keeps its bytes, and an existing `[adopt]` table keeps its format.

### Adopt flags and MCP input

| Flag or argument | Default | Effect |
|---|---|---|
| `<STD-nn>...` | required without `--list` | Standard ids to add, or to drop with `--remove` |
| `--list` | off | List the standards the canon offers instead of changing the declaration. Takes no ids and conflicts with `--remove` |
| `--remove` | add | Drop the listed ids from `[adopt] standards` |
| `--canon-url <URL>` | none | Create `[adopt]` at the end of `canon.toml` with this URL when absent; with `--list`, the canon to read when there is no `[adopt]` table, or the declared one |
| `--dir <DIR>` | `.` | Repository root containing `canon.toml` |

When `canon.toml` already has an `[adopt]` table, `--canon-url` changes nothing when ids are added, and `--list` refuses a URL other than the declared one (`canon_url_conflict`).

When it starts a table, the URL must meet the rules `sync` applies to a declared URL ([URL rules](#fetch-mirroring-a-canon)): one with embedded credentials or a remote helper is refused with `canon_url_invalid`. A local path is accepted, though `fetch` refuses it later.

Without an `[adopt]` table, adding ids or `--list` without `--canon-url` fails with `adopt_not_declared`, while `--remove` fails with `standard_not_adopted` because no id is declared.

Through the [MCP server](mcp.md), the `adopt` tool also rejects an empty `ids` list (`adopt_ids_empty`) and `remove: true` with a non-null `canon_url` (`adopt_remove_canon_url_conflict`), before writing `canon.toml`. On the command line, both are usage errors (`usage_error`, exit 2). `--list` with ids or `--remove` is `usage_error` on both surfaces.

### Which canon adopt reads

Adding ids and `--list` read the canon at its default commit, from its mirror in the [data directory](settings.md):

| Mirror | What `adopt` does |
|---|---|
| None yet | Adding ids fetches it as [`canon fetch`](#fetch-mirroring-a-canon) does ([below](#when-there-is-no-mirror-yet)). `--list` fetches nothing and refuses with `canon_not_fetched` |
| Present | Reads it as it is and uses no network. Run `canon fetch` to bring it up to date |
| Cannot exist: the canon is a local path, a `file://` URL or another URL `fetch` does not take | Adds the ids unchecked and warns on stderr. `--list` refuses with `canon_url_unsupported` |

An added id the canon does not have is refused with `standard_unknown`, naming the ids it has, and a retired one with `standard_retired`, naming its successor if there is one. Neither changes `canon.toml`; a mirror fetched on the way stays. In a repository without an `[adopt]` table, `canon fetch --canon-url <URL>` fills or refreshes the mirror.

`--remove` reads no canon and uses no network, so an id the canon no longer has can always be dropped.

### How adopt edits canon.toml

All requested ids change or none do. In an existing `[adopt]` table, only the bytes inside `standards` change: added ids append after the last element, and removed ids leave along with their comma. Without a table, `--canon-url` appends a new one, creating `canon.toml` if it is missing ([A new table](#a-new-table)).

Comments, key order and layout everywhere else stay untouched, including comments inside the `standards` array. `adopt` parses the new text back before replacing `canon.toml` whole by staging and renaming it, preserving its file mode.

`adopt` checks each id's form (`STD-nn`), that no id is repeated in the request, and that an existing `canon.toml` parses. Adding an id that is already declared fails with `standard_duplicate`; removing an id that is not declared fails with `standard_not_adopted`. These checks run before any fetch.

`adopt` also lints the `[adopt]` table before and after the change, with the checks [`canon lint`](lint.md) makes of the table itself ([format.md §2.2](../format.md#22-adopt)):

- An error that only the new table has refuses the change with that error's code, before any fetch, and writes nothing. For example, adding a standard that a `[[adopt.declined]]` without a `subgroup` declines is refused with `declined_invalid`.
- A warning that only the new table has is printed on stderr, and the change is written. For example, dropping a standard that a deviation, bind, gate or subgroup decline still names warns `not_adopted`. Through the [MCP server](mcp.md), this warning goes to the server's log and is not in the tool result.
- A problem the table already had does not block the change.

`adopt` does not run the rest of `lint`. Its other checks of a format 2 record read the files beside it against parts of the record that `adopt` does not edit in an existing table. Run `canon lint` next to see every problem; for a format 1 record, `lint` does not read the vendored copy.

#### When there is no mirror yet

Adding ids fetches the canon with your git credentials and names the URL it fetched in its output. If the fetch fails, `adopt` fails with the fetch's code and leaves `canon.toml` alone.

The `canon_not_fetched` refusal of `--list` names the whole `canon fetch` command to run, with `--dir` when one was given.

#### A new table

A new table takes the format of the canon it names: a format 2 canon gives `format = 2`, and a format 1 canon gives a table with no `format` key, which means format 1. A canon that has no mirror, such as one at a local path or a `file://` URL, is not read, so its table is format 1.

A new format 2 table has no `profile`, so every part of each adopted standard applies. A notice on stderr names the profile keys of the canon's `vocabulary.toml` whose `detect` globs match a file in the repository, or says that none does, and that `[adopt] profile` narrows what applies. The notice is not in the `--json` payload or the MCP tool result.

A `profile` you write should list the matched keys: they bind with or without it, and `lint` reports each one it leaves out (`profile_undeclared`).

If walking the repository fails (for example, an unreadable directory or a non-UTF-8 file name), `adopt` still writes the `format = 2` table. The notice then says that matching profile keys could not be determined and why.

If that canon's `vocabulary.toml` is missing or invalid, `adopt` refuses with `canon_invalid` and writes nothing. A mirror this run fetched on the way stays, and the refusal names its URL only when this run made that fetch; with a mirror already there, it names none.

`canon sync` resolves each id again, against the canon commit it vendors, and refuses an unknown id (`standard_unknown`) or an id that a format 1 canon retired (`standard_retired`), writing nothing. Run [canon check](check.md) to verify the vendored copy's integrity.

### Adopt locking and concurrent edits

`adopt` reads the canon, and fetches it when needed, without a lock. Then it makes a nonblocking attempt to take an exclusive lock on the repository directory, reads `canon.toml` again and holds the lock through the write.

If the lock is held, `adopt` fails with `concurrent_edit`. It fails the same way if `[adopt] canon` came to name another canon than the one the ids were checked against, or if the `[adopt]` table they were to join is gone. `--list` takes no lock, is not audited, and works when the data directory is read-only.

Other holders of that lock include another `adopt` on the same repository (even across different Canon [data directories](settings.md)), a `sync` while it compares and writes, and a `check` during its locked pin recheck and stamp before or after `check.sh` runs.

Both `sync` (while reading the canon) and `check` (while measuring pins and running `check.sh`) do their slow work without the lock. Because `check` reads `canon.toml` and measures pins before taking its shared lock, start time alone does not decide which command wins.

When `check` acquires its shared lock, it rechecks `canon.lock` (which `adopt` does not change) and, for a format 2 lock, compares `canon.toml` against the bytes it measured from. If `adopt` writes `canon.toml` while `check.sh` runs, that `check` refuses with `concurrent_edit` once the script ends.

Before renaming `canon.toml` into place, `adopt` also checks the file's bytes again and returns `concurrent_edit` if an outside edit changed it. Run `adopt` again once the other edit completes.

### Adopt output

In table and auto modes, `adopt` prints one row per declared standard (`STANDARD`). With `--json`, it returns one object:

| Field | Value |
|---|---|
| `root` | Repository root, as given |
| `change` | `"add"` or `"remove"` |
| `ids` | Standard ids changed, in the order given |
| `standards` | Full declared `[adopt] standards` list after the change |
| `checked` | `true` when the added ids were looked up in the canon; `false` for `--remove` and for a canon that has no mirror |
| `fetched_from` | Canon URL when this run fetched its first mirror, otherwise `null` |

With `--list`, the table has a row per standard the canon offers (`STANDARD`, `VERSION`, `TITLE`, `STATUS`, `DECLARED`). Every standard the canon has not retired is listed, drafts and deprecated ones included; `STATUS` tells them apart. A missing version, title or status prints as `-`. With `--json`, it returns one object:

| Field | Value |
|---|---|
| `root` | Repository root, as given |
| `url` | Canon URL read |
| `name` | Canon name from `[canon]` |
| `commit` | Full canon commit id read, the mirror's default |
| `standards` | Array of `{"id", "version", "title", "status", "declared"}` in id order; `version`, `title` and `status` are `null` when the standard's frontmatter has none |

### Adopt refusal codes

Every refusal below leaves `canon.toml` unchanged:

| Code | Exit | Cause |
|---|---|---|
| `adopt_not_declared` | 1 | Adding ids or `--list` when `canon.toml` is missing or has no `[adopt]` table and no `--canon-url` |
| `standard_invalid` | 2 | An id is not `STD-nn` |
| `standard_duplicate` | 1 | An id is named twice in the request in either mode, or an added id is already declared |
| `standard_not_adopted` | 1 | An id to remove is not in `[adopt] standards` (including when no `[adopt]` exists) |
| `adopt_ids_empty` | 2 | MCP `adopt` tool received an empty `ids` array |
| `adopt_remove_canon_url_conflict` | 2 | MCP `adopt` tool received `remove: true` with a non-null `canon_url` |
| `path_link` | 1 | `canon.toml` is a symbolic link |
| `concurrent_edit` | 1 | Repository lock is held or `canon.toml` changed before rename |
| `config_invalid` | 1 | Existing `canon.toml` does not parse, its `standards` cannot be edited in place, or a new table's `--canon-url` is blank or holds a control character |
| Lint code, such as `declined_invalid` | 1 | The change would give the `[adopt]` table a lint error it did not have |
| `standard_unknown` | 1 | An added id is not in the canon at the mirror's default commit |
| `standard_retired` | 1 | The canon retired an added id |
| `canon_not_fetched` | 1 | `--list` for a canon that has no mirror yet |
| `standard_ambiguous` | 1 | More than one directory in the canon matches an added id |
| `canon_url_conflict` | 2 | `--list` with a `--canon-url` other than the declared URL; the message names both |
| `canon_url_unsupported` | 2 | `--list` for a canon that has no mirror, such as a local path or a `file://` URL |
| `git_failed` | 1 | The first fetch failed, or git could not read the mirror |
| `mirror_mismatch` | 1 | The mirror has no single `remote.origin.url` matching the canon's URL |
| `rev_unknown` | 1 | The mirror has no default commit |
| `canon_invalid` | 1 | The canon's default commit lacks `canon.toml`, `[canon]` or its standards directory, or a new table's format 2 canon has a missing or invalid `vocabulary.toml` |
| Lint code | 1 | `--list` read an `[adopt]` declaration `canon lint` rejects |
| `canon_url_invalid` | 2 | The declared canon URL, or a new table's `--canon-url`, starts with `-`, embeds credentials, escapes its authority or names a remote helper |
| `format_unsupported` | 1 | `[adopt]` or `[canon]` declares a format this tool does not read; when adding ids or with `--list`, also the canon's |
| `audit_start_failed` | 1 | Could not write the `started` line to `audit.jsonl`; not for `--list` |

## Fetch and sync

Mirror the canon, or update its mirror, with `canon fetch`, then vendor pinned files into your repository with `canon sync`.

```sh
canon fetch
canon sync --dry-run
canon sync
canon sync --canon . --to HEAD --json
```

### Fetch: mirroring a canon

`fetch` clones the repository URL in `[adopt] canon` into `<data dir>/canons/` (see [data directory](settings.md)), or updates that mirror if it already exists. Each mirror is a git clone with no checkout, named after the URL and an 8-hex-digit hash of it.

In a repository with no `[adopt]` table, pass the URL with `--canon-url <URL>`; it declares nothing. Beside a table, a URL other than the declared one is refused (`canon_url_conflict`, exit 2), so that `fetch` never mirrors another canon than the one you named.

| Flag | Default | Effect |
|---|---|---|
| `--dir <DIR>` | `.` | Repository root containing `canon.toml` |
| `--canon-url <URL>` | none | Canon to mirror when `canon.toml` has no `[adopt]` table; beside one, only the declared URL is accepted |

An update makes the mirror's branches and tags equal to the remote's: a moved one moves, and one the remote deleted is removed. The mirror keeps no branch of its own.

In a mirror, `--to HEAD` and its alias `--to @` (with suffixes such as `--to @~1`) are the remote's default commit and `--to origin/<name>` is always the remote's branch. Any other name is read as Git reads it, so a tag comes before a branch of the same name.

`fetch` is the only command that updates a mirror. `adopt` creates a missing one the same way ([Which canon adopt reads](#which-canon-adopt-reads)). `sync` does ask the canon's URL whether it holds the commit being pinned, which may add objects to a mirror or local clone without changing its refs.

`fetch` runs `git` with your own git configuration and an allow-listed environment so your credential helpers and SSH keys work: `PATH`, `HOME`, `USER`, `LOGNAME`, the SSH agent and askpass variables (`SSH_AUTH_SOCK`, `GIT_SSH`, `GIT_SSH_COMMAND`, `GIT_ASKPASS`, `SSH_ASKPASS`), the proxy variables, and the certificate variables (`SSL_CERT_FILE`, `SSL_CERT_DIR`).

Accepted URL forms are `https://`, `ssh://`, `git://` and the SSH shorthand `[user@]host:path`, where `host` may be a bracketed IPv6 address such as `[::1]`. `fetch`, `sync` without `--canon`, and `sync` with `--mirrors` (even with `--canon`) refuse a local path or `file://` URL with `canon_url_unsupported` (exit 2). A remote helper is `canon_url_unsupported` in `fetch` and `sync` without `--canon`, and `canon_url_invalid` once `--canon` is given. To read a local clone, run `canon sync --canon <dir>` without `--mirrors`.

Keep credentials out of `[adopt] canon`. Use a Git credential helper for HTTPS and omit even a username from the URL. SSH accepts login names such as `git@host:org/canon.git`. Passwords and percent escapes in the authority (the login, host and port) are refused with `canon_url_invalid`, including with `sync --canon`. Git receives accepted URLs as arguments and stores the clone URL in the mirror.

A URL starting with `-` or containing a control character is refused with `canon_url_invalid` (exit 2), as is, when a mirror is used, one that yields no directory name. An empty or blank URL is refused earlier, as a declaration error (`config_invalid`, exit 1).

A mirror without exactly one `remote.origin.url` matching `[adopt] canon` is refused (`mirror_mismatch`) by `fetch` and by every `sync` that reads a mirror: `sync` without `--canon`, and `sync` with `--mirrors` even when it also has `--canon`. `sync --canon` without `--mirrors` reads no mirror.

The default commit a sync vendors is the remote's `HEAD`: a symbolic `HEAD`, or a detached `HEAD` at the tip of exactly one branch, which Git infers. When the remote has none (empty, unborn, dangling, or detached at zero or multiple branch tips), initial fetches and updates succeed with `commit: null` and clear any earlier default until the remote has one again.

Transport failures still fail the fetch. During an initial fetch, the mirror stays unavailable to `sync` until default discovery completes.

A first fetch interrupted after the mirror directory is in place remains unavailable: `sync` reports `canon_not_fetched`, and another `fetch` fails with `git_failed` (`already exists`). Once no fetch is running, move that directory out of `<data dir>/canons/`, then fetch again.

With `--json`, `fetch` returns one object:

| Field | Value |
|---|---|
| `url` | Declared canon URL |
| `mirror` | Mirror directory path under `<data dir>/canons/` |
| `cloned` | `true` on initial clone, `false` when updating an existing mirror |
| `commit` | Default commit `sync` will vendor, or `null` when the remote has no default branch |

### Sync: vendoring pinned copies

`sync` makes `[adopt] path` (default `docs/standards`) match your declaration at one canon commit. It reads the canon only from git objects, never from a working tree, so uncommitted canon edits are never vendored, and it runs nothing from the canon.

| Flag | Default | Effect |
|---|---|---|
| `--to <REV>` | Mirror's `origin/HEAD`, or `HEAD` of `--canon` | Canon commit, branch or tag to vendor |
| `--canon <DIR>` | None (uses the mirror from `canon fetch`) | Local clone of the canon to read instead of the mirror |
| `--mirrors <DIR>` | None (asks the canon's URL) | Confirm the commit in the mirrors `canon fetch` filled in `DIR`, such as `~/.canon/canons`; see [Without a network](#without-a-network) |
| `--dry-run` | Off | Print what the sync would bring and write nothing in the repository; see [Previewing a sync](#previewing-a-sync) |
| `--dir <DIR>` | `.` | Repository root containing `canon.toml` |

`sync` never updates a mirror's refs; only `canon fetch` does. Its publication check may add objects to a mirror (see above). Without a mirror (and without `--canon`), it fails with `canon_not_fetched`.

It writes the files listed in [format.md §7](../format.md#7-an-adopters-vendored-copy) and rewrites the managed block in `[adopt] instruction_file` (default `AGENTS.md`; a symlink is followed and kept). Before writing new files, it removes the files and directories it owns and no longer vendors. Under `[adopt] path`, it also removes whatever stands where a vendored path must go, whether or not it owns it: a file where a directory goes, or a directory, **with all its contents**, where a file goes.

Unchanged files are not rewritten, while a file whose executable mode changed is rewritten, so repeating `sync` at the same commit, with the same `canon` version and an unchanged repository, changes nothing.

With a format 2 canon, `sync` also:

- Copies the vocabulary and active principles even when `[adopt] standards` is empty.
- Generates each standard's index and includes every subgroup in the vendored copy.
- Names the effective profile and links to the principles in the managed block.
- Removes any retired standard from `[adopt] standards` — including a reissued number when your pin is at or below its `until` version — and reports each rule's destination in `retirements`. With no pin for a reissued number, the id names its new holder.

A script's bytes can change with no version change, and an adopter approves canon code by merging a sync, so the warnings name each script that differs. Treat a sync diff like a dependency bump. `sync` prints warnings for each changelog entry between the old and new pins, each added, changed or removed check script, each `[[adopt.deviation]]` whose rule changed after the version it cites, and each removed retired standard. The MCP tool returns these facts in the fields below.

After reviewing the diff, run `sh docs/standards/check.sh` (or your configured `<path>/check.sh`); [format.md §7](../format.md#7-an-adopters-vendored-copy) describes what it checks and how it exits.

### Previewing a sync

`canon sync --dry-run` (`dry_run: true` in the MCP tool) shows which rules a sync brings and which of them need a decision, before anything is written. It takes the same `--to`, `--canon`, `--mirrors` and `--dir`, runs the same steps in the same order, the publication check included, and stops before the first write.

It writes nothing in the repository, runs no script of the canon, and is not [audited](#audit-log). Like a sync, its publication check may add objects to the mirror or `--canon` clone.

It refuses with the code `sync` would give for the same state, with two exceptions. It takes the repository lock shared, not exclusive, so a `check` that holds the lock at that moment refuses a `sync` (`concurrent_edit`) and not a preview. As it is not audited, it never fails with `audit_start_failed`.

It prints text in two groups. **Needs a decision** has one line for each of these:

| Case | Why |
|---|---|
| A rule that is new, changed or newly in force, that applies here, and that no script fully checks | Compare the repository with it |
| A `[[adopt.deviation]]` whose rule changed after the version it cites | Read the deviation again |
| A declared standard that a format 2 canon retired | Its rules moved or ended; the line says where each went |

A rule and a deviation from it are separate decisions, so such a rule can have two lines. A deviation from a rule of a retired standard has no line of its own; the standard's line says where the rule went.

**Comes along** gives a count and the lines for the rest:

- each vendored standard: the version it moves from and to, or that it is newly vendored;
- each changelog entry between the old and new pins;
- new and changed rules that a script checks, and those that do not apply here;
- editorial changes and retired rules;
- check scripts added, changed or removed;
- the files written and removed.

The files are those under `[adopt] path`; the managed block and, when a retired standard is removed, `canon.toml` are edited besides.

A rule *applies here* as in [`canon resolve`](resolve.md): in format 2, the standard's common part and the rule's own part are active or deprecated, match the profile in effect and are not declined. In format 1 every rule applies.

A script *fully checks* a rule whose `check` in `rules.toml` is `portable` when its `script` is a `checks/<name>.sh` or `checks/<name>.py` file the canon holds. When it does not:

- **In format 1,** a portable rule whose script does not meet that needs a decision, as a rule with no script does. A script whose name starts with a dot checks nothing, because the generated `check.sh` finds scripts by a glob that skips it.
- **In format 2,** a live rule of a part that applies here with such a script makes the canon refused as `canon_invalid` before the preview. Format 2 lists each script by its path.

A `local` rule needs a decision even when it is not `partial`, because the gate is your repository's own.

The rules come from comparing the vendored copy's `rules.toml` and rule text with the new ones, each rule once:

| `change` | Meaning |
|---|---|
| `new` | In force now, under a number the old copy had no live rule for; every rule of a newly vendored standard |
| `changed` | Its meaning changed: `rules.toml` dates its last normative change after the old pin. [Without that date](#when-a-change-has-no-date), any difference in its text counts |
| `now_applies` | Its meaning is the same, but the canon made its part apply here, such as by taking a subgroup out of draft |
| `editorial` | Its text changed and its meaning did not; it never needs a decision |
| `retired` | It was in force in the old copy and is retired or absent in the new one |

A rule added and retired between the two pins was never in force here and is not listed.

#### When a change has no date

A rule whose text differs counts as `changed` when the new copy has no facts for the rule, when there is no old pin, or when the sync goes back to an earlier version.

### Sync output

With `--json`, `sync` returns one object, the same with and without `--dry-run`. In a dry run each field says what a sync would do:

| Field | Value |
|---|---|
| `dry_run` | `true` with `--dry-run`, when nothing was written; otherwise `false` |
| `root` | Repository root, as given |
| `url` | Declared canon URL |
| `name` | Canon name from `[canon]` |
| `commit` | Full canon commit id vendored |
| `fetched` | With `--mirrors`, when `canon fetch` last filled the mirror that confirmed the commit (RFC 3339); otherwise `null` |
| `path` | Vendored directory relative to root |
| `instruction_file` | Instruction file holding the managed block (symlinks followed) |
| `standards` | Array of `{"id", "version", "from"}` (`from` is `null` if newly vendored) |
| `retirements` | Removed retired ids and rule destinations; omitted when empty. In a dry run the id's line starts `would remove`, not `removed` |
| `removed` | Paths removed relative to root |
| `written` | Count of files written under `path` |
| `written_files` | Those files, relative to root |
| `changelog` | Array of `{"id", "version", "text"}` entries between old and new pins |
| `scripts` | Array of `{"path", "change"}` (`"added"`, `"changed"` or `"removed"`), one per [check script](#check-scripts-in-the-output) whose bytes differ between the old pin and the new |
| `deviations` | Array of `{"rule", "decision", "version"}` needing re-review |
| `rules` | Array of `{"rule", "change", "level", "check", "needs_decision", "reason"}` by standard and rule number ([its fields](#rules-in-the-output)) |

`needs_decision` covers rules only: every entry of `deviations`, and every standard in `retirements`, needs a decision too.

#### Check scripts in the output

`scripts` covers each `.sh` or `.py` file directly under a standard's `checks/`. The array is empty, and no warning prints, when no script differs.

#### Rules in the output

| Field of a `rules` entry | Value |
|---|---|
| `rule` | `STD-nn §Rn` |
| `change` | A value from [Previewing a sync](#previewing-a-sync) |
| `level` | The strongest of `MUST`, `SHOULD` and `MAY` in the rule's text outside code; `null` when it has none |
| `check` | `portable`, `local` or `review`; `null` when `rules.toml` does not say |
| `needs_decision` | Whether the rule needs a decision |
| `reason` | One line on why it does or does not need a decision |

## Publication check and worktree locking

### Confirming the commit is published

`sync` never writes a `canon.lock` that pins a commit absent from `[adopt] canon`. This check runs after `sync` has read the canon and computed every output file, so declaration, mirror, canon and working-tree refusals come first. It runs before `sync` takes the repository lock or writes to your working tree.

It asks the `[adopt] canon` URL whether the commit is advertised by a branch (`refs/heads/*`) or tag (`refs/tags/*`), or is an ancestor of one. A commit reachable only from another ref, such as a pull request ref, is not accepted.

The check runs `git` with your git configuration and the same allow-listed environment as `fetch`, under a 300-second deadline per call. It runs `git ls-remote`. When the commit is not itself an advertised tip and the mirror or `--canon` clone lacks one, it fetches those refs' objects without writing any ref, tag or `FETCH_HEAD`.

This check applies with `--canon` and `--to` as well, so an unpushed commit in a local canon clone is refused. With `--mirrors`, `sync` asks no URL, so this check does not run (see [Without a network](#without-a-network)).

With `--canon` and no `--mirrors`, a local path URL is read like any other URL, and a relative one resolves from the `--canon` directory. Without `--canon`, the mirror refuses unsupported URL forms earlier as `canon_url_unsupported`. A remote helper (`<helper>::`, where `::` appears before any `/` or `[`) is never read.

| Outcome | Code | Effect on adopter and clone |
|---|---|---|
| Commit not on any branch or tag | `canon_commit_unpublished` | Writes nothing to adopter; clone refs unchanged (objects may be fetched); names commit and advises landing it in the canon first |
| Shallow clone cannot prove reachability | `shallow_clone` | Writes nothing to adopter; clone refs unchanged (objects may be fetched); run `git fetch --unshallow` or pass a full clone |
| Source URL unreadable or timed out | `canon_source_unreadable` | Writes nothing to adopter (objects may be fetched); covers network, access, missing repo, deadline |

A commit that an advertised branch or tag reaches is accepted from a shallow clone too.

#### Without a network

With `--mirrors <DIR>`, `sync` asks no URL, with or without `--canon`. It finds the mirror of `[adopt] canon` in `DIR` and accepts the commit only if one of the source's branches or tags reached it at the last `canon fetch`. It only reads `DIR`. The refs of the `--canon` clone are never used for this; with `--canon`, the commit is still read from that clone.

| Outcome | Code |
|---|---|
| `[adopt] canon` is a local path, `file://` URL or remote helper, which no mirror holds (with `--canon`, a remote helper is `canon_url_invalid`) | `canon_url_unsupported` |
| No mirror of the canon in `DIR`, or one that does not say when it was fetched, such as one an older `canon` fetched | `canon_not_fetched` |
| The mirror's `remote.origin.url` is not `[adopt] canon` | `mirror_mismatch` |
| No branch or tag reached the commit at the last fetch | `canon_commit_not_fetched` |
| A shallow mirror cannot prove reachability; the refusal names the mirror. Remove that directory and run `canon fetch`, which clones it whole unless the source is itself shallow; complete such a source first | `shallow_clone` |

A commit the source has since withdrawn is accepted until the next `canon fetch`; `fetched` in the output says how old the answer is. Point `--mirrors` only at a directory you fetch into yourself: whoever can write it can vouch for any commit.

The managed block gives agents the same rule: `"If a vendored standards file is wrong, attach a patch for the canon to the task and stop; never sync from a local canon clone."` Use [canon status](status.md) to audit pins already written.

### Sync worktree lock

Before reading the canon or checking the source URL, `sync` stamps what it will touch without holding a lock: `canon.toml`, the vendored directory and the instruction file (recording each entry's kind, size and change identity).

After computing every output file and passing the publication check, `sync` takes a nonblocking exclusive advisory lock on the repository directory (shared across all data directories). It writes only when the lock is free and neither `canon.toml` nor any stamped entry changed since observation. With `--dry-run` it takes the lock shared, makes the same comparison and stops there.

If the lock is busy or anything stamped changed, `sync` fails with `concurrent_edit` and writes nothing; run it again once the other operation finishes. On Linux, `sync`'s lock-busy error includes one shared or exclusive holder's process ID when the kernel exposes it; that identity is diagnostic and may be unavailable or change as the lock releases.

An editor that ignores the lock can still change the instruction file, or `canon.toml` when a retired standard is being removed, after that comparison. `sync` then does not overwrite the edit and fails with `concurrent_edit`, but it has already written the vendored files, although the error says nothing was written. Review the diff and run `sync` again.

Because `canon check` holds the lock shared only while reading and stamping, a `sync` can write while `check.sh` is running, and that `check` is then refused with `concurrent_edit`.

## Audit log

Each `adopt` (except `--list`), `fetch` and `sync` (except `--dry-run`) writes two lines to `audit.jsonl` in the [data directory](settings.md): a `started` line before running and an `outcome` line after finishing, sharing one id.

If the `started` line cannot be written, the command runs nothing and fails with `audit_start_failed`. If the `outcome` line cannot be written, the command has already run, succeeds or fails on its own, and prints a warning on stderr after its output. For the MCP tools, see [errors, warnings and auditing](mcp.md#errors-warnings-and-auditing).

## Sync refusal codes

Every refusal below leaves your repository unchanged, except a `concurrent_edit` raised during the writes ([Sync worktree lock](#sync-worktree-lock)). For publication-check failures, `git` may still have fetched source objects into the mirror or `--canon` clone without changing its refs.

| Code | Exit | Cause |
|---|---|---|
| Lint code (`adopt_not_declared`, `config_invalid`, etc.) | 1 | `[adopt]` declaration is missing or rejected by `canon lint` |
| `canon_not_fetched` | 1 | No mirror exists for `[adopt] canon` and `--canon` was not passed, or `--mirrors` holds none that says when it was fetched |
| `canon_url_unsupported` | 2 | Mirror URL is not `https://`, `ssh://`, `git://` or `[user@]host:path` |
| `canon_url_invalid` | 2 | Invalid URL, embedded credentials, escaped authority, remote helper with `--canon`, or no mirror directory name |
| `mirror_mismatch` | 1 | Mirror has no single `remote.origin.url` matching `[adopt] canon` (missing, multiple entries, or a different URL) |
| `canon_invalid` | 1 | Canon commit lacks `canon.toml`, `[canon]` or its standards directory, or holds a standard or format 2 vocabulary that cannot be read |
| `rev_unknown` | 1 | `--to` names no commit, or the mirror has no default branch and `--to` was not passed |
| `rev_invalid` | 1 | `--to` is empty or starts with `-` |
| `format_unsupported` | 1 | Canon, adopter `[adopt] format`, or `canon.lock` uses a format this tool does not read |
| `standard_unknown` | 1 | A declared standard id does not exist at the selected canon commit |
| `standard_retired` | 1 | Format 1 canon retired the standard (names its successor or says it has none) |
| `standard_ambiguous` | 1 | More than one directory in the canon matches the standard id |
| `config_invalid` | 1 | `[adopt] instruction_file` overlaps a vendored file, directly or through a symlink |
| `block_malformed` | 1 | Instruction file has malformed managed-block markers or is not UTF-8 |
| `vendored_link` | 1 | A symlink, special file or unsafe name sits where `sync` writes or removes |
| `path_outside_root` | 1 | A canon file name is not plain, such as one holding a control character, or the instruction file's link leaves the repository |
| `path_link` | 1 | `canon.toml` or `[adopt] path` is a symbolic link, or a directory above `[adopt] path` or the instruction file is one |
| `canon_commit_not_fetched` | 1 | With `--mirrors`, no branch or tag of `[adopt] canon` reached the commit at the last `canon fetch` |
| `canon_commit_unpublished` | 1 | Commit is not on any branch or tag of `[adopt] canon` |
| `shallow_clone` | 1 | Shallow canon clone, or with `--mirrors` the shallow mirror it names, cannot confirm an advertised branch or tag reaches the commit |
| `canon_source_unreadable` | 1 | `[adopt] canon` could not be reached or read to verify the commit |
| `concurrent_edit` | 1 | Repository lock is held, `canon.toml` changed, or stamped paths changed |
| `audit_start_failed` | 1 | Could not write the `started` line to `audit.jsonl`; not for `--dry-run` |
