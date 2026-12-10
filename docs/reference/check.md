---
type: guide
summary: Command reference for canon check and canon audit, running the vendored integrity and rule checks, baseline comparison and pin distance reporting.
reader: "Someone running vendored canon checks locally or in CI, or interpreting check failures and pin distances"
question: "How does canon check verify your vendored standards, compare findings against a baseline, and report pin distances?"
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Check

Run `canon check` to execute your vendored `check.sh` integrity and rule checks and, when a canon mirror or clone is available, report how far each pinned standard is from the canon.

`canon check` writes nothing to your repository and is not audited.

## Contents

- [Running a check](#running-a-check)
- [Integrity checks and CI dependencies](#integrity-checks-and-ci-dependencies)
- [Comparing findings with canon.baseline](#comparing-findings-with-canonbaseline)
- [Counting findings with canon audit](#counting-findings-with-canon-audit)
- [Pin distance reporting](#pin-distance-reporting)
- [Locking and concurrent edits](#locking-and-concurrent-edits)
- [Output, exit codes and refusals](#output-exit-codes-and-refusals)

## Running a check

From the repository root, run `canon check` to check your working tree, or pass `--canon` and `--to` to measure pins against a specific canon revision:

```sh
canon check
canon check --canon . --to HEAD --json
```

| Flag | Default | Effect |
|---|---|---|
| `--to <REV>` | Mirror's `origin/HEAD`, or `HEAD` of `--canon` | Canon commit to measure pins against |
| `--canon <DIR>` | None (uses mirror from `canon fetch`) | Local canon clone to read instead of the mirror |
| `--dir <DIR>` | `.` | Repository root containing `canon.toml` |

`check` runs `sh ./<path>/check.sh` from the repository root, where `[adopt] path` (default `docs/standards`) names the vendored directory.

### Trust boundary and containment

`check` runs whatever `check.sh` sits in your working tree, expected to be the script `canon sync` generated. The launcher does not verify `check.sh` against `SHA256SUMS`; it only refuses a `check.sh` that is a symbolic link or has a link on the path to it (`path_link`).

The integrity checks — verifying vendored files against `SHA256SUMS`, checking `canon.lock` against the bound hash, and checking the managed block — run inside `check.sh` itself. A modified `check.sh` therefore executes before anything checks it.

To bound the child without authenticating it, `check` runs `check.sh` in its own process group with a 600-second deadline, a 1 MiB merged output cap, and an allow-listed environment (`PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR` only).

Only run `check` in a checkout whose script you trust, and review every sync diff like a dependency bump. The [MCP](mcp.md) `check` tool runs the same script with the server's access, so the same trust applies.

## Integrity checks and CI dependencies

The integrity stage (manifest verification, lock binding and managed-block check) needs no network and no `git`. It runs in an adopter's CI without access to the canon, even when the canon is private.

Running `sh <path>/check.sh` directly — or `canon check` with no mirror and no `--canon` — uses only POSIX `sh`, `sha256sum` or `shasum`, and standard text tools.

Each generated `check.sh` embeds the SHA-256 of the `canon.lock` that the same sync wrote in its `# canon-lock-sha256:` line. It fails offline (exit 1) when `canon.lock` is missing or differs (`<path>/canon.lock differs from the lock this check.sh was generated for`), even if `SHA256SUMS` was edited to match.

`check.sh` does not ask whether the locked commit exists on the canon's URL. `canon sync` refuses to write an unpublished lock ([Fetch and sync](adopt.md#fetch-and-sync)), and `canon status` audits pins already written ([Status](status.md)). Neither the integrity stage nor `canon check`'s pin read clones or fetches the canon.

Selected rule scripts run only after the integrity stage passes, and they keep their own dependencies. A script may call `git` (the STD-11 script does when `git` is available, with a fallback) or reach a network; `check.sh` neither provides nor blocks that, so the full run is offline and git-free only when the selected scripts are.

If you adopt a standard with a Python script (`checks/<name>.py`), `python3` must be on `PATH`. `check.sh` runs it as `python3 -I -B <script>`; a missing `python3` is recorded as a check that cannot run (exit 2 when no other script produces findings, never treated as findings).

## Comparing findings with canon.baseline

When a `canon.baseline` file sits beside `canon.toml` ([format.md §7.1](../format.md#71-canonbaseline)), `check.sh` compares script output against it using `sh` and `awk`, requiring no `canon` binary. Without `canon.baseline`, any finding fails.

`check.sh` counts finding lines (`STD-nn §Rn <path>[:<line>]: <what>`) by rule and path and applies these outcomes:

| Situation | Exit | Behaviour |
|---|---|---|
| More findings than baseline entry, or no entry | 1 | Fails and prints each excess or unrecorded finding on stderr |
| Fewer findings than entry (including zero) | 0 | Passes and prints a notice that the baseline can be lowered |
| Script exits 1 with no finding line printed | 1 | Fails even with a baseline |
| `canon.baseline` is a symlink or not a regular file | 2 | Fails before running rule scripts |
| Unreadable baseline, malformed line (including CRLF), or duplicate key | 2 | Reported as cannot run (unless paired with an unstructured exit-1 script) |

If a baseline read or parse error occurs alongside a script that exits 1 without printing a finding line, the script failure takes precedence: `check.sh` exits 1 while keeping the baseline diagnostic. Otherwise, the baseline error exits 2, even when a script prints structured findings.

`canon lint` validates `canon.baseline` for entries whose rule has no `[[adopt.deviation]]` (`baseline_no_deviation`), malformed lines (`baseline_malformed`) and repeated rule-and-path keys (`baseline_duplicate`). It does not yet write the file or verify that an entry was not raised.

## Counting findings with canon audit

```sh
canon audit
canon audit --standard STD-01 --json
```

`audit` counts the findings a repository has, per rule. It runs the
repository's generated `check.sh`, and so each portable script selected for
it, exactly as [`canon check`](#running-a-check) runs it (the same refusals, the same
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
could not run (exit 2, a signal or the deadline), including a script that
could not run while another printed findings (in that mixed case, `check.sh`
exits 1); a script that exits 1 without a finding line, which `check.sh`
marks with a `canon check: cannot run` line (`check_cannot_run`, exit 2)
even when another script printed findings and `check.sh` itself exits 1; or
`check.sh` refusing the run before any script ran, which prints a
`canon check: FAIL:` line, as for a vendored file changed by hand or a
missing managed block (`check_failed`, exit 1). An unreadable
declaration or vendored copy is refused as `resolve` refuses it, before any
script runs. It writes nothing,
stores nothing and is not in the audit log. Like `check`, the MCP `audit`
tool is annotated as one that may write, because it runs code the client
cannot see.

## Pin distance reporting

When a canon is reachable — either the mirror `canon fetch` filled or a local clone passed with `--canon <dir>`, at its default commit or `--to <rev>` — `check` reports each pin's distance from that commit. It never fetches.

| Distance | Meaning |
|---|---|
| `current` | Same version and matching directory tree hash |
| `behind` | Later canon version with binding changes, or an unreadable pinned tree |
| `inapplicable` | Later format 2 version whose changes leave your binding parts unchanged |
| `editorial` | Same version with different bytes, by the standard directory's tree hash |
| `ahead` | Canon commit holds an earlier version than `canon.lock` |
| `missing` | Canon commit has no such standard |
| `unreadable` | Canon's copy of the standard has no version this tool reads |

Every pin that is not `current` prints a warning, and an `ahead` pin warns that the mirror may be older than `canon.lock`.

Without `--to` or `--canon`, a missing mirror or an unreadable mirror or canon (such as an unsupported URL, no `origin/HEAD`, or an invalid canon `canon.toml`) skips pin distances, explains why in a notice, and continues toward `check.sh`. The later lock and pin recheck and post-script stamp can still refuse with `concurrent_edit`.

With an explicit `--to` or `--canon`, the chosen revision or clone must be readable. Otherwise `check` refuses before running `check.sh` and prints no payload: exit 1 (including `canon_not_fetched` when `--to` is used without a mirror) or exit 2 when `--to` without `--canon` uses a URL that names no mirror (`canon_url_unsupported` or `canon_url_invalid`).

### How canon.lock is read for pin distances

| `canon.lock` state | Effect on pin measurement and script run |
|---|---|
| Regular file over 4 MiB | Prints a notice that pins are not measured; if still oversized at the locked recheck, `check.sh` runs with pin distances unavailable |
| Size flips across 4 MiB between initial read and locked recheck | Refuses with `concurrent_edit` before launching `check.sh` (in either direction) |
| Unsupported format version | Refuses with `format_unsupported` (exit 1, no payload) before launching `check.sh` |
| Symlink, FIFO or other I/O error | Refuses before launching `check.sh` (`path_link`, `path_not_regular` or `io_failed`) |
| Missing | Supplies no pins; with generated `SHA256SUMS`, `check.sh` reports an integrity failure |
| Malformed TOML | Supplies no pins without a lock-read notice (`standards` is `[]`); `check.sh` verifies bytes against `SHA256SUMS` without parsing TOML |

## Locking and concurrent edits

`check` reads `canon.toml` and `canon.lock` and measures pin distances before taking any repository lock.

Before launching `check.sh`, it takes a shared repository lock to recheck `canon.lock`, verify format 2 staleness (`checks_stale`) and `canon.toml` bytes, and stamp what a sync writes (`canon.toml`, the vendored directory and the instruction file).

It releases the lock while `check.sh` runs, then takes the shared lock again afterwards to stamp those paths once more.

`check` refuses with `concurrent_edit` — withholding the script's result and printing no payload — if pins changed during measurement, a writer holds the lock at either point, or the two stamps differ because a `sync`, `adopt` or outside edit changed a stamped file while `check.sh` ran. A `sync` that writes nothing leaves the result standing; wait for the writer to finish and run `canon check` again.

## Output, exit codes and refusals

Whenever `check.sh` runs, its output appears first on stdout and any failure follows it. Output past the 1 MiB cap, output whose tail may be missing because a process held the pipe open, and processes left behind that could not be stopped each produce a warning.

With `--json`, `check` returns one object:

| Field | Value |
|---|---|
| `root` | Repository root, as given |
| `path` | Vendored directory relative to root |
| `exit` | Script exit code, or `null` when it did not exit on its own |
| `lines` | Script stdout and stderr merged, one entry per line |
| `canon` | `{"url", "commit"}` measured against, or `null` when unavailable |
| `standards` | Array of `{"id", "pinned", "current", "distance"}` |

### Exit codes and refusals

| Exit | Code | Payload | Cause |
|---|---|---|---|
| 0 | — | yes | Vendored copy intact, managed block valid and rule checks clean |
| 1 | `check_failed` | yes | Changed, added or removed file; mismatched `canon.lock`; missing or altered block; or rule findings |
| 2 | `check_cannot_run` | yes | Script exited 2 (or another code besides 0 or 1), no SHA-256 tool, signal, 600 s deadline or interrupted |
| 2 | `check_cannot_run` | no | Missing `<path>/check.sh` (run `canon sync`), or `sh` could not be started |
| 2 | `canon_url_unsupported`, `canon_url_invalid` | no | Explicit `--to` without `--canon` whose declared URL names no mirror |
| 1 | `path_link` | no | `check.sh` (or a directory on its path) or `canon.lock` is a symbolic link |
| 1 | Lint code | no | Declaration rejected by `canon lint` (including an unsupported `[adopt] format`) |
| 1 | `format_unsupported` | no | `canon.lock` uses a format this tool does not read (a missing lock is not this) |
| 1 | `checks_stale` | no | Format 2 `check.sh` was generated for another effective profile or decline list |
| 1 | `concurrent_edit` | no | Writer holds repository lock, pins changed before launch, or stamped files changed while `check.sh` ran |
| 1 | `canon_not_fetched` or canon read code | no | Explicit `--to` or `--canon` could not be read |
