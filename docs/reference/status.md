---
type: guide
summary: Command reference for canon status, reporting adopter pins, integrity, upkeep cadence, inbox counts and markdown status reports.
reader: "Someone maintaining a canon who audits adopter pins, integrity, upkeep cadence, inbox backlog or status reports"
question: "How does canon status report adopter pins, offline integrity, upkeep cadence, inbox counts and Markdown reports?"
created_date: 2026-12-10
updated_date: 2026-12-18
---

# Status

Run `canon status` in a canon repository to read the canon at one commit and audit every declared adopter's pins, integrity, upkeep cadence and inbox backlog offline.

## Contents

- [Reading canon and adopter status](#reading-canon-and-adopter-status)
- [Writing Markdown reports](#writing-markdown-reports)
- [Pin distances and format 2 reviews](#pin-distances-and-format-2-reviews)
- [Auditing unpublished pins](#auditing-unpublished-pins)
- [Check scripts and baselines](#check-scripts-and-baselines)
- [Offline integrity and managed-block checks](#offline-integrity-and-managed-block-checks)
- [Upkeep cadence and inbox counts](#upkeep-cadence-and-inbox-counts)
- [Output, unread reasons and refusal codes](#output-unread-reasons-and-refusal-codes)

## Reading canon and adopter status

Point `--clones` at the directory holding your adopters' local clones, or pipe `--json` to `jq` to filter results:

```sh
canon status --clones ..
canon status --clones .. --json | jq '.adopters[] | select(.state == "unread")'
```

| Flag or argument | Default | Effect |
|---|---|---|
| `[DIR]` | `.` | Canon repository root |
| `--rev <REV>` | `HEAD` | Canon commit, branch or tag to read |
| `--clones <DIR>` | none | Directory holding adopter clones at `<clones>/<name>` |
| `--closed-task <ID>` | none | Task id confirmed closed for format 2 debt checks (repeatable) |
| `--report <DIR>` | none | Write `STD-nn.md` pages and `matrix.md` to this directory |

`status` reads the canon at `--rev` and each `[[canon.adopter]]` from `<clones>/<name>` using git objects, at `origin/<branch>` or `origin/HEAD` when no branch is set. Where clones sit belongs to the machine, not the canon, so `--clones` is a flag rather than a `canon.toml` key; without it, no adopter is read.

`status` fetches nothing and runs no adopter checks; without `--report` it writes nothing and is not audited. Each adopter reflects its clone's last fetch: `ref` names the ref read, and `fetched` gives its newest reflog entry's timestamp in RFC 3339 UTC. A no-op fetch leaves `fetched` unchanged, and it is `null` when unknown (including when that reflog entry set a different commit than the one read).

It exits 0 whatever it finds, including unread adopters and canon lint errors; use `--json` and `jq` to choose what to act on.

## Writing Markdown reports

Pass `--report <DIR>` to write one `STD-nn.md` page per standard and one `matrix.md` overview into `<DIR>` from the same reading.

The pages report each standard's lifecycle, subgroups, adopter pins and distances, declines, deviations and contested rules. A rule is contested when waivers in two or more adopters are not copies of one another; a deviation with `from` counts together with the decision it copies as one.

A report directory inside a standard directory is refused with `report_inside_standard`. Report generation is audited in `audit.jsonl`, while a plain status read is not. The owner chooses where to keep and commit snapshots.

## Pin distances and format 2 reviews

For each adopter pin, `status` computes `current` (the canon's version), `behind` (`current` minus `pinned`, negative when ahead) and `distance` — the same measure [canon check](check.md) reports:

| Distance | Meaning |
|---|---|
| `current` | Same version and matching tree hash (or equal version without `canon.lock`) |
| `behind` | Later canon version with binding changes |
| `inapplicable` | Format 2: later canon version leaving this adopter's binding rules and principles unchanged |
| `editorial` | Same version with different bytes (lock tree id differs, or lock records none) |
| `ahead` | Canon holds an earlier version than the pin |
| `missing` | Standard does not exist in the canon |
| `unreadable` | Canon's version is not a positive integer without leading zeros (`03` is unreadable) |

Without a `canon.lock`, pins come from each vendored standard's frontmatter, and an equal version reads `current`.

In format 2, an adopter's `findings` array reports decisions and declarations needing review — including `decline_due` for a decline needing review, `debt_due` for an expired debt, and undeclared profiles (`profile_undeclared`) or retired standards (`standard_retired`). Each finding also prints as a warning on stderr. A `citation_scan_incomplete` finding means at least one tracked blob is unavailable locally, so citation coverage may be incomplete; other adopter data remains available, and status does not fetch them.

Date-based debts are checked against today's UTC date, while task-based debts use the ids you pass with `--closed-task <ID>` so `status` stays offline. `principles_distance` reports whether the adopter's active principles are `current` or `behind`.

## Auditing unpublished pins

`published` checks whether an adopter's `locked_commit` is reachable from the canon repository's local `refs/remotes/origin/*` refs, using no network:

| `published` | Meaning |
|---|---|
| `true` | `locked_commit` is reachable from at least one `refs/remotes/origin/*` ref |
| `false` | Not reachable from local `origin` tracking refs (unpushed commit, tag-only commit, or stale local fetch) |
| `null` | Unread adopter, no `canon.lock`, unreadable pin, no `origin` ref, or shallow canon clone where no `origin` ref reaches the commit |

In a shallow canon clone, a graft can cut off ancestry, so an unreachable pin reads `null` while a pin an `origin` ref does reach still reads `true`.

Because this audit reads local refs as of the canon repository's last fetch and does not check tags, run `git fetch origin` in the canon first and verify the source (including tags) before concluding a pin is unpublished.

Each adopter with `published: false` prints a stderr warning naming the commit and shows `no` in the `PUBLISHED` column. The Orbit plugin's `canon.status` lists these adopters under `unpublished`.

## Check scripts and baselines

For each adopter it reads, `status` also shows the code the adopter would run and the debt it has recorded, from git objects, without running the adopter's scripts:

- `scripts` lists each file under `checks/` of a standard the adopter pins that differs between its vendored copy and the canon at `--rev`, as `{"path", "change"}`: `added` (the canon has it, the copy does not), `changed` (other bytes) or `removed` (the copy has it, the canon does not). A script can change with no version change, so a pin that reads `current` can still list one. A standard the canon does not hold is not compared.
- `baseline` lists the total its `canon.baseline` at the ref records for each rule, as `{"rule", "count"}`, sorted by standard ID (shorter IDs first, then lexicographically) and numeric rule number, summed over every path. This order is independent of line order in a valid baseline. An adopter with no `canon.baseline` has an empty list. A file that cannot be read leaves the list empty and gives `baseline_error` the reader's code; the field is absent otherwise.

Both lists are empty for an unread adopter. In table and auto modes they print as warnings on stderr, one line per adopter for each list, cut at 20 entries; `--json` has them whole.

## Offline integrity and managed-block checks

`integrity` judges what the adopter's `check.sh` would say directly from git objects, returning `{"state", "paths", "paths_omitted"}` with at most the first 20 failing paths in `paths`:

| `integrity.state` | Meaning |
|---|---|
| `ok` | Every file matches `SHA256SUMS`, none is unlisted, `check.sh` and its bound lock match, and the block is present |
| `tampered` | File differs, is missing or unlisted, exceeds the size cap or has a non-plain name, or the managed block is missing or altered |
| `not_checked` | Neither `SHA256SUMS` nor `check.sh` is present |
| `legacy_layout` | Intact copy in the pre-format-1 single-file layout |

Every line of `SHA256SUMS` is verified, including duplicate paths; a line without 64 hex digits lists its file without verifying it, matching `sha256sum -c`.

Two checks are stricter than `check.sh`: git objects cannot follow links, so a symlink or submodule in the vendored copy always fails here, and a CRLF `SHA256SUMS` counts its files as listed here where `check.sh` reports them unlisted.

`block` reports whether the instruction file (following symlinks inside the repository and reading raw bytes) holds the managed block as the vendored `check.sh` reads it: using that script's markers (current markers, or the umbrella's in older scripts), from the first begin line to the first end line after it. Newer generated scripts also bind those block bytes to the digest embedded in `check.sh`; older scripts check markers only.

## Upkeep cadence and inbox counts

`upkeep` reports `{"every", "changes", "due", "since", "unknown"}`. `since` is the last commit touching `<path>/UPKEEP.md` (deleting it counts as a pass), and `changes` sums each standard's version bumps since then — a standard added since counts its full version, and with no prior commit every version counts.

A pass is `due` once `changes` reaches `[canon.upkeep] every`; without `[canon.upkeep]`, `every` and `due` are `null`. In a shallow clone, history stops at the graft, so `changes` and `due` are `null` and `unknown` is `"shallow_clone"`.

`inbox` reports `{"gap", "miss", "correction", "oldest", "bad", "error"}`: the canon's unresolved items ([Inbox](inbox.md): open and drafted) by kind, the first filed item in `oldest` (`{"id", "kind", "filed"}`, or `null` when none), and isolated bad rows across any canon in `bad`, from the built-in store or configured command.

With the built-in store, a missing store reads as empty and is not created. If the inbox cannot be read, its counts are `null`, `error` holds the code, and the rest of the reading stands.

## Output, unread reasons and refusal codes

In table and auto modes, `status` prints one row per adopter and pin with columns `ADOPTER`, `STANDARD`, `PINNED`, `CANON`, `DISTANCE`, `INTEGRITY`, `BLOCK` and `PUBLISHED`. The notice on stderr summarizes the commit, lint counts, adopters read and unread, upkeep status and unresolved inbox items.

With `--json`, the top-level object contains:

| Field | Value |
|---|---|
| `dir` | Canon repository root, as given |
| `commit` | Full commit id read |
| `lint` | `{"ok", "error_count", "warning_count"}`; run `canon lint --rev` to list problems |
| `standards` | Array of `{"id", "version", "tree"}` |
| `adopters` | Array of adopter objects (fields below) |
| `upkeep` | `{"every", "changes", "due", "since", "unknown"}` |
| `inbox` | `{"gap", "miss", "correction", "oldest", "bad", "error"}` |

Each entry in `adopters` contains:

| Field | Value |
|---|---|
| `name`, `clone`, `ref`, `commit`, `fetched` | Adopter name, `<clones>/<name>` (or `null`), ref read, commit id and RFC 3339 UTC reflog time |
| `state` | `"read"` or `"unread"` |
| `reason`, `error`, `detail` | Why unread (table below), reader error code, and unsupported-format sentence (`null` otherwise) |
| `lock`, `locked_commit`, `published` | Whether `canon.lock` exists, its pinned commit, and origin-reachability audit (`null` when unread) |
| `pins` | Array of `{"id", "pinned", "current", "behind", "distance"}` (empty when unread) |
| `integrity`, `block` | Integrity object and managed-block boolean (`null` when unread) |
| `scripts` | Array of `{"path", "change"}` (`"added"`, `"changed"` or `"removed"`) for check scripts that differ from the canon's; empty when none or unread |
| `baseline` | Array of `{"rule", "count"}`, the total `canon.baseline` records per rule; empty without one or when unread |
| `baseline_error` | Reader error code when `canon.baseline` could not be read; omitted otherwise |
| `findings` | Format 2 review findings (`decline_due`, `debt_due`, etc.); omitted when empty |
| `principles_distance` | Format 2 active principles distance (`"current"` or `"behind"`); omitted when none |

### Unread adopter reasons

| `reason` | Cause |
|---|---|
| `no_clones` | `--clones` was not passed |
| `not_cloned` | No git repository exists at `<clones>/<name>` |
| `ref_unavailable` | The clone has no commit at `origin/<branch>` or `origin/HEAD` |
| `not_adopting` | No `canon.toml` at the ref, invalid UTF-8 or unparseable TOML, or no `[adopt]` table |
| `unreadable` | Reader failed; `error` holds the code (below) |

For `reason: "unreadable"`, `error` can be `adopter_name_invalid` (name is not one plain path segment; `/`, `\` and `:` are refused), `path_outside_root` (`[adopt] path` leaves the repository), `file_too_large` (`canon.toml` exceeds the 4 MiB cap), a `git` error code, or `format_unsupported` (clone's `canon.toml` or `canon.lock` uses an unsupported format).

When `error` is `format_unsupported`, `detail` names the file, the format found and the format this tool reads; the same sentence prints on stderr as a warning, and the adopter is not read from other data. For all other cases, `detail` is `null`.

### Command refusal codes

`status` fails (non-zero exit) only when the canon itself cannot be read at `--rev` or when `--report` cannot be written; canon lint findings in the standards exit 0 with `lint.ok: false`.

| Code | Cause |
|---|---|
| `canon_not_found` | No `canon.toml` or no `[canon]` table at `--rev` |
| `config_invalid` | Canon's `canon.toml` at `--rev` is not valid UTF-8 or does not parse |
| `format_unsupported` | Canon's `canon.toml` at `--rev` declares an unsupported `[canon]` or `[adopt]` format |
| `rev_unknown`, `rev_invalid` | `--rev` names no commit or is not a valid revision |
| `report_inside_standard` | `--report <DIR>` resolves inside a standard directory |
