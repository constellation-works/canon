#!/usr/bin/env python3
"""Confirm the promotion repository setting with a bounded GitHub lookup."""
import sys

import bounded_run


def main():
    try:
        result = bounded_run.command_run(
            ["gh", "repo", "view", "github.com/constellation-works/canon",
             "--json", "mergeCommitAllowed", "--jq", ".mergeCommitAllowed == true"],
            timeout=10, stdout_limit=128, stderr_limit=4096,
        )
    except bounded_run.Cancelled as cancelled:
        return 128 + cancelled.signum
    except bounded_run.GitError as error:
        print(f"release-promote: {error}", file=sys.stderr)
        return 1
    if result.returncode:
        return 1
    sys.stdout.buffer.write(result.stdout)
    return 0


if __name__ == "__main__":
    sys.exit(main())
