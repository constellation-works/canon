---
type: guide
summary: Command reference for canon adopt, canon fetch and canon sync, declaring adopted standards, mirroring a canon and vendoring pinned copies.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Adopt, fetch and sync

## Adopt

```sh
canon adopt STD-03 --canon-url https://example.invalid/canon
canon adopt STD-04 --dir .
canon adopt --remove STD-03 STD-04
```

`adopt <STD-nn>...` adds standards to the set this repository declares in
`[adopt] standards` of `canon.toml` in `--dir` (default `.`); with
`--remove`, it drops them. It vendors nothing: `canon sync` does that. All
the ids change or none do. Only the list's bytes change: an id is appended
after the last element, and a removed one goes with its comma, so comments,
order and layout everywhere else are kept, comments inside the list
included. The new text is read back before it is written, and replaces
`canon.toml` whole (staged and renamed, keeping its mode). Each `adopt` makes a
nonblocking attempt to take an exclusive lock on the repository directory
before it reads `canon.toml`, and holds the lock through the write. It fails
immediately with `concurrent_edit` if that attempt finds the lock held.
Holders can include another `adopt` on the same repository (even when the
operations use different Canon data directories), a `sync` while it compares
and writes (it reads the canon without the lock), or a `check` during its
locked pin recheck and stamp, before or after `check.sh` runs; the script
itself runs without the lock. A `check` reads `canon.toml` and measures its
pins before taking a shared repository lock, so the pin measurement holds no
repository lock. If `adopt` overlaps that measurement, command start time
alone does not determine the outcome: `check` can acquire its shared lock
before `adopt` makes its exclusive attempt. The check then rechecks
`canon.lock`, which `adopt` does not change, and, for a format 2 lock,
compares `canon.toml` with the bytes it measured from. An `adopt` that writes
`canon.toml` while `check.sh` runs makes that check refuse with
`concurrent_edit` once the script ends.
A final byte check before rename also returns `concurrent_edit` if it
detects an outside edit. Run the command again after the edit completes.

When `canon.toml` has no `[adopt]` table, or there is no `canon.toml`,
`--canon-url <URL>` starts one at the end of the file with the canon's
repository URL (when `[adopt]` is there, `--canon-url` changes nothing);
without it, an addition fails with `adopt_not_declared`. A `--remove` with no
`[adopt]` table fails with `standard_not_adopted` instead, since no id is
declared. It refuses, writing nothing, an id that is not `STD-nn`
(`standard_invalid`, exit 2), one already declared or named twice
(`standard_duplicate`), and, with `--remove`, one not declared
(`standard_not_adopted`). A `canon.toml`
that does not parse is refused with its lint code, and a link at
`canon.toml` with `path_link`. With `--json`, the result is
`{"root", "change", "ids", "standards"}`, `standards` being the declared set
afterwards. Each `adopt` writes two audit lines to `audit.jsonl` in the data
directory: a `started` line before it runs and an `outcome` line after it
finishes, sharing one id. If the `started` line cannot be written,
`adopt` runs nothing and fails with `audit_start_failed`. If the `outcome`
line cannot be written, `adopt` has already run and succeeds or fails on its
own, then prints a warning on stderr after its output. Run `canon lint` next:
in an adopter it validates the declaration (format.md §2.2) and, for a format 1 record, does not read the vendored copy.
`adopt` checks an id's form only. `canon sync` resolves each id at the commit it vendors (the
mirror's `origin/HEAD`, `HEAD` of `--canon <dir>`, or `--to`) and refuses one that names no
standard there (`standard_unknown`) or one the canon retired (`standard_retired`),
writing nothing. `canon check` verifies the vendored copy's
integrity by running its `check.sh`.

The MCP `adopt` tool also rejects an empty `ids` list (`adopt_ids_empty`) and
`remove: true` together with a non-null `canon_url`
(`adopt_remove_canon_url_conflict`), before writing `canon.toml`.

## Fetch and sync

```sh
canon fetch
canon sync
canon sync --canon . --to HEAD --json
```

`fetch` clones the canon `[adopt] canon` names into the data directory's
`canons/`, as a clone with no checkout named after the URL and a short hash
of it, or brings that clone up to date. The URL must be `https://`,
`ssh://`, `git://` or the ssh form `host:path`, whose host may be a bracketed IPv6
address such as `[::1]`: a local path, `file://` or a remote helper is refused
(`canon_url_unsupported`, exit 2); read a local
clone with `canon sync --canon <dir>` instead. A mirror whose `remote.origin.url` is not the
declared URL is refused by `fetch` and `sync` (`mirror_mismatch`). It is
the only command that fills or updates a mirror (`sync` asks the canon's URL
whether it has the commit to pin, below, and that may add objects to a
checkout without changing its refs): its `git`
runs with your own git configuration and an allow-listed environment
(`PATH`, `HOME`, the ssh agent, the proxies and the certificate variables),
so your credential helpers and ssh keys apply. With `--json`, the result is
`{"url", "mirror", "cloned", "commit"}`, `commit` being the commit a sync
now vendors by default. The default is the remote's `HEAD`: a symbolic one,
or a detached one at the tip of exactly one branch, which Git infers. When
the remote has none (empty, unborn or dangling, or detached at no branch tip
or at several), both the initial fetch and later updates succeed with
`commit: null`; an earlier default is cleared until the remote has one again.
Transport failures still fail the fetch.
During an initial fetch the mirror is unavailable to sync until default
discovery completes; an interrupted first fetch remains unavailable.

