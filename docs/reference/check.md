---
type: guide
summary: Command reference for canon check (including --by-rule) and canon baseline, running the vendored integrity and rule checks, writing and comparing the baseline, and pin distance reporting.
reader: "Someone running vendored canon checks locally or in CI, or interpreting check failures and pin distances"
question: "How does canon check verify your vendored standards, count findings per rule, compare findings against a baseline, refuse a raised baseline, and report pin distances, and how does canon baseline write it?"
created_date: 2026-12-10
updated_date: 2027-01-01
---

# Check

Run `canon check` to execute your vendored `check.sh` integrity and rule checks and, when a canon mirror or clone is available, report how far each pinned standard is from the canon.

`canon check` writes nothing to your repository and is not audited.

## Contents

- [Running a check](#running-a-check)
- [Integrity checks and CI dependencies](#integrity-checks-and-ci-dependencies)
- [Comparing findings with canon.baseline](#comparing-findings-with-canonbaseline)
- [Counting findings with --by-rule](#counting-findings-with---by-rule)
- [Writing canon.baseline with canon baseline](#writing-canonbaseline-with-canon-baseline)
- [Refusing a raised baseline with --base](#refusing-a-raised-baseline-with---base)
- [Pin distance reporting](#pin-distance-reporting)
- [Declaration checks](#declaration-checks)
- [Locking and concurrent edits](#locking-and-concurrent-edits)
- [Output, exit codes and refusals](#output-exit-codes-and-refusals)

## Running a check

From the repository root, run `canon check` to check your working tree, or pass `--canon` and `--to` to measure pins against a specific canon revision:

```sh
canon check
canon check --canon ../my-canon --to HEAD --json
```

| Flag | Default | Effect |
|---|---|---|
| `--to <REV>` | Mirror's `origin/HEAD`, or `HEAD` of `--canon` | Canon commit to measure pins against |
| `--canon <DIR>` | None (uses mirror from `canon fetch`) | Local canon clone to read instead of the mirror |
| `--base <REV>` | None | Repository commit whose `canon.baseline` may not be exceeded ([Refusing a raised baseline](#refusing-a-raised-baseline-with---base)) |
| `--by-rule` | `false` | Count findings per rule with their files and baseline totals; cannot be combined with `--to`, `--canon` or `--base` ([Counting findings with --by-rule](#counting-findings-with---by-rule)) |
| `--standard <STD-nn>` | Every adopted standard | With `--by-rule` only: keep the rows and findings of these standards ([Counting findings with --by-rule](#counting-findings-with---by-rule)) |
| `--dir <DIR>` | `.` | Repository root containing `canon.toml` |

`check` runs `sh ./<path>/check.sh` from the repository root, where `[adopt] path` (default `docs/standards`) names the vendored directory.

### Trust boundary and containment

`check` runs whatever `check.sh` sits in your working tree, expected to be the script `canon sync` generated. The launcher does not verify `check.sh` against `SHA256SUMS`; it only refuses a `check.sh` that is a symbolic link or has a link on the path to it (`path_link`).

With a format 2 lock, it first checks the generated-check record and declared config for freshness — that `check.sh` carries the record for the effective profile and decline list and `canon.toml` is unchanged — refusing a stale generation with `checks_stale` (a changed `canon.toml` with `concurrent_edit`) before launch (see [Locking and concurrent edits](#locking-and-concurrent-edits)). This preflight does not authenticate the script's complete contents against `sync` output; a modified script that retains the expected record can still run.

The integrity checks — verifying vendored files against `SHA256SUMS`, checking `canon.lock` against the bound hash, and checking the managed block — run inside `check.sh` itself.

To bound the child without authenticating it, `check` runs `check.sh` in its own process group with a 600-second deadline, a 1 MiB combined output and display cap (stdout and stderr are captured separately up to 1 MiB each — at most 2 MiB held transiently during capture — so either stream alone may use the full 1 MiB, while combined output past 1 MiB is marked truncated and trimmed to 1 MiB before counting, display or baseline writes, keeping up to the first 64 KiB of stderr and trimming stdout when needed after scanning all captured stderr for cannot-run and refusal diagnostics), and an allow-listed environment (`PATH`, `HOME`, `LANG`, `LC_ALL` and `TMPDIR` only). Plain `check` displays stdout lines, then stderr lines; `--by-rule` and `baseline` read findings from stdout alone.

Only run `check` in a checkout whose script you trust, and review every sync diff like a dependency bump. The [MCP](mcp.md) `check` tool runs the same script with the server's access, so the same trust applies.

## Integrity checks and CI dependencies

The integrity stage (manifest verification, lock binding and managed-block check) needs no network and no `git`. It runs in an adopter's CI without access to the canon, even when the canon is private.

The integrity stage uses only POSIX `sh`, `sha256sum` or `shasum`, and standard text tools, whether you run `sh <path>/check.sh` directly or through `canon check`.

Each generated `check.sh` embeds the SHA-256 of the `canon.lock` that the same sync wrote in its `# canon-lock-sha256:` line. It fails offline (exit 1) when `canon.lock` is missing (`<path>/canon.lock is missing`) or differs (`<path>/canon.lock differs from the lock this check.sh was generated for`), even if `SHA256SUMS` was edited to match.

`check.sh` does not ask whether the locked commit exists on the canon's URL. `canon sync` refuses to write an unpublished lock ([Fetch and sync](adopt.md#fetch-and-sync)), and `canon status` audits pins already written ([Status](status.md)). Neither the integrity stage nor `canon check`'s pin read clones or fetches the canon.

Selected rule scripts run only after the integrity stage passes, and they keep their own dependencies. A script may call `git` (the STD-11 script does when `git` is available, with a fallback) or reach a network; `check.sh` neither provides nor blocks that, so the full run is offline and git-free only when the selected scripts are.

If you adopt a standard with a Python script (`checks/<name>.py`), `python3` must be on `PATH`. `check.sh` runs it as `python3 -I -B <script>`; a missing `python3` is recorded as a check that cannot run (exit 2 unless a finding fails the run, and never treated as a finding).

## Comparing findings with canon.baseline

When a `canon.baseline` file sits beside `canon.toml` ([format.md §7.1](../format.md#71-canonbaseline)), `check.sh` compares script output against it using `sh` and `awk`, requiring no `canon` binary. Without `canon.baseline`, a script that exits 1 with a finding line fails the run.

`check.sh` prints the finding lines emitted by rule scripts to stdout, then compares them with `canon.baseline`. It prints per-rule/path comparison diagnostics to stderr and applies these outcomes:

| Situation | Exit | Behaviour |
|---|---|---|
| More findings than baseline entry, or no entry | 1 | Fails; finding lines stay on stdout, and a per-rule/path comparison diagnostic is printed on stderr |
| Fewer findings than entry (including zero) | 0 | Passes and prints a notice on stderr that the baseline can be lowered |
| Script exits 1 with no finding line printed | 2 | Reported as cannot run, with or without a baseline; exit 1 only if findings also fail the run |
| `canon.baseline` is a symlink or not a regular file | 2 | Fails before running rule scripts |
| Unreadable baseline, malformed line (including CRLF), or duplicate key | 2 | Reported as cannot run |

A baseline error exits 2 even when a script prints structured findings. When a baseline read or parse error comes with a script that exits 1 without printing a finding line, the run exits 2 with both diagnostics.

Without a baseline error, findings that fail the run take precedence over a script that cannot run: `check.sh` exits 1 and prints the cannot-run line with them. For that same run, plain `canon check` reports `check_failed` (exit 1), and [`canon check --by-rule`](#counting-findings-with---by-rule) reports `check_cannot_run` (exit 2).

`canon lint` validates `canon.baseline` for entries whose rule has no `[[adopt.deviation]]` that covers that live rule (`baseline_no_deviation`), malformed lines (`baseline_malformed`) and repeated rule-and-path keys (`baseline_duplicate`). A deviation pinned at or below a reissued number's `until` does not cover the live rule ([format.md §7.1](../format.md#71-canonbaseline)). [`canon baseline`](#writing-canonbaseline-with-canon-baseline) writes the file, and [`canon check --base`](#refusing-a-raised-baseline-with---base) refuses an entry raised since a base commit.

## Counting findings with --by-rule

```sh
canon check --by-rule
canon check --by-rule --standard STD-01 --json
```

`canon check --by-rule` counts the findings a repository has, per rule. It runs the
repository's generated `check.sh`, and so each portable script selected for
it, through the same launcher [`canon check`](#running-a-check) uses (the same
launch refusals, the same vendor-generation stamp, and the same process group,
600-second deadline, 1 MiB combined output cap and allow-listed environment), then
applies the report's own declaration and baseline stamp comparisons described
below, and reads the finding lines the scripts print on stdout, `STD-nn §Rn
<path>[:<line>]: <what>`. Lines on stderr, and lines that are not of that form, such as `check.sh`'s
own notices, are not
findings: stderr carries diagnostics, including the cannot-run markers. It does not run a script on its own: the integrity stage runs
first, so a vendored file changed by hand stops it. It never fetches and
never reads the canon. It cannot be combined with `--to`, `--canon` or `--base`.

For each rule it prints, one row per rule that has a script or a finding:

| Column | Meaning |
|---|---|
| `RULE` | `STD-nn §Rn` |
| `FINDINGS` | the finding lines printed for the rule |
| `FILES` | the distinct paths among them, a trailing `:<line>` dropped |
| `BASELINE` | the sum of the counts `canon.baseline` holds for the rule, over every path, as read before the scripts ran; 0 with no entry, or with no file when the report stamped it |

A rule has a script when it is live, `check = "portable"` with a `script`
in the vendored `rules.toml`, and the profile in effect applies its part,
as a sync selects the scripts `check.sh` runs. A rule with a script and no
finding is a row with 0 `FINDINGS` and 0 `FILES`; its `BASELINE` can still be
above 0. A rule that has a finding but no such script (a
script printing a rule it does not enforce) is a row too. A rule with
baseline entries but neither is not shown. The text view is the rows, one
per line, with no header when piped. `--standard STD-nn` (repeatable, or
comma-separated) keeps the rows and findings of those standards, which must
be adopted (`standard_not_adopted`) and spelled as an id
(`standard_id_invalid`); every script still runs, so it narrows the output,
not the work. `--standard` without `--by-rule` is a usage error. `--dir`
names the repository's root.

With `--json` the result is `{"root", "path", "rules", "findings",
"total", "limit", "cut", "output_cut"}`: `rules` is a list of `{"rule",
"findings", "files", "baseline"}`; `findings` lists `{"rule", "path",
"line", "message"}` by standard, rule, path and line, at most `limit` (200)
of them; `total` counts every finding of the rows, listed or not; `cut` is
true when `total` is above `limit`, and a notice on stderr says so;
`output_cut` is true when the scripts printed past the output cap or ended
with a pipe still open, so each count is a lower bound, and a warning says
so. `--by-rule` runs only the first declaration read, which can refuse before
the scan (see the stamps below), and not the post-script
[declaration checks](#declaration-checks); it omits `declaration` from its
JSON output. The MCP `check` tool with `by_rule: true` (and `standard`, an array of
ids) returns that same JSON.

Findings never fail it: it exits 0 whatever the scripts found, a finding
over the baseline included.

### Changes during a scan

The report stamps `canon.toml` before it reads the declaration, stamps the
vendor generation (`canon.toml`, the vendored directory and the instruction
file) before it reads the rule list and the `--standard` selection, and stamps
`canon.baseline` and reads it before the scripts run. It then compares the
declaration stamp when the scan returns, the vendor-generation stamp inside the
scan once the scripts have run, and the baseline stamp after a scan that ran to
a count, without taking the repository lock while the tree is read or the
scripts run. The stamps hold each file's kind, size and modification time and,
on Unix, its device, inode and change time. The comparison is
therefore of file metadata, not of bytes, and a rewrite that keeps the
same bytes can also be refused. A complete generation switch between the
rule read and the scan — for example a sync that replaces a clean scripted
rule with another clean scripted rule in the same standard — is therefore
refused with `concurrent_edit` (exit 1, no payload) instead of printing a
zero row for the earlier rule and omitting the later one. `BASELINE` is
the total of the file as read before the scripts ran; a file stamped
absent counts as 0.

The first read of the declaration runs before the scan. When it refuses (a
missing `canon.toml` or `[adopt]` table, an invalid `canon.toml`, a non-warning
`canon lint` finding on `[adopt]`, or a read that fails), the run returns that
refusal with no scan and no comparison. Otherwise, the declaration comparison
refuses with `concurrent_edit` (exit 1, no payload) when it finds `canon.toml`
created, changed or removed since its initial stamp. That comparison runs after
the scan returns but before the scan's own refusal is propagated, so a
declaration change wins even when the scan did not run to a count. The
baseline comparison refuses with `concurrent_edit` (exit 1, no payload) when it
finds `canon.baseline` created, changed or removed since its stamp, but only
once the scripts ran to a count: a refusal of the run itself, including the
vendor-generation comparison inside the scan and described next, comes before
the baseline comparison, whenever the file changed. `check.sh` tests the
baseline's kind before the scripts run and parses it at its comparison after
them. A
baseline that is not a regular file at that test, or that is missing at the
parse (when the start test found one) or malformed there — including a
readable baseline removed or made malformed while the scripts ran, before
the parse — is therefore refused as `check_cannot_run` (exit 2), not
`concurrent_edit`, even though the stamp differs. A baseline already invalid when the command started and unchanged
receives that same `check_cannot_run`. `concurrent_edit` covers a stamped
change the checker did not itself refuse, such as a change after its parse, a
rewrite before its parse that leaves the file well formed, or a removal before
its start test that leaves it running with no baseline. A
`canon.baseline` the report itself cannot read is reported after the
comparison, so it is returned only when the comparison passes. A file absent
at the stamp and absent again at the comparison, but present in between, is
not detected: the scripts may have compared that file
while `BASELINE` counts 0. Detecting it would take a further read during the
run, which the report does not make.

The declaration stamp covers the `canon.toml` entry alone, as the baseline stamp
does below. When `canon.toml` is a directory, `check --by-rule` refuses it as
`path_not_regular` (exit 1, no payload) at the first declaration read, before
anything beneath it is listed, so an unreadable descendant does not change the
refusal. The CLI and the MCP tool share this command. Only the CLI form has a
test for this case.

The stamp covers the `canon.baseline` entry alone: when that entry is a
directory, its contents are not read before the scripts run. An unreadable
directory there is therefore refused by `check.sh` as not a regular file, with
`check_cannot_run` (exit 2) and no payload, before any comparison.

Its other failures are of scripts that did not run to a
count: `check.sh` missing or not generated for this declaration, a lock of
a format this tool does not read, or a write to the vendored files while it
ran (the refusals of `check`, with its codes); a script or `check.sh` that
could not run (exit 2, a signal or the deadline), including a script that
could not run while another printed findings (in that mixed case, `check.sh`
exits 1); `check.sh` finding `canon.baseline` not a regular file at its start test, or
missing, unreadable or malformed at its comparison, which it marks with a `canon check: cannot run`
line (`check_cannot_run`, exit 2); a script that exits 1 without a finding
line, which `check.sh` marks with a `canon check: cannot run` line
(`check_cannot_run`, exit 2)
even when another script printed findings and `check.sh` itself exits 1; or
`check.sh` refusing the run before any script ran, which prints a
`canon check: FAIL:` line, as for a vendored file changed by hand or a
missing managed block (`check_failed`, exit 1). An unreadable
declaration or vendored copy is refused as `resolve` refuses it, before any
script runs. It writes nothing,
stores nothing and is not in the audit log. Like plain `check`, the MCP
`check` tool is annotated as one that may write, because it runs code the
client cannot see.

## Writing canon.baseline with canon baseline

```sh
canon baseline
canon baseline --json
```

To record one deviated rule's current counts, pass it: `canon baseline --admit 'STD-02 §R5'`.

`baseline` runs the scripts exactly as [`canon check --by-rule`](#counting-findings-with---by-rule) runs them, counts the finding lines on stdout by rule and path, and rewrites `canon.baseline` from those counts:

- Each entry is lowered to the current count when that is lower, and removed when it is zero.
- It never adds an entry and never raises one, so a new finding still fails `check.sh` until it is fixed or admitted.
- `--admit <RULE>` (`STD-nn §Rn`, no version) also records that rule's current count for every path it has findings in, adding or raising its entries; its other entries are lowered and removed as above. The rule must have an `[[adopt.deviation]]` in `canon.toml` that covers that live rule (`deviation_missing`); a rule not spelled `STD-nn §Rn` is `rule_invalid`. When `canon.lock` is format 2 and `[renumbering].until` lists the standard, a deviation pinned at or below that version names the retired holder and does not cover the live rule ([format.md §7.1](../format.md#71-canonbaseline)).

The file is written whole, sorted by standard, rule number and path ([format.md §7.1](../format.md#71-canonbaseline)). Bytes that would not change are left alone. When no entry is left the file is removed, and so is one that was already empty; with no file and no entry, none is created. `--dir` names the repository's root. `baseline` never commits.

Before the scripts run it stamps `canon.toml`, `canon.baseline` and the vendored directory, and reads the existing baseline; a malformed or repeated line, or bytes that are not UTF-8, refuses as `baseline_invalid` before anything runs. The scripts run without a lock. It then takes the exclusive repository lock (`concurrent_edit` when another command holds it), refuses with `concurrent_edit` when any stamped path changed, and writes or removes the file only while it still holds the bytes read.

A path stamped absent that is present when `baseline` reads it, or when the scan reads the vendored directory, is refused as `concurrent_edit` at the comparison when it is absent again.

The scan that runs the scripts reads `canon.toml` once more, before they run and without the lock. When that read finds it missing or without an `[adopt]` table, `baseline` refuses `concurrent_edit`, since its first read had found a declaration. A declaration missing at the first read is still refused as `adopt_not_declared` before the scripts run. Any other refusal of that second read keeps its own code.

It refuses, writing nothing, when the scripts do not run to a count, with the codes `check --by-rule` gives (`check_failed`, `check_cannot_run`, `checks_stale` and the rest). It also refuses a run whose output passed the cap or ended with a pipe open (`check_output_cut`), since its counts are only lower bounds.

An admitted path that cannot round-trip through the file format (empty, or containing a tab, carriage return or line feed) refuses as `baseline_path_unrepresentable`; rename the path or fix the check output. The existing baseline is left unchanged, and an absent one stays absent. `check --by-rule` still reports the findings.

A `canon baseline` run is audited whether it writes or refuses, with or without `--admit` ([Audit log](settings.md#audit-log)). The MCP `baseline` tool is a write tool.

With `--json` the result is `{"root", "file", "admitted", "entries", "removed", "changed"}`: `entries` lists the file's `{"rule", "path", "count", "was"}`, `was` being the earlier count or `null` for an admitted new entry; `removed` lists `{"rule", "path", "was"}`; `changed` is false when the file was left as it was. The text view is one row per entry and per removed entry (count 0) with the columns `RULE`, `PATH`, `COUNT` and `WAS`.

## Refusing a raised baseline with --base

```sh
canon check --base HEAD
```

With `--base <REV>`, `check` reads `canon.baseline` and `canon.lock` as the repository's commit `<REV>` holds them, from git objects, and compares that baseline with the working tree's. The base lock is read where the base commit's own `canon.toml` places it, or at the current `[adopt] path` when it has none.

An entry that is new, or holds a higher count than at `<REV>`, is refused with `baseline_raised` (exit 1, no payload, `check.sh` not run) unless its standard's pinned tree in the current `canon.lock` differs from the one at `<REV>`: a moved pin admits the entries of its standard, and each admitted entry prints a warning. A missing base lock counts every pinned standard as moved; an unreadable current lock moves nothing. Lowered and removed entries pass. Counts are compared as exact decimal integers, however many digits they hold, so a raise from 18446744073709551615 to 18446744073709551616, or between two counts past that, is still refused; the refusal message names the exact counts. The `count` and `was` an admitted entry reports in `--json` and the text view are bounded instead: each saturates at 18446744073709551615 when its exact count is past it, as the per-rule `BASELINE` total does.

The base is read before the shared lock is taken, and the comparison runs under it, after the lock recheck and before `check.sh` is launched. A `<REV>` that names no commit refuses as `rev_unknown`, and a base whose `canon.toml` or `canon.lock` does not parse as `base_unreadable`; a directory outside a git repository refuses with git's error. Lines of the base baseline that do not parse are dropped, so their entries count as new.

## Pin distance reporting

When a canon is reachable — either the mirror `canon fetch` filled or a local clone passed with `--canon <dir>`, at its default commit or `--to <rev>` — `check` reports each pin's distance from that commit. It never fetches.

| Distance | Meaning |
|---|---|
| `current` | Same version and matching directory tree hash |
| `behind` | Later canon version not shown to be `inapplicable`: its changes bind you, or they [cannot be compared](#when-a-later-version-cannot-be-compared) |
| `inapplicable` | Later format 2 version whose changes leave your binding parts unchanged |
| `editorial` | Same version with different bytes, by the standard directory's tree hash |
| `ahead` | Canon commit holds an earlier version than `canon.lock` |
| `missing` | Canon commit has no such standard |
| `unreadable` | Canon's copy of the standard has no version this tool reads |

Every pin that is not `current` prints a warning, and an `ahead` pin warns that the mirror may be older than `canon.lock`.

Without `--to` or `--canon`, a missing mirror or an unreadable mirror or canon (such as an unsupported URL, no `origin/HEAD`, or an invalid canon `canon.toml`) skips pin distances, explains why in a notice, and continues toward `check.sh`. The later lock and pin recheck and post-script stamp can still refuse with `concurrent_edit`.

### When a later version cannot be compared

A later version stays `behind` when `check` cannot compare what binds you, for example with a format 1 lock or canon, or with a pinned commit or tree that cannot be read or does not match the lock.

### An explicit revision or clone

With an explicit `--to` or `--canon`, the chosen revision or clone must be readable. Otherwise `check` refuses before running `check.sh` and prints no payload:

| Exit | Cause |
|---|---|
| 1 | The revision or clone cannot be read, including `canon_not_fetched` when `--to` is used without a mirror |
| 2 | The declared URL is invalid (`canon_url_invalid`), or its transport is unsupported when a mirror lookup is required (`canon_url_unsupported`) |

A `--canon <dir>` selection reads that clone directly, so an otherwise valid URL with an unsupported mirror transport does not block it. With `ftp://example.invalid/example`, `--to HEAD` alone exits 2 with `canon_url_unsupported`, while `--canon <readable clone> --to HEAD` succeeds and runs the script.

The declared URL is still validated before an explicit `--canon` clone is read, so an invalid URL refuses with `canon_url_invalid` (exit 2, no payload) even when that clone is readable. Without `--to` or `--canon`, the same unreadable canon only produces a notice and the check continues toward `check.sh`.

### How canon.lock is read for pin distances

| `canon.lock` state | Effect on pin measurement and script run |
|---|---|
| Regular file over 4 MiB | Prints a notice that pins are not measured; if still oversized at the locked recheck, `check.sh` runs with pin distances unavailable |
| Size flips across 4 MiB between initial read and locked recheck | Refuses with `concurrent_edit` before launching `check.sh` (in either direction); a lock that shrinks into an unsupported format refuses with `format_unsupported` |
| Unsupported format version | Refuses with `format_unsupported` (exit 1, no payload) before launching `check.sh` |
| Symlink, FIFO or other I/O error | Refuses before launching `check.sh` (`path_link`, `path_not_regular` or `io_failed`) |
| Missing | Supplies no pins; with generated `SHA256SUMS`, `check.sh` reports an integrity failure |
| Not UTF-8, or not a valid lock | Supplies no pins without a lock-read notice (`standards` is `[]`); `check.sh`, which does not parse the lock, reports an integrity failure because its bytes differ from the generated lock |

## Declaration checks

After `check.sh` finishes, and before it takes the [second stamp](#locking-and-concurrent-edits), `canon check` also reads the adopter's record the same way [`canon lint`](lint.md#the-adopt-declaration) does: the `[adopt]` declaration and, for a format 2 record, the files beside it (profile keys against `vocabulary.toml`, undeclared detected profiles, each deviation and decline decision path and anchor, `check.sh` and `canon.baseline`). A format 1 record checks only the `[adopt]` table.

Every problem found — errors and warnings alike — is printed as a warning on stderr with lint's own code and message (`warning: <code>: <message>`), and returned in `--json`'s `declaration` array (and the MCP `check` tool's response). When the record is sound, `check` prints no extra warning and `declaration` is `[]`.

These problems never change `canon check`'s exit status. Structural errors in `[adopt]` itself (such as an invalid standard id or unsupported format) are still refused before `check.sh` runs.

A failed read of the record after `check.sh` runs is not a refusal either. It concerns the files read only by that post-script check:

- a decision;
- `canon.baseline` without `--base`;
- `vocabulary.toml` or `check.sh`, when the freshness check did not run because `canon.lock` is not a readable format 2 lock.

When the operating system refuses such a read, or the file is over the 4 MiB read cap, the declaration is that one `error` entry: the read error's code (`io_failed` or `file_too_large`) and its message. It is printed as the run's one `warning:` line on stderr.

The repository listing for profile detection is also read after `check.sh` whenever the `[adopt]` declaration is format 2 with a `profile` and `<path>/vocabulary.toml` is readable, regardless of `canon.lock`. This is in addition to the pre-script listing when `canon.lock` is a readable format 2 lock. A listing that fails is that one `error` entry too: its code is `io_failed`, or `path_name_invalid` when a name outside `.git` is not UTF-8.

The `error` entry of a failed read (above) or of a failed listing replaces every other declaration problem of that run, so the record's other checks are not reported then. `canon lint` fails on the same read or listing with the same code.

The report, the pin distances and the exit status stay as `check.sh` gave them (for an unreadable `canon.baseline`, `check.sh` itself exits 2).

The post-script check treats a symlink or non-regular file as absent, so it never becomes a `path_link` or `path_not_regular` entry. A symlinked or non-regular decision file therefore reads as missing: its entry is `deviation_decision_missing` (`<path> does not exist`), not a read error. That entry is reported alongside the record's other declaration problems and does not replace them. `canon lint` still fails on the same file with the same code.

### Reads that refuse the run

Three reads happen before `check.sh` runs and still refuse the run (exit 1, no payload):

- With a readable format 2 `canon.lock`, the freshness check reads `<path>/check.sh` and `<path>/vocabulary.toml`. A symlink (`path_link`), non-regular file (`path_not_regular`), file over 4 MiB (`file_too_large`), unreadable file (`io_failed`), or missing `<path>/vocabulary.toml` (`file_not_found`) refuses the run. (A missing `<path>/check.sh` is refused earlier as `check_cannot_run`, exit 2, no payload.)
- With `--base`, baseline comparison reads `canon.baseline`. A symlink (`path_link`), non-regular file (`path_not_regular`), file over 4 MiB (`file_too_large`), or unreadable file (`io_failed`) refuses the run. (A missing `canon.baseline` counts as empty.)
- With a readable format 2 `canon.lock` and a declared profile, profile detection lists the repository's files, and a listing failure (`io_failed`, or `path_name_invalid` for a name outside `.git` that is not UTF-8) refuses the run as before.

## Locking and concurrent edits

`check` reads `canon.toml` and `canon.lock` and measures pin distances before taking any repository lock.

Before launching `check.sh`, it takes a shared repository lock to recheck `canon.lock`, verify (with a format 2 lock) staleness (`checks_stale`) and `canon.toml` bytes, and stamp what a sync writes (`canon.toml`, the vendored directory and the instruction file, with any links it is reached through).

The repository listing for profile detection runs without the lock, so a slow walk holds up no writer. `check --by-rule` and [`canon baseline`](#writing-canonbaseline-with-canon-baseline) list the files the same way: with a format 2 lock and a declared `profile` they read `canon.lock`, walk the repository, then take the shared lock and read `canon.lock` again. If its pins changed meanwhile, all three commands refuse with `concurrent_edit` before any script runs.

It releases the lock while `check.sh` runs and while it then reads the record for the [declaration checks](#declaration-checks), then takes the shared lock again to stamp those paths once more, so `declaration` and the script's output describe the same stamped files.

The stamps do not cover the decision files, `canon.baseline` or the repository file listing used for profile detection when they lie outside the stamped paths. A change to one of them during the run is not refused, and `declaration` may describe it beside output from before the write.

`check` refuses with `concurrent_edit` — withholding the script's result and printing no payload — if pins changed during measurement, a writer holds the lock at either point, or the two stamps differ because a `sync`, `adopt` or outside edit changed a stamped file while `check.sh` ran or the record was read. A `sync` that writes nothing leaves the result standing; wait for the writer to finish and run `canon check` again.

## Output, exit codes and refusals

When plain `check` reports a run of `check.sh`, its output appears first on stdout and any failure follows it. A run refused as `concurrent_edit` afterwards prints none of that output. Output past the 1 MiB combined cap (or either pipe's 1 MiB cap), output whose tail may be missing because a process held a pipe open, and processes left behind that could not be stopped each produce a warning.

With `--json`, `check` returns one object:

| Field | Value |
|---|---|
| `root` | Repository root, as given |
| `path` | Vendored directory relative to root |
| `exit` | Script exit code, or `null` when it did not exit on its own |
| `lines` | Script stdout lines, then stderr lines, one entry per line |
| `canon` | `{"url", "commit"}` measured against, or `null` when unavailable |
| `standards` | Array of `{"id", "pinned", "current", "distance"}` |
| `base` | With `--base`, `{"rev", "commit", "admitted"}`, `admitted` listing the `{"rule", "path", "count", "was"}` a moved pin admitted; `null` without it |
| `declaration` | Array of `{"severity", "code", "message"}` for problems in `[adopt]` and, for format 2, the files beside it ([Declaration checks](#declaration-checks)); present and `[]` when sound |

### Exit codes and refusals

| Exit | Code | Payload | Cause |
|---|---|---|---|
| 0 | — | yes | Vendored copy intact, managed block valid, and rule checks clean or their findings within `canon.baseline` |
| 1 | `check_failed` | yes | Changed, added or removed file; mismatched `canon.lock`; missing or altered block; or rule findings that fail the run ([Comparing findings](#comparing-findings-with-canonbaseline)) |
| 2 | `check_cannot_run` | yes | Script exited 2 (or another code besides 0 or 1), no SHA-256 tool, signal, 600 s deadline or interrupted |
| 2 | `check_cannot_run` | yes | With no finding that fails the run: a script exited 1 without a finding line, or could not run (such as a missing `python3`) |
| 2 | `check_cannot_run` | yes | `canon.baseline` could not be read or parsed, even with findings |
| 2 | `check_cannot_run` | no | Missing `<path>/check.sh` (run `canon sync`), or `sh` could not be started |
| 2 | `canon_url_unsupported` | no | An explicit `--to` without `--canon`, whose declared URL uses an unsupported mirror transport ([details](#an-explicit-revision-or-clone)) |
| 2 | `canon_url_invalid` | no | An explicit `--to` or `--canon` with an invalid declared URL, which is checked before the clone is read |
| 1 | `path_link` | no | `check.sh` (or a directory on its path), `canon.lock`, `canon.toml`, `<path>/vocabulary.toml` (with a readable format 2 lock) or, with `--base`, `canon.baseline` is a symbolic link |
| 1 | `path_not_regular`, `file_too_large`, `io_failed` | no | A file `check` reads before `check.sh` runs is not a regular file, is over 4 MiB or cannot be read ([the reads](#reads-that-refuse-the-run); an oversized `canon.lock` is [handled separately](#how-canonlock-is-read-for-pin-distances)) |
| 1 | `path_not_directory` | no | DIR, `[adopt] path` or a directory above it is a file; the message names that file |
| 1 | `file_not_found` | no | `<path>/vocabulary.toml` is missing, with a readable format 2 `canon.lock` |
| 1 | `io_failed`, `path_name_invalid` | no | With a readable format 2 `canon.lock` and a declared `profile`, the repository listing for profile detection, which runs before `check.sh`, cannot be read (`io_failed`), or a name outside `.git` is not UTF-8 (`path_name_invalid`) |
| 1 | `adopt_not_declared` | no | `canon.toml` is missing or has no `[adopt]` table |
| 1 | Lint code | no | Declaration rejected by `canon lint` (including an unsupported `[adopt] format`) |
| 1 | `format_unsupported` | no | `canon.lock` uses a format this tool does not read (a missing lock is not this) |
| 1 | `checks_stale` | no | Format 2 `check.sh` was generated for another effective profile or decline list |
| 1 | `concurrent_edit` | no | A writer holds the repository lock, pins changed before launch, or stamped files changed while `check.sh` ran or the record was read |
| 1 | `concurrent_edit` | no | With `--by-rule`, `canon.toml` or `canon.baseline` changed during the scan ([which changes are seen](#changes-during-a-scan)) |
| 1 | `canon_not_fetched` or canon read code | no | Explicit `--to` or `--canon` could not be read |
| 1 | `baseline_raised` | no | With `--base`, a `canon.baseline` entry new or higher than at the base while its standard's pinned tree is unchanged |
| 1 | `base_unreadable` | no | With `--base`, the base commit's `canon.toml` or `canon.lock` does not parse |
| 1 | `rev_unknown` | no | With `--base`, the revision names no commit |
| 2 | `standard_id_invalid` | no | With `--by-rule`, a `--standard` value is not `STD-nn` |
| 1 | `standard_not_adopted` | no | With `--by-rule`, a `--standard` value names a standard the repository does not adopt |
