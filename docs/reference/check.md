---
type: guide
summary: Command reference for canon check, running the vendored integrity and rule checks, baseline comparison and pin distance reporting.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Check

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
([Fetch and sync](adopt.md#fetch-and-sync), [Status](status.md)). Neither the integrity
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
