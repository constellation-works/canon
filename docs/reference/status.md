---
type: guide
summary: Command reference for canon status, reporting adopter pins, integrity, upkeep cadence, inbox counts and markdown status reports.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Status

```sh
canon status --clones ..
canon status --clones .. --json | jq '.adopters[] | select(.state == "unread")'
```

`status` reads the canon at one commit (`--rev`, default `HEAD`) and each
`[[canon.adopter]]` from its clone `<clones>/<name>`, from git objects, at
`origin/<branch>`, or `origin/HEAD` with no branch. Where the clones are is
the machine's, not the canon's, so it is a flag and not a key in
`canon.toml`; without `--clones` no adopter is read. It fetches nothing,
runs nothing and, without `--report`, writes nothing; each adopter is as of its
clone's last fetch, and its `ref` and `fetched` (RFC 3339 UTC, the ref's newest
reflog entry's time, so a no-op fetch leaves it unchanged; `null` when unknown,
including when that entry set a different commit than the one read) say what
was compared and when it last moved. It exits 0 whatever it finds, an
adopter it cannot read included; `--json` and `jq` select what to act
on. It fails only when the canon cannot be read: no `canon.toml` or
no `[canon]` at the commit (`canon_not_found`), a declaration `lint`
rejects (its code), or an unknown `--rev` (`rev_unknown`).

`--report <DIR>` writes `STD-nn.md` for each standard and `matrix.md` to
the selected directory. The pages describe lifecycle, subgroups, adopter
pins and distances, declines, deviations and contested rules from the same
reading. A rule is contested when waivers in two or more adopters are not
copies of one another; a deviation with `from` counts with the decision it
copies, as one. A report directory inside a standard is refused as
`report_inside_standard`. Report generation is audited; a plain status read
is not. The owner chooses where to keep and commit snapshots.

