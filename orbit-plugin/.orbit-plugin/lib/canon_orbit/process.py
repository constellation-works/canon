"""Run one child with no shell, its own process group, a deadline and a capped output."""

import os
import signal
import subprocess

from .errors import ToolError

KILL_GRACE_SECONDS = 5
OUTPUT_CAP = 16 * 1024 * 1024


def run(argv, stdin=None, cwd=None, env=None, timeout=60, pass_fds=()):
    """Return `(exit code, stdout text, stderr text)`; a stalled child is killed with its group.

    Raises ToolError `program_unavailable` when argv[0] cannot start and `program_timeout`
    when the child outlives `timeout` seconds.
    """
    try:
        child = subprocess.Popen(
            argv,
            stdin=subprocess.PIPE if stdin is not None else subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            cwd=cwd,
            env=env,
            pass_fds=pass_fds,
            start_new_session=True,
        )
    except OSError as error:
        raise ToolError(
            "program_unavailable",
            "%s cannot start: %s" % (argv[0], error.strerror or error),
        ) from None
    data = stdin.encode("utf-8") if isinstance(stdin, str) else stdin
    try:
        out, err = child.communicate(input=data, timeout=timeout)
    except subprocess.TimeoutExpired:
        _stop(child)
        raise ToolError(
            "program_timeout",
            "%s did not finish within %d s" % (os.path.basename(argv[0]), timeout),
            retryable=True,
        ) from None
    except BaseException:
        _stop(child)
        raise
    return child.returncode, _text(out), _text(err)


def _text(raw):
    return raw[:OUTPUT_CAP].decode("utf-8", "replace") if raw else ""


def _stop(child):
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(child.pid, sig)
        except ProcessLookupError:
            break
        try:
            child.communicate(timeout=KILL_GRACE_SECONDS)
            break
        except subprocess.TimeoutExpired:
            continue
