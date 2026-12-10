---
type: guide
summary: "The full command reference for canon: every command, output mode, data directory, environment variable, refusal code and exit status."
created_date: 2026-11-22
updated_date: 2026-12-10
---

# canon command reference

For day-to-day use start with the [guide](usage.md). This page is the full reference that error messages, help and tests point to.

Run `canon --help` for command groups and global flags, or add `--help`
after a command for its arguments and examples.

```sh
canon init my-rules team-canon
canon lint team-canon --json
```

The command line's behaviour is the cw-kit's (`cw-cli`), shared by every
constellation CLI. A command displays a table on a terminal and
tab-separated lines in a pipe, and writes only its result to stdout;
notices, warnings and errors go to stderr. A failure is an `error:` line,
followed by a `hint:` line when there is a known fix. With `--json`, a
result is one JSON document on one line of stdout, and a failure is one
object on stderr: `{"error": ..., "code": ..., "hint": ...}`, with `hint`
`null` when there is none. An ESC or other terminal control character in
stored text, DEL and the C1 controls (U+0080 to U+009F) included, is shown
as an escape (`\u{1b}`; `\u001b` in JSON and MCP output), never sent to the
terminal raw.

## Install

From a release, download `install.sh` from the
[GitHub release](https://github.com/constellation-works/canon/releases) and
run it with the release tag:

```sh
sh install.sh vX.Y.Z
```

It supports macOS, and Linux with glibc, on arm64 and x86_64. The Linux
binaries are GNU builds: they do not run on a musl system such as Alpine, so the
installer refuses one; build from source there. It downloads that release's
`canon-<target>` binary and its `.sha256`, refuses a binary whose SHA-256 does
not match, and installs `canon` in `$CANON_INSTALL_DIR`, default
`~/.local/bin`; put that directory on `PATH`. It never runs a downloaded
script, and it refuses an unsupported system or CPU, a tag that is not
`vMAJOR.MINOR.PATCH` and a destination that is a link or a directory.

From source, with a Rust toolchain and Cargo:

```sh
cargo install --git https://github.com/constellation-works/canon --locked canon
```

Contributors install from a checkout, which installs the checked-out code:

```sh
cargo install --path crates/canon --locked
```

`canon --version` prints the installed version and the commit it was built from: `canon 0.1.0 (a3f8e3f)`, with `-dirty` after the hash when the tree had changes. A build without git metadata (a crates tarball) prints `canon 0.1.0`. The MCP server reports the same text as its `serverInfo` version.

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

## Lint

```sh
canon lint
canon lint ../my-canon
canon lint --rev HEAD
canon lint --json | jq '.problems[] | select(.severity == "error")'
```

`lint` checks that a canon follows format 1 or 2 ([format.md](format.md)): it reads
`canon.toml` in the directory given (default `.`) and the standards under its
`path`, and prints one row per problem: the standard, `error`, `warning` or `note`, a
stable code (format.md §8, §9.9) and one line. A clean canon prints nothing on
stdout and a notice on stderr. Any error makes it exit 1 after the rows, with
`lint_failed`; a warning or a note does not. In format 2 it also lints `vocabulary.toml`,
`principles/`, each standard's subgroups and `INDEX.md`, and where retired ids are forwarded. In a repository whose `canon.toml` has `[adopt]`, `lint` also validates the declaration, under the standard `adopt`: each id in `standards`, `[adopt.binds]` and the keys of `[adopt.gates]` and `[[adopt.deviation]]` (format.md §8). A format 2 record is also checked against the files beside it: its profile keys against the vendored `vocabulary.toml`, each decision's path and anchor, and the vendored `check.sh`'s record of the profile and declines (format.md §9.7), and `canon.baseline` beside it for a malformed line, a repeated key and a rule with no deviation (format.md §7.1). With both tables, one report holds both. `--rev <REV>` reads the canon at that
commit from git objects instead of the working tree, so the directory must be
a repository's root; a revision that names no commit fails with `rev_unknown`
and a hint to pass one that exists or to commit first. With `--json`, the result is
`{"dir", "commit", "ok", "error_count", "warning_count", "standards", "problems"}`; a note counts in neither count.
A directory with no `canon.toml` fails with `canon_not_found`; a well-formed
`path` that names no directory beneath it is a `layout_missing` row, while an
unsafe `path` (a `.`, `..` or `.git` segment, an absolute path, empty, or a
control character) is a `config_invalid` row. A `canon.toml` that is not UTF-8 is a
`config_invalid` row and its standards are not read; a `.md` file or `rules.toml` that is not
UTF-8 is a `utf8_invalid` row. The canon's `foresight.toml`, beside its standards, is linted
too, under the standard `foresight.toml`: a malformed file is `foresight_invalid`, a `rule`
answer naming a rule the canon lacks is `foresight_rule_unknown` and one naming a retired rule
is `foresight_rule_retired` (format.md §6.1, §8). A stale `INDEX.md` is an `index_stale` row naming the first line that differs (its number, the line a fresh generation has and the line found; when the final newline is the only difference, the last line is named, with its line break marked as present or missing) and `canon reindex`, which rewrites it. `lint` reads only.
As an MCP tool, `lint` reads the directory it is given, relative to the
server's working directory, with the access of the user running it.

## Status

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
  the canon's unresolved items ([Inbox](#inbox): open and drafted) by
  kind, the one filed first as `{"id", "kind", "filed"}` (`null` when
  none), and the bad rows of any canon, from the built-in store or the
  command. With the built-in store, a store that does not exist reads as
  empty and is not created. An inbox that cannot be read leaves the counts
  `null` with its code in `error`, and the rest of the reading stands.

## Amend

```sh
canon amend --input change.json
canon amend ../my-canon --input add-rule.json --json
cat change.json | canon amend --input -
```

`amend [DIR] --input <FILE>` writes one change to one standard of the canon
in DIR (default `.`), which must be a git checkout's root. With
`--item <ID>` instead of `--input`, it writes the change drafted on that
inbox item ([Inbox](#inbox)), checked again against the canon, and the item
stays drafted: once the change lands, `inbox resolve <ID> --applied`
records it. An item with no draft is refused as `item_not_drafted`, a
resolved one as `item_closed`, one for a canon other than DIR's as
`item_other_canon`, and a draft holding a correction's quote as
`item_quote_in_draft`. The MCP tool takes the id as `item`. The change is a
JSON object in FILE, or on standard input for `-`; the MCP tool takes it
inline as `change`. `amend` writes every file the change touches in the
working tree in one call and commits nothing: review the diff, then commit
it. Either format takes `add`, `change`, `retire`, `merge` and `editorial`;
`create` writes format 1 only and is refused in format 2
(`format_unsupported`), and [In a format 2 canon](#in-a-format-2-canon)
lists the operations format 2 adds:

| `op` | Does | Needs |
|---|---|---|
| `create` | Format 1 only: a new standard from `_template/` at version 1, or with `from` a copy of another canon's format 1 standard | `slug`, `title`, `summary`, `changelog`, `rules`; with `from`, `changelog` |
| `add` | A new rule, numbered after every number the standard has used | `standard`, `expect_version`, `cluster` (when the standard has clusters), `text`, `why`, `check`, `kind`, `origin`, `changelog` |
| `change` | A rule's normative text, and any other part given | `standard`, `expect_version`, `rule`, `text`, `changelog` |
| `retire` | Retires a rule; its number is never reused | `standard`, `expect_version`, `rule`, `text` (the retired bullet's text), `changelog` |
| `merge` | `rule` takes new text; each rule in `absorbs` is retired into it, with `merged_into` | `standard`, `expect_version`, `rule`, `absorbs`, `text`, `changelog` |
| `editorial` | Wording, reasons, gates, exemplars, `binds` or `rules.toml` facts other than `kind` and `script`, without a version bump | `standard`, `expect_version`, `changelog`, and `rule` for a rule's part |

The fields:

- `standard` is `STD-nn` (for `create`, the id to take; when omitted the
  next id never used); `rule` is `Rn`; `expect_version` is the version
  at `HEAD`, refused as `version_conflict` when it is not (`create` takes
  none, or `0`; any other value is refused as `invalid_input`).
- `text` is the rule bullet's text; `why` its `why.md` reason (a new one
  for `add`, an addendum for `change`, a rewording for `editorial`);
  `check` its `checks.md` gate cell; `exemplar` its `exemplars.md` pointer.
- The `rules.toml` facts ([format.md](format.md) §4): `kind` (`portable`,
  `local` or `review`, written as `check`), `script`, `partial`, `origin`
  and `refs`. A new rule needs `origin` (`origin_required`) and `kind`
  (`check_required`); `refs` are cited in the changelog entry and in the
  rule's `why.md` entry: in a new reason when the change gives one, else in
  the entry already there. A rewording's reason also keeps the refs the rule
  already records, so it need not restate them. `retire` takes none of these
  facts: it keeps the rule's existing facts and refuses any explicit `kind`,
  `script`, `partial`, `origin` or `refs` as `invalid_input`, writing
  nothing. On `add`, `change` or `merge`, a `kind`, changed or restated,
  drops the field the kind cannot hold (`script` unless the kind is
  `portable`, `partial` unless it is `local`). A `script` or `partial` the
  kind can hold is kept when the change omits it, and replaces what is there
  when the change gives it. On `add`, `change` or `merge`, an explicit
  `script` the kind cannot hold, or a `partial` of `true` it cannot hold, is
  refused: the kind is the change's, or the rule's current one when the
  change gives none. An `editorial` change cannot set `kind` or `script` at
  all because it does not bump the version; use `op: change` for a versioned
  amend. When lint rejects a fact combination as incompatible, the amend
  fails as `canon_invalid`, with the lint's problem, and writes nothing.
- `changelog` is the entry's text; `source`, when given, is cited in it as
  `(source: <source>)`.
- `binds` (`{"tags": [...], "globs": [...]}`) sets the frontmatter `binds`.
- For `create`: `slug`, `title`, `summary`, and optionally `intro`,
  `applies_to`, `tags`, `related` and `binds`; `rules` is a list of objects
  with `cluster`, `text`, `why`, `topic`, `check`, `kind`, `script`,
  `partial`, `origin`, `refs` and `exemplar`. `standard`, when given, is a
  canonical positive id through `STD-4294967295` (a larger id is refused as
  `invalid_input`; a retired id is refused as `standard_retired`, a taken one
  as `standard_exists`); when omitted the id is the next one never used,
  and once the largest id is used or retired the create is refused as
  `standard_ids_exhausted` (an unused lower id can still be named).
  `create` takes no `expect_version` (or `0`); a new standard starts at
  version 1.
- `absorbs` (`merge`) lists the rules, each `Rn` of the same standard,
  retired into `rule`. Each absorbed bullet reads `*Retired in vN.* Merged
  into Rn.`, its `checks.md` row `merged into Rn in vN`, and its
  `rules.toml` entry gains `merged_into`; its `why.md` entry stays. The
  surviving rule is changed as by `change`.
- `from` (`create`) is `{"canon", "rev", "standard"}`: the root of another
  canon's git checkout (relative to DIR unless absolute), a commit, branch
  or tag, and `STD-nn` there. `create` reads that standard from git
  objects at `rev` and copies it under the next free id (or, when given, the
  change's explicit `standard`) at version 1:
  every rule keeps its number, text and check, including literal standard IDs and
  historical citations, and becomes `seeded`, its
  one ref `<name>@<commit>` (the source's `[canon] name` and the commit's
  first 12 characters), cited in its `why.md` entry; the changelog is one
  `v1` entry ending `Seeded from <name>@<commit>.`; scripts a portable rule
  names keep their executable bit and run their original program unchanged.
  A wrapper remaps a source-ID `STD-nn §R<digits>` prefix at the start of a
  stdout line to the new ID, so predicates and other script literals remain
  unchanged. Such a line is treated as a finding even if it was ordinary output;
  unconventional finding labels are not remapped and require author review.
  A source script named `<name>.py` is refused as `invalid_input`, since the
  wrapper is `sh` and wraps `.sh` scripts only.
  Only that
  standard's directory is read, so the read caps apply to it alone. A rule retired there is copied retired, its bullet and
  `checks.md` row stamped `v1`, keeping its number and `merged_into`. `slug` (default: the source's), `title` and `summary`
  override; `rules`, `intro`, `applies_to`, `tags`, `related` and `binds`
  do not apply.

A normative change (`add`, `change`, `retire`, `merge`) bumps the version once per
commit: a second one before the first is committed joins the uncommitted
version, with one changelog entry, and the output's `pending` is `true`.
`editorial` keeps the version and adds an editorial changelog bullet.

`amend` builds the result in memory and lints it first. It refuses,
writing nothing, with `invalid_input` for a change it cannot read or
whose fields do not fit the op; `unknown_standard`, `unknown_rule` or
`unknown_cluster`; `rule_exists`, `rule_retired`, `rule_number_used` (an
explicit `rule` on `add` at or below the highest number the standard has
used), `standard_exists`, `standard_retired`, `standard_ids_exhausted` or
`slug_exists`; `merge_invalid` for a merge whose
rule or absorbed rules are not live rules of the standard, each named
once; `source_not_found` for a `from` canon, revision or standard that is
not there (a `canon` that is not a repository's root included), or a source
standard that is not format 1 (a file missing, an unreadable `rules.toml`),
while any other failure reading the source keeps its own code
(`file_too_large`, `git_failed`, …); `file_too_large` also for a created or
seeded file, wrapper included, past the per-file read cap, or one that takes the
standards directory past the tree cap. The latter names the standards root and
its aggregate byte limit, and a per-file refusal names the file.
Other refusals include `cluster_required`,
`rule_incomplete`, `origin_required` or `check_required`;
`version_conflict` or `pending_version_invalid`; `canon_invalid` when the
result would not lint clean (with each problem), or when it would leave a
`foresight.toml` answer citing a rule of the amended standard that is retired
or gone, the problem naming the question and the rule (a citation already
broken before the change is not held against it, nor is any other lint
finding outside the amended standard); `canon_not_found`,
`config_invalid` or `vendored_copy` for DIR's `canon.toml`;
`workspace_not_a_checkout`; `format_unsupported` for a `canon.toml` of a
format this canon does not know, for an op the canon's format does not have
([In a format 2 canon](#in-a-format-2-canon)); and `concurrent_edit` when another `amend` holds the canon or a
file it writes changed while it ran. An edit (`add`, `change`, `retire`, `merge` or `editorial`) also
refuses with `concurrent_edit` when a foresight answer it used for citation validation changed while it
ran: those answers are checked before standard files are written. A directory or a link at
`foresight.toml` is not an answers file: it neither refuses an edit nor is read. A `create`,
ordinary or with `from`, validates its citations against the answers too but does not recheck them
before writing, so a change to `foresight.toml` during it is not refused; a later `lint` reports any
citation it leaves broken. No
amendment overwrites the answers. A failure while writing puts back
every file it had written, so the tree is as it was; only when putting
back also fails does it exit with `rollback_failed`, naming the files that
may hold some of the change. A standard whose live rules pass its line in
`[canon.budget]` gets an `over_budget` warning, and the change is still written.
With `--json`, the result is `{"dir", "standard", "op", "rules",
"directory", "from_version", "to_version", "pending", "files", "warnings",
"follow_up", "others"}`; `others` lists each further standard the change
wrote, as `{"standard", "directory", "from_version", "to_version"}`, and is
empty for a change to one standard. Each `amend` writes two audit lines to `audit.jsonl` in the
data directory: a `started` line before it runs and an `outcome` line after
it finishes, sharing one id. If the `started` line cannot be written,
`amend` runs nothing and fails with `audit_start_failed`. If the `outcome` line
cannot be written, `amend` has already run and succeeds or fails on its own,
then prints a warning on stderr after its output.

### In a format 2 canon

A canon whose `canon.toml` says `format = 2` ([format.md](format.md) §9)
takes `add`, `change`, `retire`, `merge` and `editorial` as above, on the
part that holds the rule, and regenerates the standard's `INDEX.md` with
each change. `create`, and `upkeep`, still write format 1 and are refused
there as `format_unsupported`; the ops below are refused the same way in a
format 1 canon.

| `op` | Does | Needs | Version |
|---|---|---|---|
| `convert` | Makes a format 1 standard a format 2 one, split into parts along its own *Applies to* | `standard`, `expect_version`, `concern`, `changelog` | One bump |
| `place` | Moves a rule to another part or cluster of its standard | `standard`, `expect_version`, `rule`, `changelog`, and `subgroup` or `cluster` | A bump when the part changes |
| `transfer` | Retires a rule and adds it to another standard | `standard`, `expect_version`, `rule`, `to`, `changelog` | Both standards bump |
| `split` | `rule` keeps `text`; the rule in `rules` takes the rest under a new number | `standard`, `expect_version`, `rule`, `text`, `rules`, `changelog` | One bump |
| `subgroup` | Creates, activates, deprecates or retires a subgroup | `standard`, `expect_version`, `subgroup`, `action`, `changelog` | None |
| `status` | Moves a standard forward: `draft` to `active`, `active` to `deprecated` | `standard`, `expect_version`, `status`, `changelog` | None |
| `principle` | Adds, rewords, moves or retires a canon principle | `action`, `expect_version`, `changelog` | The principles bump |
| `retire-standard` | Retires a standard, recording where each of its rules went | `standard`, `expect_version`, `successors`, `changelog` | Each standard that receives a rule bumps |
| `renumber` | Gives standards new numbers, once in a canon's life | `map`, `changelog` | Each moved standard bumps once |

No op marks a rule `changed` unless its words or its part changed:
`convert`, `transfer`, `retire-standard` and `renumber` leave every
`changed` as it was, and no op ever gives out a number or an id that was
used before.

- `add` takes `subgroup`, a profile key of the vocabulary that is a
  subgroup of the standard, to add the rule to that part (default: the
  common part), and `realizes`, the rules of the standard (`Rn`) it carries
  out. A subgroup's part takes a `cluster` it does not have yet; the common
  part's clusters are the ones written by hand.
- `retire` takes `to`, a live canon principle (`CP-n`), for a rule that
  gives way to it: the bullet reads `*Retired in vN.* Gave way to CP-n.`
  and the rule's `rules.toml` table gains `moved_to`. `text` is then not
  needed.
- `add`, `change` and `retire` take `principle` in place of `rule` to write
  one of the standard's own principles: `next` or the next `Pn` on `add`, an
  existing `Pn` otherwise, with `text` (optional on `retire`) and, on `add`
  and `change`, `refines`, the canon principles it narrows. Each takes a
  version and writes the `[Pn]` table.
- `convert` sets `status` (`active`, or `draft` when the change says so) and
  `concern` in the frontmatter. It reads `## Applies to`: a list item that
  opens with a backticked profile key or alias of the vocabulary names the
  rules that profile holds, as rule numbers, ranges or backticked cluster
  headings. A profile that names every rule or none goes to `applies`; a
  rule one profile names moves, with its `why.md` entry and its `checks.md`
  row, into that profile's subgroup, created from the vocabulary. With no
  such wording only the frontmatter changes. `exemplars.md` and the words of
  *Applies to* stay as written. A standard that has a `status` or an
  `INDEX.md` is refused as `already_converted`; a `why.md` entry or a
  `checks.md` row shared by rules that part ways as `shared_entry`.
- `place` takes `subgroup` (a subgroup of the standard, or `common`),
  `cluster` and `realizes`. A move within one part is recorded as an
  editorial changelog bullet; a change that moves nothing is refused as
  `no_change`.
- `transfer` takes `to` (`STD-nn`) and, for the receiving standard,
  `cluster`, `subgroup` and `realizes`, and `text`, `why` and `check` when
  the rule's words, reason or gate cell change on the way. The rule leaves
  as `*Retired in vN.* Moved to STD-mm §Rk.` with `moved_to`, and arrives
  under the next number of `to` with `moved_from`, its origin, refs and
  check kind. A portable rule's script goes with it; if `to` already holds a
  script of that name, identical contents succeed while different contents
  are refused as `script_conflict`. `others` holds `to`.
- `split` takes the one new rule in `rules`, with the fields of a `create`
  rule; it needs `why`, `check`, `kind` and `origin`. The original is marked
  `changed`; the new rule records `split_from`.
- `subgroup` takes `action`: `create` (with optional `title`, `status`,
  `tags` and `binds`; the vocabulary's profile gives the defaults),
  `activate`, `deprecate` or `retire`. The key must be a profile of the
  vocabulary (`unknown_subgroup`); creating one that exists is
  `subgroup_exists`, retiring one that still holds a live rule
  `subgroup_not_empty`, and a move back `status_backward`.
- `status` takes `status` (`active` or `deprecated`) and, with
  `deprecated`, `successor` (`STD-nn`). A move back is `status_backward`;
  a standard without a `status` is `status_invalid`.
- `principle` takes `action`: `add` (`title`, `text`, optional `before` and
  `why`), `reword` (`principle`, and `title` or `text`), `move` (`principle`,
  optional `before`) or `retire` (`principle`, optional `replaced_by`, live
  principles). `expect_version` is the version of
  `principles/principles.md` at `HEAD`, `0` for a canon with none, whose
  first `add` creates the files. The result's `standard` is `principles`
  and its `rules` the id written. A new principle takes the id after the
  highest ever used (`principle_number_used` for any other); one that is not
  there is `unknown_principle`, a retired one `principle_retired`.
- `retire-standard` takes `successors`, a map from every `Rn` and `Pn` the
  standard ever defined to the rules or principles that took it over (an
  empty list for one that ended), `relocated`, a map from a number to where
  its text went, and `into`, the standard that takes over as a whole. A map
  that misses a number, or names one the standard never had, is refused as
  `rules_map_incomplete`. The standard's files move to
  `retired/<directory>/` under the standards path (`retired_exists` when
  that is taken), `[canon] retired` gains the entry, and each live rule
  named as a successor gains `moved_from`, its standard a version; `others`
  lists those standards.
- `renumber` takes `map`, old id to new (`{"STD-11": "STD-08"}`), `until`,
  a map from a reissued number to the last version it carried, for a number
  whose last text is not under `retired/`, and `clones`, the directory that
  holds the adopters' clones (relative to DIR unless absolute; default:
  none — omitting `clones` checks no adopters, and giving it reads each
  declared adopter from `<clones>/<name>` at `origin/<branch>` or
  `origin/HEAD`, as `status --clones` reads them). It writes
  `[canon.renumbering]` with the date and the map, renames each directory
  and rules file, rewrites the citations of the moved standards in the
  canon's own text (pinning an unversioned citation of a reissued number to
  its last version first), sets each moved standard's version above every
  version its new number carried, with a changelog entry, and records
  `until` on the retired entry of each reissued number. The result's
  `standard` is `canon`; `others` lists the moved standards. It is refused
  as `renumber_done` in a canon that has `[canon.renumbering]`,
  `renumber_taken` when a new number belongs to a live standard,
  `until_required` when a reissued number's last version is not known, and
  `renumber_blocked`, naming the first blocking adopter, standard id and file
  (no line number, plus how many more hits were found), while a readable
  adopter cites a number about to be given out without a version. Every
  adopter that cannot be read — including all declared adopters when
  `clones` is omitted — is named in `follow_up`.

## Reindex

```sh
canon reindex
canon reindex ../my-canon
canon reindex --standard STD-01
canon reindex --json | jq '.standards[] | select(.status == "written")'
```

`reindex [DIR] [--standard STD-nn]` rewrites the generated `INDEX.md` of a
format 2 canon from its current rules, without an `amend`: it bumps no
version, writes no changelog entry and commits nothing, since `INDEX.md`
is outside a standard's tree id (format.md §9.5). Use it when `lint`
reports `index_stale`. A change to the generator takes a new generator number,
so an index an older binary wrote is not reported; `reindex` brings it up to date. `DIR` is the canon's
root, default `.`, a git checkout with a commit at `HEAD`; `--standard`
takes one standard (`std-2` reads as `STD-02`), and without it every
standard is looked at. An `INDEX.md` is written when it is missing, does
not open with the generator line, or differs from a fresh generation; one
that already matches is not touched, one written by an older generator number
is rewritten, and one written by a newer number is left as it is, as `lint`
does not compare it. In a format 1
canon, which has no generated index, nothing is written.

Before writing, `reindex` lints the canon as it would then be and refuses
with `canon_invalid`, writing nothing, when a standard it looked at would
have an error the canon does not have now. A standard whose `rules.toml` is
missing or invalid is refused as `index_invalid`, an `INDEX.md` that is not a
regular file as `layout_invalid`, and a standard the canon lacks as
`unknown_standard`. It takes the lock `amend` takes, so a second `amend` or
`reindex` of the same canon meanwhile is refused as `concurrent_edit`; a file
that changed while the indexes were prepared is refused the same way, and a
failed write puts back what this run wrote. With `--json`, the result is
`{"dir", "standards", "files"}`: each standard as `{"id", "directory",
"status"}`, the status `written`, `current`, `left` (a newer generator's
file) or `none` (format 1), and `files` the paths written, relative to the
root. `reindex` is audited as `reindex`. As an MCP tool, `reindex` writes the
directory it is given, relative to the server's working directory, with the
access of the user running it.

## Foresight

```sh
canon foresight
canon foresight ../my-canon
canon foresight --json | jq '.questions[] | select(.answer == "unanswered")'
```

`foresight [DIR]` lists every foresight question the tool asks, in topic order (a question
merged into another is not listed), with the
canon's answer from the `foresight.toml` beside its standards (format.md §6.1): one row per
question with its id, the answer (`rule`, `not_applicable`, `accepted` or `unanswered`), the
rules or the reason, and the question. A notice on stderr counts the unanswered questions. It
exits 0 whatever is answered; a canon with no `foresight.toml` answers nothing. With `--json`,
the result is `{"dir", "questions", "answered", "unanswered"}`, each question
`{"id", "topic", "text", "answer", "rules", "reason"}`, with `rules` empty and `reason` `null`
where the answer has none. It reads the working tree only. A malformed `foresight.toml`, or
one that is a directory or a link, fails with `foresight_invalid` and lists nothing; a directory
with no `canon.toml`, or one whose `canon.toml` declares no `[canon]`, fails with
`canon_not_found`; a `canon.toml` that is not UTF-8 or does not parse fails with the code `lint`
reports for it (`config_invalid` or `format_unsupported`); and a `path` that names no directory
fails with `layout_missing`, so a mistyped path is not read as a canon that answers nothing. A
`foresight.toml` past the read cap fails with `file_too_large`, as in `lint`. That a rule answer
names a live rule is `canon lint`'s check, not this command's. Each question asks what the owner
has decided and offers no rule text. As an MCP tool, `foresight` reads the directory it is
given, relative to the server's working directory, with the access of the user running it.

## Upkeep

```sh
canon upkeep
canon upkeep --clones .. --json
canon upkeep keep 'STD-01 §R2' --reason 'still argued in reviews'
canon upkeep close
```

`upkeep [DIR] [--rev <REV>] [--clones <DIR>]` lists the candidates of an
upkeep pass (design §8.2). It reads the canon from git objects at `--rev`
(default `HEAD`), as `status` does, and each `[[canon.adopter]]` from its
clone `<clones>/<name>` at `origin/<branch>`, also from git objects. It
writes nothing, is not audited and exits 0.

Each kind is listed in order:

- `unused`: `review` rules with no signal since the last pass.
- `unproven`: `seeded` or `unrecorded` rules with no signal ever.
- `contested`: deviations in two or more adopters, or two or more `open`
  or `drafted` gaps.
- `overlapping`: pairs of live rules that overlap in wording or are cited
  together.
- `missed`: `review` rules with a miss filed since the last pass and not
  rejected.

A kind is computed only when every source it reads is present: the inbox
for `missed`, and the inbox and the adopters for `unused`, `unproven` and
`contested`. Otherwise the kind is `not computed`, never empty. The inbox
is read as `inbox list --all` reads it: from the built-in store by default,
or from the command named in `config.toml`; a failed read fails the pass with
the same code as `inbox list`, such as `inbox_backend_failed`. The adopters
are absent without `--clones`.

A signal is evidence that a rule was used:

- a citation `STD-nn §Rn` in an adopter's tracked text, outside its
  vendored copy and its `canon.toml`, which counts whenever present;
- a citation in its commit messages, which counts when committed after the
  last pass;
- an inbox item naming the rule, a gap, miss or correction in any state,
  which counts when filed after the last pass;
- a declared deviation.

A rule kept with `upkeep keep` is left out of every kind while every signal
naming it is older than the day it was kept. A tree citation is dated by
its file's last change, and a deviation by the first commit whose
`canon.toml` holds it, at any version. A file whose date cannot be read
is undated, so old. An adopter that cannot be read is listed with its
reason, as in `status`, and the pass counts the others; an `[adopt] path`
that is no plain path beneath its root makes it `unreadable` with
`adopt_path_invalid`.

`overlapping` pairs live rules in two ways:

- **By wording.** The rules share at least a quarter of the words either
  holds, and at least 3 words. Words are compared lower-cased, without
  code spans, citations, words of two letters or fewer, or the
  requirement keywords and common function words.
- **By citation.** The rules are cited together in at least half the
  adopters' commit messages that cite either, and in at least 3. Without
  `--clones` these pairs are left out, and `missing` says `adopters`.

A pair found both ways is listed once, by wording.

The notice gives the commit, the count of candidates, the changes since
the last pass, the kinds not computed, and the inbox rows that could not
be read. With `--json`, the result is
`{"dir", "commit", "since", "changes", "unread", "inbox_bad", "kinds"}`:

- `since` and `changes` are `status`'s: the last commit that changed
  `<path>/UPKEEP.md` and the version bumps since it.
- Each unread adopter is `{"name", "reason", "error"}`.
- `inbox_bad` counts the inbox rows that could not be read, left out of
  the signals; `inbox list` shows them.
- Each kind is `{"kind", "computed", "missing", "candidates"}`. `missing`
  lists the absent sources: `adopters`.
- A rule candidate is `{"rule", "check", "origin"}`.
- A pair is `{"first", "second", "by", "shared", "union"}`. `by` is
  `wording`, counting words, or `citation`, counting commit messages.

`upkeep keep <RULE> [DIR] --reason <WHY>` writes `kept = { date, reason }`
on one live rule in the working tree's `rules.toml`, in the canon whose
`canon.toml` is in DIR. `RULE` is one argument, `STD-nn §Rn`, with the `§`
optional and the case ignored. It runs under `amend`'s lock, so the two
never interleave, commits nothing, changes no version and is audited.
Keeping a rule again replaces its `kept` (`replaced` in the result). It is
refused with:

- `invalid_input` (exit 2) for an empty reason or one holding an
  embedded line break (LF or CR), or a `RULE` that names no rule;
- `unknown_standard` or `unknown_rule` (exit 1);
- `rule_retired` (exit 1) for a retired rule;
- `rules_invalid` (exit 1) for a `rules.toml` that does not parse.

With `--json`: `{"dir", "rule", "date", "reason", "replaced", "file"}`.

`upkeep close [DIR]` appends one line to `<path>/UPKEEP.md` in the working
tree, creating the file under a `# Upkeep passes` heading. It commits
nothing and is audited. The line is:

```text
- 2026-12-05 · 23 changes · retired 2 · merged 1 · gated 3 · kept 4
```

It counts the changes between the last pass, the last commit that changed
`UPKEEP.md`, and the working tree, so the line can be committed with the
pass's amends; that commit marks the pass. Closing again before that
commit replaces the uncommitted line, so a pass gets one line; any other
uncommitted change to `UPKEEP.md` is refused (`upkeep_uncommitted`, exit
1).

- `changes` is the version bumps.
- `retired` and `merged` are the rules retired since, with `merged_into`
  for `merged`.
- `gated` is the `review` rules now `portable` or `local`.
- `kept` is the rules whose `kept` changed.

With `--json`: `{"dir", "file", "line", "changes", "retired", "merged",
"gated", "kept"}`.

A shallow clone is refused (`shallow_clone`): its history stops at the
graft, so the last pass cannot be found. Both writes refuse a directory
with no `canon.toml` (`canon_not_found`), and another amend or upkeep write
of the same canon running (`concurrent_edit`). As MCP tools, the pass is
`upkeep`, which reads only, and the writes are `upkeep_keep` and
`upkeep_close`, each taking the subcommand's arguments as JSON fields.

## Health

```sh
canon health
canon health ../my-canon --rev HEAD --clones ..
canon health --json | jq '.readings[] | select(.available | not)'
```

`health [DIR] [--rev <REV>] [--clones <DIR>]` reports the readings that
say whether the canon is governing (design §10). It reads the canon from
git objects at `--rev` (default `HEAD`), as `status` does, the inbox from
the local store, and each `[[canon.adopter]]` from its clone
`<clones>/<name>` at `origin/<branch>`. It writes nothing, creates no
store, is not audited and exits 0. Only a canon it cannot read fails it,
with `status`'s codes.

The readings, in order:

- `rules`: live and retired rules per standard, against its
  `[canon.budget]` line; `over` when the live rules pass it. A standard
  with no line has `budget: null`.
- `coverage`: each standard's live rules by check: `portable`, `local`,
  `local` with `partial = true`, and `review`. Its part `per_adopter`
  gives, per adopter, its adopted standards' live rules: `portable`,
  `review`, and `local` rules `gated` by a key in its `[adopt.gates]`,
  gated but `partial`, or `ungated`. A gate that names no live rule is
  listed in `stale`. An adopter that cannot be read is listed with
  `status`'s reason.
- `origins`: the live rules by origin.
- `corrections`: corrections per repository (the `repo` filed with), in
  every state: the total, and per ISO week (UTC) over the last 12 weeks.
- `inbox_by_rule`: gaps and misses per rule and kind, by state; and for
  `applied` items, the days from filing to the date of the version that
  answered, from the standard's `CHANGELOG.md` entry `- vN (YYYY-MM-DD)`.
  An item whose version has no dated entry is counted as `undated`, and
  one whose version is dated before it was filed as `early`; neither is in
  the median or the maximum. For each kind, `answered`, `undated` and
  `early` add up to its `applied` items. The median is the lower middle of an even
  count.
- `rule_changes`: rules added, changed, merged and retired per month.
  Every month that holds an event is listed. The months from the earliest
  event, or 119 months before the current one if that is later, through
  the current month are listed even when empty, so a date far from today
  keeps its count without a run of empty months. A change is each
  distinct version of a rule's `changed` across the history of its
  `rules.toml`, so a rule changed twice counts twice. The history walks
  both sides of every merge. It does not follow renames: a standard's
  history starts at its directory's current name. A merged rule is not
  also counted as retired. A rule added on an unknown date is counted in
  `unknown_added`, and a date that is not a calendar `YYYY-MM-DD` in
  `undated`, in no month.
- `upkeep`: `status`'s count of changes since the last pass, and its part
  `last`, the last line of `UPKEEP.md` parsed.
- `foresight`: the shipped questions, those `foresight.toml` answers, and
  the ids of the rest.

A reading whose source is missing is unavailable, with a reason, and
carries no values: never a zero.

| Reading | Reason | Source missing |
|---|---|---|
| `coverage.per_adopter` | `no_clones` | no `--clones` |
| `corrections`, `inbox_by_rule` | `inbox_unused` | no inbox: no `[inbox]` command and no store in the data directory |
| `corrections`, `inbox_by_rule` | the store's or the command's code | an inbox that cannot be read |
| `rule_changes` | `shallow_clone` | a history that stops at a graft |
| `rule_changes` | git's code | a history git cannot read |
| `upkeep.last` | `no_pass` | no `UPKEEP.md` at the commit |
| `upkeep.last` | `upkeep_line_invalid` | a last line that is not a pass |
| `foresight` | `no_foresight` | no `foresight.toml` at the commit |
| `foresight` | `foresight_invalid` | a `foresight.toml` that does not parse |

An inbox that exists but holds no item for this canon is read: its
readings are a measured zero. With an `[inbox]` command configured, the
items are the command's.

With `--json`, the result is `{"dir", "commit", "inbox_bad", "readings"}`.
Each reading is `{"reading", "available", "reason", ...values}`, and each
part (`coverage.per_adopter`, `upkeep.last`) is `{"available", "reason",
...values}`;
`inbox_bad` counts the inbox rows that could not be read, and is `null`
when the inbox was not. As an MCP tool, `health` reads only and takes
`{dir, rev, clones}`.

## Migrate

```sh
canon migrate my-rules legacy-canon
```

`migrate <NAME> [DIR]` turns a canon in the layout that predates format 1
into a format 1 canon, once: it writes `canon.toml` with `[canon]` in DIR
(default `.`), and one `rules.toml` in each `STD-nn-<slug>/` under `--path`
(default `docs/standards`). It reads each rule's facts from the prose
([design](design/0-canon/2_design.md) §14, step 1):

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
audits the pins already written (see [Status](#status)).

## Check

```sh
canon check
canon check --canon . --to HEAD --json
```

`check` runs `sh ./<path>/check.sh` from the repository's root, where
`[adopt] path` names the vendored directory: the file in your working tree,
expected to be the copy `canon sync` generated. The launcher does not verify
that: it only refuses a `check.sh` that is a symbolic link, or one with a
link on the way to it (`path_link`), then runs whatever is there. The
integrity checks — the vendored files against `SHA256SUMS`, `canon.lock`
against the lock the script was generated with, the managed block — run
inside the script itself, so a modified `check.sh` runs before
anything verifies it, and the process group, 600-second deadline, 1 MiB
output cap and allow-listed environment (`PATH`, `HOME`, `LANG`, `LC_ALL`
and `TMPDIR` only) bound that child without authenticating it. Only run
`check` in a checkout whose script you trust, and review each sync's diff
like a dependency bump. The command
exits as the script does: 0 when intact and clean, 1 for a changed, added
or removed file, a `canon.lock` other than the bound one, a missing block
or a check's findings (`check_failed`), and
2 when the script cannot run (`check_cannot_run`): no SHA-256 tool, a check
that exits 2, a signal, the deadline, or no `check.sh` yet (run `canon sync`).
Whenever the script runs, what it printed comes first, on stdout, and the
failure after it. A refusal before the script runs prints no payload: no `check.sh`
(exit 2), a declaration `canon lint` rejects (an `[adopt] format` this tool does not read
among them), a `canon.lock` of a format it does not read (`format_unsupported`; a missing
lock is not that), or a canon that `--to` or
`--canon` names and that cannot be read (exit 1, the same code as findings;
the error's code tells them apart). Apart from the missing `check.sh`, the one
usage error among those refusals is a `--to` with no `--canon` whose canon URL
names no mirror (`canon_url_unsupported`, `canon_url_invalid`): it exits 2, as a missing
`check.sh` does, and prints no payload. The MCP `check` tool runs the same
script with the server's access, so the same trust applies.

The check's integrity stage (the manifest, the lock binding and the managed block)
needs no network and no `git`, so it runs in an adopter's CI without access to the
canon, which may be private: `sh <path>/check.sh` (or `canon check` with no mirror and
no `--canon`) uses only POSIX `sh`, `sha256sum` or `shasum`, and the usual text tools.
The selected scripts run after it and keep their own dependencies: a script may call
`git` (the STD-11 script does when `git` is available, with a fallback) or reach a
network, and `check.sh` neither provides nor blocks that, so the whole run is offline
and git-free only when the selected scripts are. An adopter of a standard
that holds a Python script (`checks/<name>.py`) also needs `python3` on the
`PATH` where `check.sh` runs: it runs the script as `python3 -I -B <script>`,
and a missing `python3` is a check that cannot run, exit 2, never findings.

With a `canon.baseline` beside `canon.toml` (format.md §7.1), `check.sh` also compares
what the scripts printed with it, in `sh` and `awk` and so with no canon binary. It counts
the finding lines (`STD-nn §Rn <path>[:<line>]: <what>`) by rule and path. A path with more
findings than its entry, or a finding with no entry, fails with exit 1 and is printed on
stderr; a path with fewer findings than its entry passes, and a notice says the baseline can
be lowered. A script that exits 1 without printing a finding line still fails. A baseline
line it cannot read (a CRLF line among them), a repeated key, or a `canon.baseline` it cannot
open or read is a check that cannot run, exit 2. If that error occurs together with a script that
exits 1 without printing a finding line, the script failure takes precedence: the checker exits 1
and retains the baseline diagnostic. Otherwise, the baseline error exits 2, including when a
script prints structured findings. With no `canon.baseline`, any finding fails. `canon lint` reports an entry for a rule with no
`[[adopt.deviation]]` (`baseline_no_deviation`), a malformed line (`baseline_malformed`) and a
repeated rule and path (`baseline_duplicate`); it does not yet write the file or check that an
entry was not raised.
Each generated `check.sh`
embeds the SHA-256 of the `canon.lock` the same sync wrote, in its
`# canon-lock-sha256:` line, and fails offline, exit 1, when `canon.lock` is
missing or differs from it (`<path>/canon.lock differs from the lock this
check.sh was generated for`), even when `SHA256SUMS` was edited to match. It
does not ask whether the locked commit is on the canon's URL: `canon sync`
refuses to write such a lock, and `canon status` audits the pins written
([Fetch and sync](#fetch-and-sync), [Status](#status)). Neither the integrity
stage nor the `canon check` reading clones or fetches the canon; a selected script may (see
above).

A concurrent sync can make check return `concurrent_edit`; wait for the writer
to finish and run `canon check` again. Check takes the repository lock, shared,
to recheck the pins and stamp what a sync writes (`canon.toml`, the vendored
directory and the instruction file), runs the script without it, and takes it
again to stamp once more. It refuses if the pins changed during measurement,
if a writer holds the lock at either point, or if the two stamps differ,
because a sync, an `adopt` or anything else wrote, created or removed one of
those files while the script ran; that refusal withholds the script's result
and prints no payload. A sync that writes nothing leaves the result standing.

With a canon to read, the mirror `canon fetch` fills or a local clone
`--canon <dir>`, at its default commit or `--to <rev>`, it also says how far
each pin in `canon.lock` is from that commit: `current`, `behind` (a later
version with binding changes, or an unreadable pinned tree), `inapplicable` (a later
format 2 version with equivalent binding parts), `editorial` (the same version with other bytes, by the directory's
tree hash), `ahead` (an earlier version), `missing` (the canon has no such
standard) or `unreadable` (the canon's copy has no version this tool reads).
A pin that is not current is also a warning, and an `ahead` pin warns that
the mirror may be older than `canon.lock`. It never fetches: with no mirror,
or a mirror or canon it cannot read (a URL that names no mirror, no
`origin/HEAD`, a `canon.toml` the format rejects), it leaves the distance
out, says why in a notice, and continues toward the script. The later lock
and pin recheck can still refuse with `concurrent_edit` before launch, and
the stamp after the script can refuse with it too. If
`--to` or `--canon` is explicit, the selected revision or local clone must be
readable; otherwise the check refuses before the script runs with no payload:
exit 1, including `canon_not_fetched` when `--to` is used without a mirror, or
exit 2 for the usage error above (a `--to` whose canon URL names no mirror).

For pin measurement, a regular `canon.lock` larger than 4 MiB produces a
notice that the pins are not measured. If it is still oversized at the locked
recheck, the integrity script runs with pin distances unavailable. If the lock
changes size availability between the initial read and locked recheck, check
refuses with `concurrent_edit` before launching the script, whether an
oversized lock becomes readable or a readable lock becomes oversized. A lock
path that is not a regular file (including a symbolic link or FIFO), or any
other I/O error reading it, refuses the check before the script runs. A
missing lock supplies no pins; with the generated `SHA256SUMS`, the script
reports the missing vendored file as an integrity failure. Malformed lock
contents also supply no pins without a lock-read notice, so `standards` is
`[]`; the script checks the file's bytes against `SHA256SUMS` but does not
parse its TOML, so malformed contents fail integrity when they do not match
the recorded checksum. Output past the cap, output whose tail may be missing,
and processes the script left that could not be stopped are each a warning.
With `--json`, the result is `{"root", "path", "exit",
"lines", "canon", "standards"}`: `exit` is `null` when the script did not
exit on its own, `canon` is `{"url", "commit"}` or `null`, and each standard
is `{"id", "pinned", "current", "distance"}`. A check writes nothing and is
not audited.

## Audit

```sh
canon audit
canon audit --standard STD-01 --json
```

`audit` counts the findings a repository has, per rule. It runs the
repository's generated `check.sh`, and so each portable script selected for
it, exactly as [`check`](#check) runs it (the same refusals, the same
stamps of the vendor generation, and the same process group, 600-second
deadline, 1 MiB output cap and allow-listed environment), and reads the
finding lines the scripts print, `STD-nn §Rn <path>[:<line>]: <what>`. Lines
that are not of that form, such as `check.sh`'s own notices, are not
findings. It does not run a script on its own: the integrity stage runs
first, so a vendored file changed by hand stops it. It never fetches and
never reads the canon.

For each rule it prints, one row per rule that has a script or a finding:

| Column | Meaning |
|---|---|
| `RULE` | `STD-nn §Rn` |
| `FINDINGS` | the finding lines printed for the rule |
| `FILES` | the distinct paths among them, a trailing `:<line>` dropped |
| `BASELINE` | the sum of the counts `canon.baseline` holds for the rule, over every path; 0 with no entry or no file |

A rule has a script when it is live, `check = "portable"` with a `script`
in the vendored `rules.toml`, and the profile in effect applies its part,
as a sync selects the scripts `check.sh` runs. A rule with a script and no
finding is a row of zeros. A rule that has a finding but no such script (a
script printing a rule it does not enforce) is a row too. A rule with
baseline entries but neither is not shown. The text view is the rows, one
per line, with no header when piped. `--standard STD-nn` (repeatable, or
comma-separated) keeps the rows and findings of those standards, which must
be adopted (`standard_not_adopted`) and spelled as an id
(`standard_id_invalid`); every script still runs, so it narrows the output,
not the work. `--dir` names the repository's root.

With `--json` the result is `{"root", "path", "rules", "findings",
"total", "limit", "cut", "output_cut"}`: `rules` is a list of `{"rule",
"findings", "files", "baseline"}`; `findings` lists `{"rule", "path",
"line", "message"}` by standard, rule, path and line, at most `limit` (200)
of them; `total` counts every finding of the rows, listed or not; `cut` is
true when `total` is above `limit`, and a notice on stderr says so;
`output_cut` is true when the scripts printed past the output cap or ended
with a pipe still open, so each count is a lower bound, and a warning says
so. The MCP tool always returns that JSON.

Findings never fail it: it exits 0 whatever the scripts found, a finding
over the baseline included. It fails only when the scripts did not run to a
count: `check.sh` missing or not generated for this declaration, a lock of
a format this tool does not read, or a write to the vendored files while it
ran (the refusals of `check`, with its codes); a script or `check.sh` that
could not run, exit 2, a signal or the deadline, and a script that exits 1
with no finding line (`check_cannot_run`, exit 2), including one that could
not run while another printed findings, which makes `check.sh` exit 1; or
`check.sh` refusing the run before any script ran, which prints a
`canon check: FAIL:` line, as for a vendored file changed by hand or a
missing managed block (`check_failed`, exit 1). An
unreadable declaration or vendored copy is refused as `resolve` refuses it,
before any script runs. A script that exits 1 without a finding line among
others that print some is not seen. It writes nothing, stores nothing and is
not in the audit log. Like `check`, the MCP `audit` tool is annotated as one
that may write, because it runs code the client cannot see.

## Resolve

```sh
canon resolve --paths src/cli/main.rs,docs/usage.md
canon resolve --paths dir:crates/web --tags ui
canon resolve --text 'per STD-01 §R12' --json
canon resolve --tags big --standard STD-02
```

`resolve` says which adopted standards bind a change, and lists each one's
rule index. It reads the adopter's declaration and vendored copy. Format 2 also checks
repository file names for profile detection. Resolution works offline. A standard
binds when:

- a tag in its `binds` is one of `--tags`, matched ignoring case (the
  reason keeps your spelling);
- a glob in its `binds`, or in `[adopt.binds]` for it, matches one of
  `--paths`. A path is a bare path from the repository's root (a
  directory when it ends in `/`), or `file:<path>`, `dir:<path>` (binds
  when the glob could match a file under it; `dir:.` is the root) or
  `symbol:<path>#<name>` (its file). An absolute path beneath the root is
  read relative to it. A path outside the root, one holding a `..`
  segment, and an empty `file:` or `dir:` are error entries
  (`path_invalid`), never read as the root.
  Globs are anchored at the root: `*` and `?` stay in one segment, `[...]`
  is a class, and a whole segment `**` spans any number of segments.
  `[adopt.binds]` only adds globs;
- `--text` cites it, as `STD-nn §Rn` (also `STD-07@3 §R4, R9`,
  `§R1 and §R2`, any case).

Format 2 binds the common part of each matching active or deprecated standard. An active
or deprecated subgroup in the effective profile binds when its own tags, path globs, a
glob from `[adopt.binds]`, or a citation matches. A subgroup with no binds follows its
standard. A declined subgroup is skipped. With no `profile` key all subgroups are eligible.
A detected but undeclared key adds a `profile_undeclared` error and its rules still bind.
`--topic <key>` lists the parts tagged with that keyword. The JSON includes binding
`parts`, the `subgroup` of each subgroup cluster and the `deviation` on each affected rule.
Cited live canon principles appear in `principles`. Retired citations appear in `forwarded` with their live successors and relocated text.
For a versioned retired citation, consult the canon history for its original text.

Each index lists the standard's live rules by cluster: the number, the
first sentence and the check kind from `rules.toml` (`null` without one).
Whether a rule is retired is read from `rules.toml` when it has the rule,
and from its bullet otherwise. When the binding standards have more than
60 live rules together, each index is its cluster headings with a count
and ranges (`R1–R3, R7`); `--standard <id>` answers for that standard
alone, with its whole index. The id is read as a citation's is (`std-2`
is `STD-02`); one not adopted is `standard_not_adopted`, and one that is
no id `standard_id_invalid`, each with an empty answer.

A cited rule comes back as cited, with the vendored version. A retired one
also gives the version that retired it and, when merged, the live rule it
ended in (`merged_into`, following a chain of merges). A rule the vendored
copy lacks, a number too large to be a rule included (`rule_not_defined`,
with `pin`), a standard not adopted (`standard_not_adopted`), a declared
standard not vendored (`standard_not_vendored`) or vendored twice
(`standard_ambiguous`), a vendored version that is not a canonical positive
`u32` decimal (`standard_invalid`; ASCII digits from `1` through `4294967295`,
with no sign or leading zero, so `03`, `+3`, `-1`, `0`, non-digits and values
above `u32::MAX` are rejected), a `binds` the format rejects
(`binds_invalid`) and a `rules.toml` that does not parse (`rules_invalid`; the standard still
answers, its rules with no check kind) are error entries, each also a
warning on stderr; `standard_invalid` rejects that standard, while the rest are still
answered and the command exits 0.
A malformed range in `--text`, such as `STD-03 §R14 to R11` (its end below its
start, more than 1000 rules, or a number too large to count), names no rule and is
an error entry too (`citation_range_invalid`, with no `rule`); the citations beside
it are still answered, and the warning on stderr names the range.
`resolve` prints text in the table and auto modes, and JSON with
`--json`. In the MCP tool, `paths` and `tags` are arrays whose elements
are one value each; only the command line splits on commas. With `--json`, the result
is `{"standards", "citations", "errors", "bound"}`: each standard
`{"id", "version", "reasons", "index"}`, a reason `{"kind": "tag",
"tag"}`, `{"kind": "glob", "glob", "path", "source"}` (`canon` or
`adopter`) or `{"kind": "citation", "rules"}`, an index `{"form": "full",
"clusters": [{"name", "rules": [{"id", "text", "check"}]}]}` or
`{"form": "headings", "clusters": [{"name", "count", "ranges"}]}`, each
citation `{"standard", "rule", "version", "source", "retired",
"retired_in", "merged_into"}`, each error `{"code", "standard", "rule",
"pin", "message"}` (`standard` `null` for a path or an invalid id), and `bound` `{"limit", "rules", "reduced"}`.

After a canon's renumbering ([format.md](format.md) §9.6), the lock
carries its date and map. A citation of a moved standard's old number is an
error entry (`standard_renumbered`, naming the new number); a citation of a
reissued number pinned at or below the last version its retired holder
carried, such as `STD-08@4 §R1`, is read as the retired standard and comes
back in `forwarded`. `--as-of <DATE>` (`YYYY-MM-DD`; the tool's `as_of`)
reads every citation as written on that date: before the renumbering's
date, an old number is the moved standard and an unversioned reissued
number the retired one. A value that is no date is refused as
`as_of_invalid`.

`resolve` refuses a declaration `canon lint` rejects (its code) and an
adopter with nothing vendored at `[adopt] path` (`not_synced`).

## Certify

```sh
canon certify --standard STD-01 --by <reader> src/main.rs src/cli.rs
canon certify --standard STD-01 --by <reader> --open R2 src/main.rs
```

`certify` records in the ledger `canon.certified/STD-nn.tsv`
([format.md](format.md) §7) that a reader read each named file against an
adopted standard. It writes one row per file: the path, the git blob id of
the working tree's bytes as they are (`git hash-object --stdin`, with no
filter applied), the vendored version of the standard, the result, the UTC
date the command ran and the `--by` label. The result is `clean`, or
`open:R24,R25` with `--open R24,R25`, the rules found broken and left; the
same result goes on every row the call writes. `--standard` is read as a
citation's id is (`std-2` is `STD-02`). A path is relative to the root; a
leading `./` is dropped, and an absolute path beneath the root is read
relative to it. Nothing is committed.

A file's rule set is the live rules marked `check = "review"` or
`partial = true` in the index `canon resolve --paths file:<path>` gives the
standard, the whole index, never the headings form. Each `--open` rule
must be in the rule set of every file the call names.

The ledger is written whole: its rows sorted by the bytes of their paths,
a row written for each named file, replacing an earlier row for the same
path. An earlier row for any other path is dropped when git no longer tracks
that path as a regular file or the standard no longer binds it; the paths
dropped are listed in `dropped`. Every other earlier row keeps its bytes.
When the result is the bytes already there, the file is left untouched.

`certify` takes the worktree lock `canon sync` takes before it reads the
declaration, the vendored copy, the index or the ledger, and holds it
through the write; it replaces the ledger only while the file still holds
the bytes it read, and creates a new one (with `canon.certified/`) only
while none exists, else it fails with `concurrent_edit`. It is audited as
`certify` ([Audit log](#audit-log)).

It checks every file before writing anything, and refuses, writing
nothing for any path given, when:

- no path is given (`paths_missing`), `--by` is empty, blank or holds a
  control character (`reader_invalid`), an `--open` entry is not `Rn`
  (`rule_invalid`), or `--standard` is no id (`standard_id_invalid`);
- a path has a `..`, `.`, `.git` or empty segment, a backslash or a
  control character, or is absolute outside the root (`path_invalid`);
- another canon command holds the lock (`concurrent_edit`);
- the declaration is one `canon lint` rejects (its code), or nothing is
  vendored at `[adopt] path` (`not_synced`);
- the standard is not adopted (`standard_not_adopted`), or its vendored
  copy has a problem `resolve` reports for it: `standard_not_vendored`,
  `standard_ambiguous`, `standard_invalid`, `binds_invalid` or
  `rules_invalid`;
- a path is the vendored directory or inside it (`path_vendored`), is not
  in git's index (`path_not_tracked`), is tracked but is not a regular
  file, such as a symlink or a submodule (`path_not_regular`), or is not
  bound by the standard (`path_not_bound`);
- an `--open` rule is not in a file's rule set (`rule_not_in_set`, naming
  the file and its rule set);
- the ledger is not valid UTF-8 or has a problem `canon lint` reports for
  a ledger ([format.md](format.md) §7.2); the refusal gives the first
  problem's message (`ledger_invalid`).

With `--json`, the result is `{"root", "standard", "file", "version",
"result", "date", "reader", "rows", "dropped"}`, each row `{"path",
"blob"}`. The table lists `PATH`, `BLOB`, `VERSION` and `RESULT`, one line
per file written, and a notice on stderr gives the count of rows written
and dropped.

## Due

```sh
canon due
canon due --standard STD-01 --limit 6 --lines 1500 --skip 'src/store/**' --json
```

`due` reads how much of the repository each standard's ledger
`canon.certified/STD-nn.tsv` ([format.md](format.md) §7) covers, and picks
the batch of files a reader still owes. It reads every adopted standard,
or only those `--standard` names (a comma separates them; `std-2` is
`STD-02`). It writes nothing, takes no lock and is not audited.

A standard **binds** a file for `due` when git's index tracks it as a
regular file outside the vendored directory and its rule set, as
[Certify](#certify) defines it, is not empty; a file whose rule set is
empty has nothing for a reader and is not counted. A row **holds** while
all of these are true:

1. the git blob id of the file's bytes in the working tree, hashed as
   `certify` hashes them (`git hash-object --no-filters`), is the row's;
2. the standard still binds the path;
3. the row's version is not above the vendored version;
4. no rule of the file's rule set has an `added` or `changed` version in
   its `rules.toml` above the row's version. An `added` of `"unknown"`
   counts as no version, so it never makes a file due; a known `changed`
   still does.

A file is **due** when it has no row (`no_row`), its blob id differs or it
is no longer a regular file in the working tree (`content`), or the row's
version is above the pin (`version`): it owes its whole rule set. When
only the fourth condition fails (`rules`), it owes the rules added or
changed since the row's version. A row never expires by date, and a row
for a path the standard does not bind is not counted.

For each standard `due` prints the files bound, the rows that hold and are
`clean`, the rows that hold and are `open:`, and the files due. `--skip`
leaves paths out of the batch, never out of these totals.

The **batch** takes the due files, less those a `--skip` glob matches
(repeatable; [format.md](format.md) §3.1's glob grammar), in this order:
coldest first by the UTC day of the newest commit reachable from `HEAD`
that changed the path (one `git log` walk with renames not followed; a
merge's own diff is not read), a file no commit changed last, ties by
path bytes; then grouped so each directory's due files come together, the
directories in the order of their coldest file. In a shallow clone no date
is read: a warning says the clone is shallow and the order is by path,
still grouped by directory.

It takes files in that order until the batch holds `--limit` files
(default 6) or `--lines` lines (default 1500), never more of either; a file
that does not fit the lines left is passed over and the next one tried. The
first file, when it alone is longer than `--lines`, is returned alone. A
due file that cannot be read from the working tree (missing, not a regular
file, behind a link or larger than the file cap) is passed over. A line is
ended by a line feed, and text after the last line feed is one more line.

Each file of the batch gives its path, its line count, the day it last
changed (`null` in a shallow clone or when no commit changed it) and, for
each standard it is due for, the reason and the rules to read. Each
standard gives its rule set for the batch's files, the rules by number with
their summary, `check`, `partial` and the adopter's deviation on each
(`kind`, `scope`, `decision`) as `canon resolve` shows it, which is read
from a format 2 declaration only.

It refuses, reading no ledger further, when:

- `--limit` or `--lines` is 0 (`limit_invalid`, `lines_invalid`), a
  `--skip` glob is empty (`skip_invalid`), or a `--standard` is no id
  (`standard_id_invalid`);
- the declaration is one `canon lint` rejects (its code), or nothing is
  vendored at `[adopt] path` (`not_synced`);
- a named standard is not adopted (`standard_not_adopted`), or a standard
  it reads has a problem `resolve` reports for it: `standard_not_vendored`,
  `standard_ambiguous`, `standard_invalid`, `binds_invalid` or
  `rules_invalid`;
- a ledger is not valid UTF-8 or has a problem `canon lint` reports for a
  ledger; the refusal gives the first problem's message, which names the
  file and the line (`ledger_invalid`);
- git cannot list the index, hash a file or walk the history (its code).

With `--json`, the result is `{"root", "shallow", "limit", "lines",
"standards", "batch"}`: each standard `{"id", "version", "bound", "clean",
"open", "due", "rules"}`, each rule `{"id", "text", "check", "partial"}`
with `"deviation"` when one applies; each file `{"path", "lines",
"changed", "standards"}`, each entry `{"standard", "reason", "all",
"rules"}`, where `all` is `false` only for `rules`. The text view prints
the totals, the batch and each standard's rules; a notice on stderr says
when no file is due outside the skipped paths.

## Inbox

```sh
canon gap --rule 'STD-01@1 §R2' --text 'the rule says nothing of size' --at src/lib.rs:7
canon inbox list --all
canon inbox draft 5 --input change.json
canon inbox resolve 5 --rejected 'review covers it'
```

The inbox is the one record of what the canon should learn: a `gap` (no
rule covers a case, or a rule proved wrong, ambiguous or impractical), a
`miss` (a rule was violated and the change had not been pointed at it) or
a `correction` (the owner said something that amounts to a rule). Filing
one never licenses working around a rule: until it is resolved, follow the
rule or record a deviation.

`gap [DIR] --rule <RULE> --text <TEXT>` files an item, a gap by default,
a miss with `--miss`, a correction with `--correction`, which also needs
`--quote` (the owner's words) and `--source` (where they were said).
`--rule` is `STD-nn@version §Rn` (`Rn` without the `§` also reads), `STD-nn@version
new` for a rule the standard lacks, or `new` when no standard fits; a miss
names a rule; `--miss` and `--correction` together, or a correction
without its quote and source, are `invalid_input`, on the command line and
through the tool alike. `--repo` and `--at` (a task, a PR or `file:line`)
say where it surfaced; `--repo` defaults to DIR's name when DIR is a git
checkout's root. The item is for the canon DIR (default `.`) names: the `[canon]
name` of its `canon.toml`, or for an adopter the canon its `canon.lock`
names; `--canon <NAME>` names it instead, and with neither it is refused as
`canon_unknown`. A `canon.toml` the reader rejects gives `lint`'s code
(`config_invalid` or `format_unsupported`); an invalid `canon.lock` gives
`lock_invalid` or `format_unsupported`. `inbox list` fails closed on the same
errors. When resolving a name from DIR, `gap`, `inbox list` and `inbox import`
accept format 1 or format 2 declarations and adopter locks. This lookup
happens before the inbox backend is opened, so it works with either the
built-in SQLite store or a command backend. A format the reader does not
support is refused as `format_unsupported`. An explicit `--canon <NAME>`
supplies the name directly and skips declaration and lock lookup. The
built-in store assigns decimal ids in order and never reuses them; a command
backend assigns its own ids, which may be decimal or tokens.

Before an item is stored or sent to a command backend, every free-text
field of it (text, quote, source, repository, place, a rejection's reason
and a draft's strings) passes one redactor. `amend --item` redacts a stored
draft again before writing it into the canon. It replaces with `***`
the live values of the credential variables in the environment (such as
`GITHUB_TOKEN`, `GH_TOKEN`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` and the
AWS credentials; a value under 8 characters, a common word such as
`credential`, or inside a longer word is left), `Bearer` tokens and provider
key shapes (`ghp_`, `github_pat_`, `sk-ant-`, `AKIA` and the like). A secret
under another variable name is masked only when it has such a shape, so do
not file one. A `Bearer` token of one or two characters after `Authorization:`
is replaced with as many `*` instead, so the field does not grow.

`inbox list [DIR]` lists the open and drafted items of the canon DIR names,
or of every canon when it names none; `--canon`, `--kind`, `--state` and
`--all` (resolved items too) select. `inbox show <ID>` shows one. `inbox
draft <ID> --input <FILE>` attaches a change, an [amend](#amend) input
checked as `amend` checks it before any canon is read; a drafted item can
be drafted again. `inbox resolve <ID>` records the outcome, exactly one of
`--applied STD-nn@version` (the drafted change landed), `--rejected
<REASON>` and `--covered 'STD-nn §Rn'` (a rule already says it).

A correction's quote stays in the built-in store and never reaches a canon
file. With a command backend, canon sends the quote in the item on `add`,
`draft` and `resolve`, but it still never reaches a canon file. `inbox draft`
and `amend --item` refuse a draft any of whose strings holds the item's quote,
case and spacing aside, as `item_quote_in_draft`.
Restate the rule in the draft in your own words.

```
open ─► drafted ─► applied (STD-nn@version)
   └──────────────► rejected (reason) | covered (STD-nn §Rn)
```

Applied needs a draft (`item_not_drafted`); rejected and covered work from
open or drafted; a resolved item never changes again (`item_closed`). An
unknown id is `item_not_found`.

Without a configured command backend, items live in the built-in data
directory SQLite store, `store.db`, local to the host. With `[inbox]` set, canon
reads and writes items through that command instead of `store.db`. With
`--json`, an item is `{"id", "canon", "kind", "rule", "repo",
"at", "text", "quote", "source", "state", "outcome", "draft", "filed",
"updated"}`: `id` is a string, `outcome` is an end state's `STD-nn@version`,
reason or `STD-nn §Rn`, `draft` the change, and the times RFC 3339 UTC. A
listing is `{"canon", "items", "bad"}`. A stored row the store's checks
refuse (written by hand or by another tool, including a `drafted` or
`applied` row with no draft) is a bad row: listed in `bad`
as `{"id", "reason"}` and as a warning, whatever the filter, and refused by
every command that names it (`item_bad`); the other items work as before.
`gap`, `inbox draft`, `inbox resolve`, `inbox import` and `amend --item`
are audited; `list` and `show` write nothing. The MCP tools are `gap`,
`inbox_list`, `inbox_show`, `inbox_draft` (the change inline as `change`),
`inbox_resolve` and `inbox_import`.

### Importing from scribe

`inbox import --from scribe [DIR]` files each active scribe `standard`
entry that no consumer has picked up yet, once, as a correction for
the canon DIR names (or `--canon`). The item's rule is `new`, its text the
entry's content, its quote the verbatim words the entry holds (scribe's
`quote` when it keeps a quoted turn apart from its statement, else, for
an entry the owner wrote, the content itself; never the `#scribe` line),
its source `scribe:<entry id>`, its repo the entry's project (none for
`global`) and its `at` `session:<id>`. An agent's entry with no quote is
skipped and reported, and is reported again on every import, as it is
never picked up: a correction carries the owner's words. An entry the
owner can still cancel is deferred, neither filed nor picked up, until
its cancel window has passed. With the default `--scribe-source cli`,
each filed entry's pickup is then noted directly on it, `scribe entry
pickup <id> --author canon`. With `--scribe-source relay`, each pickup
is instead queued as a note in `outbox/` for the relay to forward later,
so the source entry is not updated synchronously and no local scribe is
needed. An entry an item already holds the source of is not filed again,
only noted or queued, so an import that stopped between the two files
nothing twice. A pickup that cannot be noted or queued is a warning, and
the entry stays filed. A later import retries that pickup while the entry
is still in the listing it reads and not yet picked up: with
`--scribe-source cli`, an active entry with no pickup recorded in the
`scribe entry list` answer; with `--scribe-source relay`, an active entry
in the fresh relay list with no note in `outbox/` or `sent/`. A refusal
that persists is warned again by each import. An entry no longer active,
or already picked up, gets no retry and no warning. While the inbox holds
a bad row, whose source cannot be read, the import is refused
(`inbox_import_blocked`): it could file that row's entry again. Two
imports run at once can each file the same entry; run one at a time.

With the default `--scribe-source cli`, scribe runs as `--scribe-program`
(default `scribe`, found on `PATH`), with `--root=DIR` when
`--scribe-root` names its store, `--json` and no stdin,
under a 60 s deadline, with only `PATH`, `HOME` and `SCRIBE_ROOT` of the
environment. A scribe that fails, stalls or answers a cut or malformed
list is `scribe_failed` or `scribe_timeout`, and nothing is imported. A pickup
that runs past the deadline, is interrupted, exits by signal or returns no
readable JSON is reported in `unnoted` as `outcome unknown`, not as a failure:
scribe may have noted it. The next import lists the entry again only if it did
not, and notes it then.

With `--scribe-source relay`, `--scribe-root` must name the local relay spool.
Canon reads `relay.json` and `lists/standard.json` and queues pickup notes atomically
in `outbox/`. It skips active entries whose pickup is already in the list, `outbox/`,
or `sent/`. A queue write that links its note and then fails, when undoing that link also
fails, may leave the note in `outbox/`: that pickup is reported in `unnoted` as
`outcome unknown`, and the next import queues it again only if neither `outbox/` nor `sent/` holds it.
Any other queue failure is reported in `unnoted` as not noted and leaves no note.
A missing, unreadable, malformed or truncated relay list is refused as
`scribe_relay_unavailable` before any entry is filed. The same code covers an
unreadable manifest or pickup queue. A list whose `pulled_at` is more than ten minutes
before the current time is refused as `scribe_relay_stale`, its message naming its age
(`the snapshot is 3h 2m old, past the 10m limit`). Staleness is checked last, after the
manifest, pickup queue and list are read and validated, so a truncated, malformed or
wrong-tag list is refused as `scribe_relay_unavailable` even when it is also old. A stale
list means the relay has published no fresh one: its host being off is an expected state,
and a live relay whose list publishing has stalled gives the same result, which the timestamp
cannot tell apart. A caller can skip on that code where it cannot skip a broken spool.

With `--json` the import is `{"canon", "filed": [{"entry", "item",
"unnoted"}], "already": [{"entry", "id", "unnoted"}], "skipped":
[{"entry", "reason"}], "deferred": [{"entry", "until"}]}`. With the
built-in store, an imported correction's quote stays in the store; with a
command backend, canon sends it in the item's `add` request. In either case,
a draft holding it is refused (`item_quote_in_draft`).

### A command backend

A deployment can keep its items in a command instead of the built-in
store, named in the data directory's `config.toml`:

```toml
[inbox]
command = ["/usr/local/bin/my-inbox", "--queue", "canon"]
timeout = 30            # seconds per call [default: 30; 1 to 3600]
env = ["MY_INBOX_TOKEN"] # passed through beside PATH and HOME [default: none]
```

There is one backend per deployment: with `[inbox]` set, no item is read
from or written to `store.db`. A store that still holds unresolved items
is reported by `inbox list` and `status` as a warning, and is not moved.
The file is the operator's: canon never writes it, and refuses it (as it
refuses its store) when it is a link, another user's, or open to group or
others. One that does not parse, or an `[inbox]` with an empty command, a
timeout out of range or an env entry that is not a variable name, is
`host_config_invalid`.

The command is run with no shell: the argv as given, its own process
group, stdin the request, stdout capped at 16 MiB, a deadline, and an
environment of only `PATH`, `HOME` and the `env` names. canon owns every
rule: it checks each item and transition itself, and the command only
stores. Protocol 1 is one JSON request on stdin and one JSON answer on
stdout, exit 0:

| Request | Answer |
|---|---|
| `{"protocol": 1, "op": "add", "key": KEY, "item": ITEM}`, the item without its `id`, with its `filed` and `updated` | `{"item": ITEM}`, the item as sent with the id the command assigns |
| `{"protocol": 1, "op": "list"}` | `{"items": [ITEM, ...], "bad": [{"id", "reason"}]}`, every item, in any order (canon lists them lowest id first); `bad` may be left out |
| `{"protocol": 1, "op": "show", "id": ID}` | `{"item": ITEM}` |
| `{"protocol": 1, "op": "draft", "expect_state": STATE, "expect_updated": TIME, "item": ITEM}` | `{"item": ITEM}`, as stored |
| `{"protocol": 1, "op": "resolve", "expect_state": STATE, "expect_updated": TIME, "item": ITEM}` | `{"item": ITEM}`, as stored |

ITEM is an item as `inbox show --json` prints it. KEY is the add's idempotency
key: 64 hex digits, the SHA-256 of the item as sent, less its `filed` and
`updated`, and the same for a retry of the same filing. A command that may be retried after a lost reply must be
idempotent on `key`: when it already stored an item under the key, it answers
with that item and stores no second one. A command that ignores `key` may file
a duplicate when a retry follows a lost reply. ID is the id the
command assigned: a decimal, or a token of 1 to 64 letters, digits and
`.`, `_`, `:` or `-` (digits with a leading zero, or past 2^63 - 1, are a
token). `draft` and `resolve` replace the item, which canon has drafted
or resolved, only while it is still in `expect_state` and its `updated`
is still `expect_updated`; otherwise the command refuses with
`item_changed`. `expect_updated` is opaque: canon echoes the `updated`
string the command's `show` gave, byte for byte, and never re-formats
it. A command should give a value that changes on every write: an
RFC 3339 time to the second lets two writes in one second pass as one. An answer is checked against its request: a shown
item must have the id asked for, and a stored `draft` or `resolve` item the id, quote and
state sent; one that does not is `inbox_backend_failed`. An `add` answer must
carry the quote sent but may carry any state and the id the command assigned:
a retry answers with the item already stored under `key`, which another caller
may have drafted or resolved since. An `add` answer with another quote is an
`inbox_backend_outcome_unknown`.
A refusal is `{"error": {"code", "message"}}`, exit 0: `item_not_found`,
`item_closed`, `item_not_drafted` and `item_changed` (another writer
overtook `expect_state` or `expect_updated`) keep their meaning, and any other code is
`inbox_backend_refused`. A listed item the contract refuses is a bad row,
including a `drafted` or `applied` item whose `draft` is `null`; `show` and
`resolve` refuse the same item as `item_bad`, and no `resolve` call is sent.
A command that cannot start or exits with an explicit non-zero status is
`inbox_backend_failed`;
one stopped at its deadline is `inbox_backend_timeout`; each names the command.
For `add`, a request that may have stored the item has an unknown outcome when
the command is stopped at its deadline, is interrupted, exits by signal,
answers past the cap or answers what canon cannot read: that is
`inbox_backend_outcome_unknown`, not a failure. The item may or may not be
stored, so check `canon inbox list` before filing it again; a retry carries
the same `key`.

## Agent plugin

The `canon` skill and the MCP server entry ship as one plugin for Claude
Code, Codex and Antigravity, in `plugin/`. The skill's source is
`skills/canon/`; `make plugin-sync` mirrors it into the plugin, and
`make plugin-check` (in `make ci-fast`) fails when the mirror, a manifest's
version or a provider's MCP entry drifts. Every manifest carries the
workspace version, and the binary embeds the same files.

The MCP entry runs `canon mcp` from `PATH`, and nothing installs the binary
for you: install the CLI first ([Install](#install)). The server uses the
default data directory, `CANON_ROOT` or `~/.canon`. Pick one way to install
per provider.

**From the binary.** `canon setup` writes the skill the binary embeds, at
user scope, for each provider whose directory exists, or for each
`--provider claude|codex|antigravity` named (repeatable):

| Provider | Directory that must exist | What setup writes |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR`, else `~/.claude` | `skills/canon/` there |
| Codex | `CODEX_HOME`, else `~/.codex` | `~/.agents/skills/canon/` |
| Antigravity | `~/.gemini` | `config/plugins/canon/`: `plugin.json`, `mcp.json` and `skills/canon/` |

It never edits another program's configuration, so it does not add the MCP
entry for Claude Code or Codex: its result lists the commands that do and a
restart of each harness.

```text
claude mcp add --scope user canon -- canon mcp
codex mcp add canon -- canon mcp
```

Setup marks no hook as trusted; the plugin has none.

A provider is skipped, with the reason, when its directory is missing (a
named one); when that directory, the directory setup writes under or one
between them is a link or writable by group or other users (`chmod go-w` on
it lets setup install; for Codex that includes `HOME`, `~/.agents` and
`~/.agents/skills`); or when it holds canon through its own plugin manager
(uninstall the plugin there first). A provider directory that is a symbolic
link is refused too, since setup never writes through a link: point
`CLAUDE_CONFIG_DIR` or `CODEX_HOME` at the real directory, or replace the
link with it. Directories setup creates are never writable by group or other
users, whatever the umask (`0755` at most). With no provider directory at all,
setup refuses with
`no_provider`; when every provider is skipped, with `setup_conflict`. Either
way it writes nothing.

Setup records each file it wrote, with its SHA-256, in the data directory's
store, and takes the `setup.lock` there, so two setups run one at a time
(`concurrent_edit`). Each provider is recorded once its files are written,
so a provider that fails is reported `skipped` with its error code while the
others install; setup fails only when every provider did. A file that
already holds what ships is recorded as setup's own. A rerun handles each
file by what is there:

| Found | Status |
|---|---|
| Nothing | `created` |
| What ships | `unchanged` |
| What setup wrote last | `updated` |
| Anything else, a link or a directory | `preserved`, with the reason |

A file setup wrote that the binary no longer ships is `removed`, unless it
changed since. `canon setup --remove` removes every file setup recorded
that still holds what it wrote, prunes the directories it empties within
the plugin's own directory, preserves the rest and leaves any file it did
not record. It skips a provider whose directory became a link or writable
by others, keeping its record, and fails with `setup_conflict` when it
skips every provider, as an install does; its result lists `claude mcp remove --scope user canon`
and `codex mcp remove canon`. Both are audited. With `--json`, the result is
`{"action", "providers", "next"}`, each provider `{"provider", "root",
"state", "reason", "files"}` (`state` is `installed`, `removed` or
`skipped`) and each file `{"path", "status", "reason"}`. Setup is not an MCP
tool.

**From a checkout.** Install from the checkout's local marketplace,
`canon-local`:

```sh
claude plugin marketplace add /absolute/path/to/canon
claude plugin install canon@canon-local
codex plugin marketplace add /absolute/path/to/canon --json
codex plugin add canon@canon-local --json
agy plugin install /absolute/path/to/canon/plugin
```

The plugin carries the MCP entry. Restart the harness afterwards. To try the
plugin in one Claude Code session without installing it, run
`claude --plugin-dir ./plugin` from the checkout.

## Orbit plugin

`orbit-plugin/` holds canon's Orbit adapter, the plugin `canon`. Its tools,
`canon.status`, `.resolve`, `.amend`, `.sync`, `.drift`, `.bind`, `.misses`,
`.gap` and `.intake`, run the commands above with `--json` inside an Orbit
workspace. Around them the adapter files and notes Orbit tasks, and it keeps
canon's inbox as Orbit frictions through a [command backend](#a-command-backend).
Its [README](../orbit-plugin/README.md) covers the config, the grants, the
routines and how to export one commit's adapter and binary together.
`make orbit-plugin-check` (in `make ci-fast`) and `make orbit-plugin-test` (in
`make ci`) run its tests.

## MCP server

`canon mcp` serves every command as a Model Context Protocol tool on
stdin and stdout, for an agent's MCP client, until the client closes its
input:

```sh
canon --root <DIR> mcp
```

Each tool is named after its command, with `_` between the words
(`lint`), takes the command's arguments as JSON fields, and returns what
the command prints with `--json`. When a successful call has a warning (an
outcome line that could not be written to the audit log), the tool result
carries it in a `warnings` field. A mutating command whose started line cannot be written to the audit
log runs nothing and fails with `audit_start_failed`. A failure is a
tool error carrying the same `code` the command line reports. A change made
through a tool is audited with the surface `mcp` and the client's name as
the actor.

Each tool is annotated as reading (`readOnlyHint: true`) or as one that
may write; a tool that runs a program, as `check` and `audit` run the vendored
`check.sh` and `inbox_import` runs scribe, counts as one that may write.
The `status` tool writes files only when its `report` argument is supplied.
The tools, in the order `tools/list` gives them:

<!-- tools: checked against tools/list -->
| Tool | Command | Access |
|---|---|---|
| `init` | `canon init` | writes |
| `lint` | `canon lint` | reads |
| `migrate` | `canon migrate` | writes |
| `status` | `canon status` | writes |
| `upkeep` | `canon upkeep` | reads |
| `upkeep_keep` | `canon upkeep keep` | writes |
| `upkeep_close` | `canon upkeep close` | writes |
| `health` | `canon health` | reads |
| `adopt` | `canon adopt` | writes |
| `amend` | `canon amend` | writes |
| `reindex` | `canon reindex` | writes |
| `fetch` | `canon fetch` | writes |
| `sync` | `canon sync` | writes |
| `foresight` | `canon foresight` | reads |
| `check` | `canon check` | writes |
| `resolve` | `canon resolve` | reads |
| `certify` | `canon certify` | writes |
| `audit` | `canon audit` | writes |
| `due` | `canon due` | reads |
| `gap` | `canon gap` | writes |
| `inbox_list` | `canon inbox list` | reads |
| `inbox_show` | `canon inbox show` | reads |
| `inbox_draft` | `canon inbox draft` | writes |
| `inbox_import` | `canon inbox import` | writes |
| `inbox_resolve` | `canon inbox resolve` | writes |
<!-- end tools -->

A tool's parameters are its command's arguments, with three exceptions: a
tool reads no file of the client's, so `amend` and `inbox_draft` take the
change itself as `change` where the command line takes `--input FILE`;
`inbox_import` uses the server's local scribe program and store. Its parameters
exclude the CLI's `--scribe-source`, `--scribe-program` and `--scribe-root`.
`canon mcp` starts the server.

## Configuration

Every variable the CLI reads, generated from their declarations (the
kit's, then the CLI's own); `make goldens UPDATE=1` rewrites it:

<!-- generated: environment table -->
| Variable | Meaning | Default | Flag |
|---|---|---|---|
| `CANON_ROOT` | The data directory. | `$HOME/.<app>` | `--root` |
| `CANON_FORMAT` | The output format. | — | — |
| `CANON_LOG` | The log filter. | — | — |
| `NO_COLOR` | Any non-empty value turns color off. | — | — |
| `CLICOLOR_FORCE` | Any non-empty value turns color on for a terminal, even a `dumb` one; `NO_COLOR` still wins. | — | — |
| `TERM` | The terminal type, such as `dumb`. | — | — |
| `COLUMNS` | The width in columns that a table must fit, when it is a positive number. | — | — |
| `HOME` | The home directory; the default data directory is under it. | — | — |
| `USER` | The user the environment claims, recorded as the self-reported actor; a claim, not an identity. | — | — |
| `USERNAME` | The claimed user when the one above is unset, empty or not UTF-8, on every platform. | — | — |
| `CLAUDE_CONFIG_DIR` | Claude Code's configuration directory, where `setup` installs the skill. | `$HOME/.claude` | — |
| `CODEX_HOME` | Codex's home; `setup` installs for Codex when it exists. | `$HOME/.codex` | — |
<!-- end generated -->

Unset, the output format is `auto` (`--format auto|table|json`, `--json`),
logging is at `warn` (try `debug`), color is on for a terminal, tables fit
the terminal's width (`COLUMNS`, else the size the terminal reports), and
the audit log records no actor. A `CANON_LOG` that does not parse is
reported once as a warning and logging stays at `warn`.

The environment is read once at start. An empty variable counts as unset
(`CANON_LOG=` logs at `warn`).

The data directory holds the audit log, `audit.jsonl`; a mutating command
appends a `started` line before it runs and an `outcome` line after it
finishes. `.audit.lock` is its lock file. Every file is `0600` and the
directory `0700` on Unix. Reading commands (`lint`, `status` without `--report`, `inbox list`
and `inbox show`, and their MCP tools) create and change no file there
(STD-01 R31). The directory's built-in SQLite inbox store, `store.db`, with
its `-wal` and `-shm`, holds the [inbox](#inbox). The operator's own
`config.toml` is never written by canon and can name a
[command backend](#a-command-backend) for the inbox instead.

## Audit log

`audit.jsonl` holds two JSON lines per command that changes a record, with
one `id`: a `started` line written before the command runs and an `outcome`
line after (`phase`). A line records when (`at`), the surface (`cli` or
`mcp`), the actor the environment claims (`self_reported_actor`: `USER`,
else `USERNAME`, on the command line; the client's name through a tool;
written as `<invalid>` when it is not a plain identifier), the effective
user id (`euid`), the command, and on the outcome line its `status`, the
record it acted on (`target`), the error `code` on failure and
`duration_ms`. It never holds an argument value or an error message. Lines
are written in `format` 6, the cw-kit's audit format; lines an earlier build
wrote in an earlier format stay readable.

If the started line cannot be written, the command runs nothing and fails
with `audit_start_failed`. If the outcome line cannot be written, the
command has already run: it succeeds or fails on its own and prints
`warning: the audit line for `<command>` was not written: <reason>` on
stderr after its output.

## Troubleshooting

Exit status is 0 on success, 1 when a command fails and 2 on a usage error;
the kit maps each kind of failure to its code.
The data directory is `--root <DIR>`, else `CANON_ROOT`, else
`$HOME/.canon`. If the CLI refuses a file's permissions, follow the remedy
in the error. The CLI creates its own directories and files with owner-only
modes on Unix.