The table has one row per adopter and pin: `ADOPTER STANDARD PINNED
CANON DISTANCE INTEGRITY BLOCK PUBLISHED`. The notice gives the commit, the lint's
counts, how many adopters were read, whether an upkeep pass is due, and the
canon's unresolved inbox items. With `--json`, the result is `{"dir",
"commit", "lint", "standards", "adopters", "upkeep", "inbox"}`:

- `lint` is `{"ok", "error_count", "warning_count"}`; `canon lint --rev`
  lists the problems. Each standard is `{"id", "version", "tree"}`.
- Each adopter is `{"name", "clone", "ref", "commit", "fetched", "state",
  "reason", "error", "detail", "lock", "locked_commit", "published", "pins",
  "integrity", "block"}`. `state` is `read` or
  `unread`; `reason` says why one is unread: `no_clones` (no
  `--clones`), `not_cloned` (no repository at `<clones>/<name>`),
  `ref_unavailable` (no commit at the ref), `not_adopting` (no
  `canon.toml` at the ref, one that does not parse, or one with no
  `[adopt]`) or `unreadable`, with the reader's code in `error`: a name
  that is not one plain path segment (`adopter_name_invalid`; `/`, `\`
  and `:` are refused), an `[adopt] path` outside the repository
  (`path_outside_root`), a `canon.toml` past the size cap, or `git`
  failing; or `format_unsupported` when the clone's `canon.toml` or
  `canon.lock` is of a format this tool does not read, with `detail` naming
  the file, the format found and the format read (the adopter is not read
  from other data, and the sentence also goes to stderr as a warning;
  `detail` is `null` otherwise). `lock` says whether the copy has a
  `canon.lock`, and `locked_commit` is the canon commit it pins.
- `published` is the audit of that pin: `true` when the commit is
  reachable from one of the canon repository's `refs/remotes/origin/*`,
  `false` when it is not, such as a pin synced from a commit that was never
  pushed, and `null` for an unread adopter, a copy with no `canon.lock`, a
  pin `git` cannot check, when the canon repository has no `origin`
  remote-tracking ref, or when it is a shallow clone and no such ref reaches
  the commit in the history it holds (a graft may cut off the ancestry that
  would; a pin a ref does reach is still `true`). It reads the canon repository's refs as of its last fetch
  and never uses the network, so fetch the canon repository first (`git
  fetch origin`) for a current audit: a commit pushed since reads `false`
  until then. The audit does not check tags: a commit published only by a tag
  also reads `false`. Check the source, including tags, before concluding a
  pin is unpublished. Each adopter whose `published` is `false` is also a warning on
  stderr naming the commit, and its `PUBLISHED` cell is `no`; the Orbit
  plugin's `canon.status` lists them as `unpublished`. A `canon.toml` in
  DIR itself with an `[adopt] format` this tool does not read fails the
  command with `format_unsupported`.
- Each pin is `{"id", "pinned", "current", "behind", "distance"}`:
  `current` is the canon's version, and `behind` that less the pinned
  one. `distance` is the measure `check` reports: `current`, `behind`,
  `editorial` (the same version with other bytes: the lock's tree id
  differs from the canon's, or the lock records none), `ahead`, `missing`
  (no such standard in the canon) or `unreadable` (no version this tool
  reads: a positive integer with no leading zero, so `03` is unreadable).
  Without a lock, the pins come from each standard's frontmatter, and an
  equal version reads `current`.
- In format 2, `inapplicable` means the canon has a later version whose changes leave
  this adopter's binding rules and principles unchanged. The adopter's `findings` list
  includes `decline_due` for a decline that needs review and `debt_due` for an expired debt.
  Supply a confirmed closed task with `--closed-task <ID>`, repeating the flag for more
  tasks. Date-based debts use today's UTC date. The caller supplies tracker state so
  status can run offline. `principles_distance` reports the active principles' distance.
- `integrity` is what the copy's `check.sh` would say, from git objects:
  `{"state", "paths", "paths_omitted"}`, `state` being `ok`, `tampered`
  (a file differs from `SHA256SUMS`, is unlisted or is missing, or the
  instruction file has no matching block), `not_checked` (neither `SHA256SUMS` nor
  `check.sh`) or `legacy_layout`. `paths` lists the first 20 failing
  paths. Each line of `SHA256SUMS` is verified, a path listed twice
  included; a line that is not 64 hex digits lists its file without
  verifying it, as `sha256sum -c` skips it. A file in the copy past the
  size cap, or whose name is not plain, is a failing path. Two cases are
  stricter than `check.sh`: git objects cannot follow a link, so a link or
  a submodule in the copy always fails, and a `SHA256SUMS` with CRLF line
  endings reads as listed here where the script finds its files
  unlisted. `block` says whether the instruction file, a link followed
  inside the repository and read as bytes, holds the managed block as the
  vendored `check.sh` reads it: with the markers that script names (the
  current ones, or the umbrella's in its older script), the first begin
  line, then the first end line after it. New generated scripts also bind those
  block bytes to the digest embedded in the script; older scripts check markers only.
- `upkeep` is `{"every", "changes", "due", "since", "unknown"}`: `since`
  is the last commit that changed `<path>/UPKEEP.md` (one that deletes it
  counts as a pass), and `changes` is the sum of the standards' version
  bumps since then (a standard added since counts its whole version);
  with no such commit, every version counts. A pass is `due` once
  `changes` reaches `[canon.upkeep] every`; with no `[canon.upkeep]`,
  `every` and `due` are `null`. In a shallow clone the history stops at
  the graft, so `changes` and `due` are `null` and `unknown` is
  `shallow_clone`.
- `inbox` is `{"gap", "miss", "correction", "oldest", "bad", "error"}`:
  the canon's unresolved items ([Inbox](inbox.md): open and drafted) by
  kind, the one filed first as `{"id", "kind", "filed"}` (`null` when
  none), and the bad rows of any canon, from the built-in store or the
  command. With the built-in store, a store that does not exist reads as
  empty and is not created. An inbox that cannot be read leaves the counts
  `null` with its code in `error`, and the rest of the reading stands.
