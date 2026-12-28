#!/usr/bin/env python3
"""Require a recorded STD-04 R23 reason in every unit-test file a change touches.

A unit-test file is a Rust file under `crates/*/src/**/tests/`, other than
`mod.rs`. When the change adds or modifies one, its leading `//!` doc must
carry a line `//! STD-04 R23: <reason the boundary cannot prove this>` with a
reason of at least six words. Untouched files are not checked. The change is
the working tree against the merge base of HEAD with `origin/agent-main`, else
local `agent-main`, counting committed, staged, unstaged and untracked files;
with neither ref the check prints one `skip` line and passes. Any other Git
failure (a missing executable, a timeout, a nonzero exit) prints an `error`
line and fails: a gate that could not look at the change has not passed it.
Git runs through `scripts/bounded_run/`, which stops its whole process group at
the deadline; SIGTERM, SIGHUP or SIGINT while Git runs exits 128 plus the
signal number without a verdict.

This is a proxy: it makes the justification visible in the diff, and cannot
decide whether the reason is true or the coverage duplicated.
"""
from pathlib import Path
import os
import re
import sys

# `python3 -I` leaves the script's directory off sys.path, so add it for the package,
# and write no bytecode cache into the repository.
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import bounded_run  # noqa: E402
from bounded_run import GitError  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
UNIT_TEST = re.compile(r"^crates/[^/]+/src/(?:.+/)?tests/.+\.rs$")
MARKER = re.compile(r"^//!\s*STD-04 R23:(.*)$")
MIN_WORDS = 6
def _git_timeout():
    """The Git bound in seconds; a misconfigured override fails before Git runs."""
    raw = os.environ.get("CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT", "60")
    try:
        value = int(raw)
        if value <= 0:
            raise ValueError(f"not a positive integer: {raw!r}")
    except (TypeError, ValueError):
        print(
            "error: CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT must be a positive"
            f" integer number of seconds (got {raw!r})",
            file=sys.stderr,
        )
        raise SystemExit(1)
    try:
        float(value)
    except OverflowError:
        print(
            "error: CHECK_UNIT_TEST_REASONS_GIT_TIMEOUT is too large to use as"
            f" a Git deadline in seconds (got {raw!r})",
            file=sys.stderr,
        )
        raise SystemExit(1)
    return value


GIT_TIMEOUT = _git_timeout()


def _git_run(*args):
    """Run git in the repository under this check's deadline and default limits."""
    return bounded_run.git_run(*args, root=ROOT, timeout=GIT_TIMEOUT)


def _git_output(*args):
    """Return git's stdout bytes; any nonzero exit raises GitError with its stderr."""
    return bounded_run.git_output(_git_run, *args)


def changed(base_sha):
    # `fsdecode` keeps a path that is not UTF-8 openable.
    tracked = os.fsdecode(
        _git_output("diff", "--name-only", "--no-renames", "--diff-filter=AM", "-z", base_sha)
    )
    untracked = os.fsdecode(_git_output("ls-files", "--others", "--exclude-standard", "-z"))
    names = set(tracked.split("\0")) | set(untracked.split("\0"))
    return sorted(
        name for name in names
        if UNIT_TEST.match(name) and Path(name).name != "mod.rs"
    )


def has_reason(path):
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if not line.startswith("//!"):
            break
        marker = MARKER.match(line.rstrip())
        if marker and len(marker.group(1).split()) >= MIN_WORDS:
            return True
    return False


def main():
    try:
        base_sha = bounded_run.base_commit(_git_run)
        if base_sha is None:
            print("skip: no origin/agent-main or agent-main base ref resolves")
            return 0
        files = changed(base_sha)
    except GitError as error:
        print(
            f"error: the unit-test reason gate could not check the change: {error}",
            file=sys.stderr,
        )
        return 1
    failed = False
    for name in files:
        path = ROOT / name
        if path.is_file() and not has_reason(path):
            print(f"{name}: unit test file has no STD-04 R23 reason", file=sys.stderr)
            failed = True
    return int(failed)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except bounded_run.Cancelled as cancelled:
        print(
            f"error: the unit-test reason gate was cancelled by signal {cancelled.signum}",
            file=sys.stderr,
        )
        sys.exit(128 + cancelled.signum)
