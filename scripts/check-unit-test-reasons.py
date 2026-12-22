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
    return value


GIT_TIMEOUT = _git_timeout()


def git(*args):
    """Run git in the repository and return the finished process, its streams as text.

    A missing executable, a timed-out command or oversized output raises
    GitError; the caller judges the exit status.
    """
    done = bounded_run.git_run(*args, root=ROOT, timeout=GIT_TIMEOUT)
    # `fsdecode` keeps a path that is not UTF-8 openable.
    done.stdout = os.fsdecode(done.stdout)
    done.stderr = done.stderr.decode("utf-8", "replace")
    return done


def git_output(*args):
    """Return git's stdout; any nonzero exit raises GitError with its stderr."""
    done = git(*args)
    if done.returncode != 0:
        detail = done.stderr.strip() or "no error output"
        raise GitError(f"`git {' '.join(args)}` exited {done.returncode}: {detail}")
    return done.stdout


# Full ref names, so a tag with the same short name cannot stand in for a branch.
BASE_REFS = ("refs/remotes/origin/agent-main", "refs/heads/agent-main")


def ref_exists(full_ref):
    """True when the full ref name `full_ref` names a commit, False when it is absent.

    Enumerating the full ref name distinguishes an absent ref from one that
    exists but has malformed contents. Once present, it must also resolve to
    a commit; a missing or invalid target is a Git failure, not absence.
    """
    if full_ref not in BASE_REFS:
        raise GitError(f"unsupported base ref `{full_ref}`")

    listed = git("for-each-ref", "--format=%(refname)", full_ref)
    if listed.returncode != 0:
        detail = listed.stderr.strip() or "no error output"
        raise GitError(
            f"`git for-each-ref {full_ref}` exited {listed.returncode}: {detail}"
        )
    if full_ref not in listed.stdout.splitlines():
        # Also detects malformed exact refs; descendant warnings and trace output
        # from for-each-ref do not describe the requested ref.
        symbolic = git("symbolic-ref", "--quiet", "--no-recurse", full_ref)
        if symbolic.returncode == 1:
            # Git omits an all-zero or otherwise broken exact ref from the listing
            # and symbolic-ref reports it as not symbolic; only show-ref's 1 means absent.
            probe = git("show-ref", "--verify", "--quiet", full_ref)
            if probe.returncode == 1:
                return False
            detail = probe.stderr.strip() or "no error output"
            raise GitError(f"`git show-ref --verify {full_ref}` exited {probe.returncode}: {detail}")
        if symbolic.returncode != 0:
            detail = symbolic.stderr.strip() or "no error output"
            raise GitError(f"`git symbolic-ref {full_ref}` exited {symbolic.returncode}: {detail}")

    done = git("rev-parse", "--verify", "--quiet", f"{full_ref}^{{commit}}")
    if done.returncode == 0:
        return True
    detail = done.stderr.strip() or "the ref does not resolve to a commit"
    raise GitError(
        f"`git rev-parse --verify {full_ref}^{{commit}}` exited {done.returncode}: {detail}"
    )


def base():
    """The merge base with the first base ref that exists, else None."""
    for ref in BASE_REFS:
        if ref_exists(ref):
            return git_output("merge-base", "HEAD", ref).strip()
    return None


def changed(base_sha):
    tracked = git_output("diff", "--name-only", "--no-renames", "--diff-filter=AM", "-z", base_sha)
    untracked = git_output("ls-files", "--others", "--exclude-standard", "-z")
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
        base_sha = base()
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
