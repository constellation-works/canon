"""Run one child with no shell, its own process group, a deadline and a capped output."""

import os
import signal
import subprocess
import threading
import time

from .errors import ToolError

KILL_GRACE_SECONDS = 5
EXIT_SETTLE_SECONDS = 0.5
OUTPUT_CAP = 16 * 1024 * 1024
CHUNK = 64 * 1024


def run(argv, stdin=None, cwd=None, env=None, timeout=60, pass_fds=(), output_cap=None):
    """Return `(exit code, stdout text, stderr text)`; a stalled child is killed with its group.

    Both streams are drained as the child writes, and the capture stops at `output_cap` bytes
    per stream (default OUTPUT_CAP): the child is killed with its group rather than buffered.

    Raises ToolError `program_unavailable` when argv[0] cannot start, `program_timeout` when
    the child outlives `timeout` seconds and `program_output_too_large` when either stream
    passes the cap.
    """
    cap = OUTPUT_CAP if output_cap is None else output_cap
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
    over = threading.Event()
    captures = {"stdout": _Capture(child.stdout, cap, over),
                "stderr": _Capture(child.stderr, cap, over)}
    drains = {name: threading.Thread(target=capture.drain, daemon=True)
              for name, capture in captures.items()}
    feeder = None
    if data is not None:
        feeder = threading.Thread(target=_feed, args=(child.stdin, data), daemon=True)
    threads = list(drains.values()) + ([feeder] if feeder is not None else [])
    try:
        for thread in threads:
            thread.start()
        deadline = time.monotonic() + timeout
        finished = _await(child, threads, over, deadline)
        if over.is_set():
            name = next(name for name, capture in captures.items() if capture.exceeded)
            raise ToolError(
                "program_output_too_large",
                "%s wrote more than %d bytes to %s; the call was stopped"
                % (os.path.basename(argv[0]), cap, name),
                detail={"stream": name, "limit_bytes": cap},
            )
        if not finished:
            raise ToolError(
                "program_timeout",
                "%s did not finish within %d s" % (os.path.basename(argv[0]), timeout),
                retryable=True,
            )
    except BaseException as error:
        try:
            _stop(child)
        except OSError as cleanup_error:
            if not isinstance(error, ToolError):
                raise
            raise error from cleanup_error
        raise
    finally:
        for thread in threads:
            thread.join(KILL_GRACE_SECONDS)
        # A pipe is closed only once its thread has ended. A grandchild that outlived the group
        # can keep a pipe open with its thread still blocked on it: closing stdin then waits on
        # the blocked writer, and closing stdout or stderr would leave the reader on a number
        # the process may reuse.
        pipes = ((child.stdin, feeder), (child.stdout, drains["stdout"]),
                 (child.stderr, drains["stderr"]))
        for stream, thread in pipes:
            if stream is not None and not thread.is_alive():
                try:
                    stream.close()
                except OSError:
                    pass
    return child.returncode, captures["stdout"].text(), captures["stderr"].text()


class _Capture:
    """Reads one pipe to its end, keeping at most `cap` bytes and flagging the first excess."""

    def __init__(self, stream, cap, over):
        self.stream = stream
        self.cap = cap
        self.over = over
        self.chunks = []
        self.size = 0
        self.exceeded = False

    def drain(self):
        fd = self.stream.fileno()
        while True:
            try:
                chunk = os.read(fd, CHUNK)
            except OSError:
                return
            if not chunk:
                return
            self.size += len(chunk)
            if self.size > self.cap:
                self.exceeded = True
                self.over.set()
                return
            self.chunks.append(chunk)

    def text(self):
        return b"".join(self.chunks).decode("utf-8", "replace")


def _feed(pipe, data):
    try:
        pipe.write(data)
    except OSError:
        pass
    try:
        pipe.close()
    except OSError:
        pass


def _await(child, threads, over, deadline):
    """Wait for the child to exit and its streams to end; False once `deadline` passes.

    Returns early, True or False, when a stream passes its cap (the caller checks `over`).
    """
    while True:
        if over.is_set():
            return False
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return False
        if not any(thread.is_alive() for thread in threads[:2]):
            if over.is_set():
                return False
            try:
                child.wait(timeout=remaining)
                return True
            except subprocess.TimeoutExpired:
                return False
        over.wait(min(remaining, 0.05))


def _stop(child):
    # Reaping releases the PID that identifies this group. Keep it reserved through the sweep,
    # even when TERM has already ended the leader.
    if child.returncode is not None:
        return
    try:
        try:
            os.killpg(child.pid, signal.SIGTERM)
        except PermissionError:
            pass  # Darwin can return EPERM while the leader is exiting. Still try the sweep.
        else:
            time.sleep(KILL_GRACE_SECONDS)
        try:
            os.killpg(child.pid, 0)
        except ProcessLookupError:
            raise
        except OSError:
            pass  # An inconclusive probe still calls for escalation.
        os.killpg(child.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    except PermissionError as refused:
        # A group containing only a zombie or exiting leader can give EPERM on Darwin.
        try:
            child.wait(timeout=EXIT_SETTLE_SECONDS)
        except subprocess.TimeoutExpired:
            raise refused from None
        return
    try:
        child.wait(timeout=KILL_GRACE_SECONDS)
    except subprocess.TimeoutExpired:
        pass
