#!/usr/bin/env python3
"""Confirm the promotion repository setting with a bounded GitHub lookup."""
import signal
import sys

import bounded_run


def _format_exit(returncode):
    if returncode < 0:
        signum = -returncode
        try:
            name = signal.Signals(signum).name
            return f"terminated by signal {signum} ({name})"
        except ValueError:
            return f"terminated by signal {signum}"
    return f"exited {returncode}"


def main():
    try:
        result = bounded_run.command_run(
            ["gh", "repo", "view", "github.com/constellation-works/canon",
             "--json", "mergeCommitAllowed", "--jq", ".mergeCommitAllowed == true"],
            timeout=10, stdout_limit=128, stderr_limit=4096,
        )
    except bounded_run.Cancelled as cancelled:
        print(f"release-promote: cancelled by signal {cancelled.signum}", file=sys.stderr)
        return 128 + cancelled.signum
    except bounded_run.GitError as error:
        print(f"release-promote: {error}", file=sys.stderr)
        return 1
    if result.returncode:
        detail = result.stderr.decode("utf-8", "replace").strip() or "no error output"
        print(
            f"release-promote: `gh repo view` {_format_exit(result.returncode)}: {detail}",
            file=sys.stderr,
        )
        return 1
    sys.stdout.buffer.write(result.stdout)
    return 0


if __name__ == "__main__":
    sys.exit(main())