`sync` makes the directory `[adopt] path` names (default `docs/standards`)
equal to the declaration at one canon commit: the mirror's `origin/HEAD`,
or with `--canon <dir>` that local clone's `HEAD`, or the commit `--to`
names in either. It reads the canon from git objects, never a working tree,
so an uncommitted edit in the canon is never vendored, and it never
fetches a mirror: without a mirror it fails with `canon_not_fetched`. It writes the
files format.md §7 lists, rewrites the managed block in
`[adopt] instruction_file` (default `AGENTS.md`, a link followed and kept),
and removes only what it owns and no longer vendors, before it writes, so a
file that became a directory, or back, is replaced. Unchanged files are not
rewritten, and a file whose mode changed is written anew, so a second run
changes nothing. Nothing from the canon runs.

With a format 2 canon, sync copies the vocabulary and active principles even for an
empty adoption list. It generates each standard's index and includes every subgroup in the
copy. The managed block names the effective profile and links to the principles. For
a retired standard (including a reissued number when the adopter's pin is at or below its
`until` version), sync removes the id from the declaration and reports the destination
of each rule in `retirements`.

A sync is a diff to review like a dependency bump. It prints, as warnings,
each changelog entry between the old pin and the new one, each check script
added or changed, and each `[[adopt.deviation]]` whose rule changed after
the version it cites. With `--json`, the result is `{"root", "url",
"name", "commit", "path", "instruction_file", "standards", "removed",
"written", "changelog", "scripts", "deviations"}`, each standard as
`{"id", "version", "from"}`. Each `fetch` and `sync` writes two audit lines
to `audit.jsonl` in the data directory: a `started` line before it runs and
an `outcome` line after it finishes, sharing one id. If the `started` line
cannot be written, the command runs nothing and fails with
`audit_start_failed`. If the `outcome` line cannot be written, the command
has already run and succeeds or fails on its own, then prints a warning on
stderr after its output.

`sync` refuses, writing nothing: a declaration `canon lint` rejects (its
code), a format 1 retired standard (`standard_retired`, naming its successor or saying
it has none), a standard the canon does not have (`standard_unknown`) or has twice
(`standard_ambiguous`), a canon commit with no `canon.toml` or `[canon]`, or
a standard the format cannot read (`canon_invalid`), a canon in a format
this tool does not read, or an adopter's `canon.toml` (`[adopt] format`) or
`canon.lock` of one (`format_unsupported`), an instruction file whose
block markers are malformed (`block_malformed`), an `[adopt] instruction_file`
that names a vendored file, directly or through a link (`config_invalid`),
a link, a special file or
an unsafe name where it writes or removes (`vendored_link`), a canon URL
that is not https, ssh or git (`canon_url_unsupported`), a mirror cloned
from another URL (`mirror_mismatch`), a canon file name that is
not plain, such as one holding a control character (`path_outside_root`),
a `canon.toml` changed while it ran, and another operation holds the worktree lock
(`concurrent_edit`: a sync stamps what it writes, `canon.toml`, the vendored
directory and the instruction file, by each entry's kind, size and change
identity, then reads the canon and asks its source without a lock; it then
takes an exclusive advisory lock on the repository directory, even across
different data directories, and writes only when the lock is free and nothing
it stamped changed since, so overlapping syncs never mix pins; a check takes
the lock shared only to read and stamp, so a sync may write while `check.sh`
runs, and that check is then refused; the refused sync writes nothing, run it
again once the other finishes). On Linux the error includes one shared or exclusive holder's process
ID when the kernel exposes it; the identity is diagnostic and can be unavailable or change as
the lock is released. Then run `sh docs/standards/check.sh`:
format.md §7 says what it checks and how it exits.

A sync never writes a `canon.lock` that pins a commit the canon's declared
URL does not have. After the refusals above are checked, except
`concurrent_edit`, which sync checks once it holds the worktree lock, and
before it takes that lock or writes anything, sync asks the `[adopt] canon`
URL whether the commit is on it: one of the commits its branches
(`refs/heads/*`) or tags (`refs/tags/*`) advertise, or an ancestor of one; a
commit only on another ref, such as a pull request's, is not. Its `git` runs
as `fetch`'s does, with your own git configuration and the allow-listed
environment, so your credentials apply, under a 300-second deadline per call.
It lists those refs with `git ls-remote`, and when the repository it reads
(the mirror, or the `--canon` clone) lacks an advertised tip, it first fetches
those refs' objects into that repository, writing no ref, tag or
`FETCH_HEAD`. A local path URL is read like any other; a remote helper
(`<helper>::`, a `::` before any `/` or `[`) never is. The check applies with `--canon` and `--to` too, so
a commit made in a local clone of the canon and never pushed is refused,
writing nothing to the adopter (`canon_commit_unpublished`): the message names the commit
and says to land the change in the canon, then run `canon sync` again. The refusal
leaves the adopter and the clone's refs unchanged, but the check's fetch may have added
the source's objects to the mirror or the `--canon` clone. When
the repository read is a shallow clone and no advertised branch or tag
reaches the commit in the history it holds, a graft may have cut off the
ancestry that would, so sync cannot tell: it refuses with `shallow_clone`
instead, naming the commit and writing nothing to the adopter (the check's
fetch may still have added the source's objects to the mirror or the `--canon`
clone, without changing its refs); fetch the clone's whole
history (`git fetch --unshallow`) or pass a full clone. A commit an
advertised tip reaches is accepted from a shallow clone too. A URL
that cannot be read (no network, no access, no repository there, a deadline
passed, or a URL that is empty, starts with `-`, holds a control character or
names a remote helper) is a separate refusal that also writes nothing to the
adopter (the check may still have fetched objects as above) and
never passes (`canon_source_unreadable`). Without `--canon`, the mirror refuses an unsupported
form before this check, as `canon_url_unsupported`. The managed block tells an agent
the same: "If a vendored standards file is wrong, attach a patch for the canon
to the task and stop; never sync from a local canon clone." `canon status`
audits the pins already written (see [Status](status.md)).
