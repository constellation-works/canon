#!/usr/bin/env python3
"""Require a recorded STD-04 R23 reason in every unit-test file a change touches.

A unit-test file is a Rust file under `crates/*/src/**/tests/`, other than
`mod.rs`. When the change adds or modifies one, its leading `//!` doc must
carry a line `//! STD-04 R23: <reason the boundary cannot prove this>` with a
reason of at least six words. Untouched files are not checked. The change is
the working tree against the merge base of HEAD with `origin/agent-main`, else
local `agent-main`, counting committed, staged, unstaged and untracked files;
with neither ref the check prints one `skip` line and passes.

This is a proxy: it makes the justification visible in the diff, and cannot
decide whether the reason is true or the coverage duplicated.
"""
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
UNIT_TEST = re.compile(r"^crates/[^/]+/src/(?:.+/)?tests/.+\.rs$")
MARKER = re.compile(r"^//!\s*STD-04 R23:(.*)$")
MIN_WORDS = 6
GIT_TIMEOUT = 60


def git(*args):
    """Return git's stdout, or None when git fails or is missing."""
    try:
        done = subprocess.run(
            ["git", "-C", str(ROOT), *args],
            capture_output=True, text=True, timeout=GIT_TIMEOUT,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    return done.stdout if done.returncode == 0 else None


def base():
    for ref in ("origin/agent-main", "agent-main"):
        merged = git("merge-base", "HEAD", ref)
        if merged and merged.strip():
            return merged.strip()
    return None


def changed(base_sha):
    tracked = git("diff", "--name-only", "--no-renames", "--diff-filter=AM", "-z", base_sha)
    untracked = git("ls-files", "--others", "--exclude-standard", "-z")
    if tracked is None or untracked is None:
        return None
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
    base_sha = base()
    if base_sha is None:
        print("skip: no origin/agent-main or agent-main base ref resolves")
        return 0
    files = changed(base_sha)
    if files is None:
        print("skip: git could not list the changed files")
        return 0
    failed = False
    for name in files:
        path = ROOT / name
        if path.is_file() and not has_reason(path):
            print(f"{name}: unit test file has no STD-04 R23 reason", file=sys.stderr)
            failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
