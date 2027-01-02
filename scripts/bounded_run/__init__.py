"""Run Git and other commands as bounded children and look up a gate's comparison base.

Gate scripts use `command_run` to start and bound a child process. It starts
the requested command as the leader of its own session, with no stdin and both
streams captured in temporary files. It holds the child to a wall-clock
deadline and a byte limit per stream. `git_run` is the Git form: it builds
`git -C <root> <args>` and delegates to `command_run`. The same runner also
handles non-Git commands such as `gh`. Every exit path sweeps the process group
with SIGKILL while the leader is still unreaped, then reaps it, so no helper
started in its group outlives the call and no signal reaches a reused group
ID. Darwin gets further sweeps while a process that was being forked is left.
A timeout sends SIGTERM and waits `GIT_GRACE` before the sweep; output past a
limit goes straight to the sweep (STD-03 R15). SIGTERM, SIGHUP or SIGINT while
a command runs stops the group the same way and raises `Cancelled`; the
calling script exits 128 plus the signal number.

`positive_int_env` shares positive-integer limit parsing (including the
float-convertible deadline check before a child starts), and `git_output`,
`ref_commit` and `base_commit` share the fail-closed nonzero-exit check, ref
lookup and comparison-base lookup across gate scripts: each script passes a
`run` callable wrapping `git_run` with its own root, timeout, output limits and
environment. `ref_commit` tells an absent ref from a broken one, and
`base_commit` resolves the merge base of `HEAD` with the first ref in
`BASE_REFS` that exists (skipping an absent ref, failing closed on a broken ref
or an empty merge base).

`scripts/check-script-spawns.py` rejects process creation in the other gate
scripts. A script adds its own directory to `sys.path` before importing this
package, because `python3 -I` leaves it off.
"""
import contextlib
import ctypes
import os
import signal
import subprocess
import sys
import tempfile
import time

GIT_GRACE = 0.5  # seconds between SIGTERM and SIGKILL for the Git group
STDOUT_LIMIT = 16 * 1024 * 1024
STDERR_LIMIT = 64 * 1024


class GitError(Exception):
    """A bounded-run operation could not complete as requested.

    `command_run` creates and bounds Git or non-Git commands and can raise this
    for launch, deadline, or output-limit failures; `git_run` is its Git form.
    The Git helpers also use this error for failed queries and nonzero exits.
    """


def _signal_git_group(process, sig):
    """Signal the isolated Git group, including any hook still running.

    Darwin can refuse a group whose leader is still exiting. While the leader
    has not been seen to exit, signal again for up to `GIT_GRACE` before the
    refusal is raised. Returns whether the signal was delivered, which is
    False for a group that is gone or holds only zombies.
    """
    deadline = time.monotonic() + GIT_GRACE
    while True:
        try:
            os.killpg(process.pid, sig)
            return True
        except ProcessLookupError:
            return False
        except PermissionError:
            if sys.platform != "darwin":
                raise
            # Darwin can refuse a group containing only zombies. An exited
            # leader alone says nothing about surviving helpers.
            if _git_exited(process.pid):
                if _darwin_group_only_zombies(process.pid):
                    return False
                raise
            if time.monotonic() >= deadline:
                raise
        time.sleep(0.01)


def _darwin_group_only_zombies(pgid):
    """Accept a refused sweep only when a complete process snapshot proves it harmless."""
    try:
        snapshot = subprocess.run(
            ["/bin/ps", "-axo", "pid=,pgid=,stat="],
            capture_output=True, text=True, timeout=2, check=True,
            env={"LC_ALL": "C"},
        )
        leader_seen = False
        for line in snapshot.stdout.splitlines():
            fields = line.split()
            if len(fields) != 3 or not fields[0].isdigit() or not fields[1].isdigit() or not fields[2]:
                return False
            pid, group = int(fields[0]), int(fields[1])
            if group == pgid:
                if not fields[2].startswith("Z"):
                    return False
                leader_seen |= pid == pgid
        return leader_seen
    except (OSError, subprocess.SubprocessError, UnicodeError):
        return False


def _kill_git_group(process):
    """Kill the group while its unreaped leader still reserves the group ID.

    On Darwin a child being forked during the kill can miss it. After a signal
    that reached a live process, signal again until a snapshot shows only
    zombies, for up to `GIT_GRACE`. A refusal here is a group that is exiting.
    """
    if not _signal_git_group(process, signal.SIGKILL) or sys.platform != "darwin":
        return
    deadline = time.monotonic() + GIT_GRACE
    while not _darwin_group_only_zombies(process.pid) and time.monotonic() < deadline:
        with contextlib.suppress(PermissionError, ProcessLookupError):
            os.killpg(process.pid, signal.SIGKILL)
        time.sleep(0.01)


def _git_exited(pid):
    """Observe exit without releasing the child's process-group ID."""
    if hasattr(os, "waitid"):
        return os.waitid(os.P_PID, pid, os.WEXITED | os.WNOHANG | os.WNOWAIT) is not None
    if sys.platform != "darwin":
        raise OSError("waitid is unavailable")
    # Python before 3.13 omits os.waitid on macOS, though Darwin provides it.
    # The first four siginfo_t fields are int, int, int, pid_t; reserve more
    # than the entire structure and use Darwin's sys/wait.h constants.
    info = (ctypes.c_long * 32)()
    waitid = ctypes.CDLL(None, use_errno=True).waitid
    if waitid(1, pid, ctypes.byref(info), 0x04 | 0x01 | 0x20) != 0:
        err = ctypes.get_errno()
        raise OSError(err, os.strerror(err))
    return ctypes.cast(info, ctypes.POINTER(ctypes.c_int))[3] != 0


class Cancelled(BaseException):
    """The calling gate was told to stop while `command_run` ran a command.

    `git_run` is the Git-specific form of `command_run`; cancellation also
    covers non-Git commands such as `gh`. The signal is SIGTERM, SIGHUP or
    SIGINT.

    A `BaseException` so no `except GitError` or `except Exception` turns a
    cancellation into a breach report or, worse, a clean pass.
    """

    def __init__(self, signum):
        super().__init__(signum)
        self.signum = signum


CANCEL_SIGNALS = tuple(
    getattr(signal, name) for name in ("SIGTERM", "SIGHUP", "SIGINT") if hasattr(signal, name)
)


@contextlib.contextmanager
def _cancellation():
    """Record a cancellation signal in `pending` instead of dying on the spot.

    Git runs in its own session, so the gate's foreground group no longer
    reaches it; the run loop must see the request, stop the Git group and only
    then give up. A signal that was ignored on entry stays ignored, and
    handlers cannot be installed off the main thread.
    """
    pending = []
    saved = {}
    for sig in CANCEL_SIGNALS:
        try:
            if signal.getsignal(sig) == signal.SIG_IGN:
                continue
            saved[sig] = signal.signal(sig, lambda signum, frame: pending.append(signum))
        except ValueError:
            break
    try:
        yield pending
    finally:
        for sig, handler in saved.items():
            signal.signal(sig, handler)


def _check_output_limits(command, stdout, stderr, stdout_limit, stderr_limit):
    """Raise on oversized output and let the caller kill the group once in finally.

    A second SIGKILL can race group exit on Darwin and obscure the limit
    error with EPERM. Read the excerpt without moving the writer's offset.
    """
    if os.fstat(stdout.fileno()).st_size > stdout_limit:
        raise GitError(f"`{command}` wrote more than {stdout_limit} bytes to stdout")
    if os.fstat(stderr.fileno()).st_size > stderr_limit:
        excerpt = os.pread(stderr.fileno(), stderr_limit, 0).decode("utf-8", "replace").strip()
        raise GitError(
            f"`{command}` wrote more than {stderr_limit} bytes to stderr; "
            f"first {stderr_limit} bytes (truncated): {excerpt}"
        )


def git_run(*args, root, timeout, env=None, stdout_limit=STDOUT_LIMIT, stderr_limit=STDERR_LIMIT):
    """Run git in `root` with a bounded lifetime for its process group.

    Returns a `subprocess.CompletedProcess` with bytes streams; the caller
    judges the exit status. A timeout, a stream past its limit or a failure to
    run Git raises `GitError`; a cancellation signal raises `Cancelled`. If the
    final sweep is refused while a `GitError` is already being raised, the
    result holds that error and then the refusal.
    """
    return command_run(["git", "-C", os.fspath(root), *args], timeout=timeout, env=env,
                       stdout_limit=stdout_limit, stderr_limit=stderr_limit)


def command_run(argv, *, timeout, env=None, stdout_limit=STDOUT_LIMIT, stderr_limit=STDERR_LIMIT):
    """Run a command with the same deadline, output limits and group cleanup as Git."""
    command = " ".join(argv)
    try:
        # Files avoid a full pipe blocking Git while we observe its exit without
        # reaping it. The unreaped leader reserves the process group ID until
        # the final sweep has stopped any inherited helpers.
        with _cancellation() as pending, tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
            process = subprocess.Popen(
                argv,
                stdin=subprocess.DEVNULL,
                stdout=stdout,
                stderr=stderr,
                env=env,
                start_new_session=True,
            )
            try:
                deadline = time.monotonic() + timeout
                while not pending and not _git_exited(process.pid):
                    _check_output_limits(command, stdout, stderr, stdout_limit, stderr_limit)
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        _signal_git_group(process, signal.SIGTERM)
                        time.sleep(GIT_GRACE)
                        raise GitError(f"`{command}` did not finish within {timeout} seconds")
                    time.sleep(min(0.01, remaining))
                if pending:
                    # Ask politely, give the group a moment, then the sweep
                    # below kills the survivors and reaps the leader.
                    _signal_git_group(process, signal.SIGTERM)
                    time.sleep(GIT_GRACE)
                else:
                    _check_output_limits(command, stdout, stderr, stdout_limit, stderr_limit)
            finally:
                try:
                    _kill_git_group(process)
                except OSError:
                    # Never block indefinitely on a leader that survived a
                    # refused signal; an exited leader is safe to reap.
                    if _git_exited(process.pid):
                        process.wait()
                    raise
                process.wait()
            if pending:
                raise Cancelled(pending[0])
            stdout.seek(0)
            stderr.seek(0)
            return subprocess.CompletedProcess(
                process.args, process.returncode, stdout.read(stdout_limit), stderr.read(stderr_limit)
            )
    except OSError as err:
        # A refused final sweep must not hide why the call was already failing.
        first = err.__context__
        if isinstance(err, PermissionError) and isinstance(first, GitError):
            raise GitError(f"{first}; the final kill of its process group was refused: {err}")
        raise GitError(f"could not run `{command}`: {err}")


# Full ref names, so a tag with the same short name cannot stand in for a branch.
BASE_REFS = ("refs/remotes/origin/agent-main", "refs/heads/agent-main")


def _stderr_detail(done, fallback="no error output"):
    return done.stderr.decode("utf-8", "replace").strip() or fallback


def git_output(run, *args, **kwargs):
    """Run git via `run` and return stdout bytes; a nonzero exit raises GitError."""
    done = run(*args, **kwargs)
    if done.returncode != 0:
        raise GitError(f"`git {' '.join(args)}` exited {done.returncode}: {_stderr_detail(done)}")
    return done.stdout


def ref_commit(run, full_ref):
    """The ID of the commit `full_ref`, a full ref name, leads to, or None when it is absent.

    `run` is as for `base_commit`. Enumerating the full ref name distinguishes
    an absent ref from one that exists but has malformed contents. Once present,
    it must also resolve to a commit; a missing or invalid target is a Git
    failure, not absence, and raises `GitError`.
    """
    listed = run("for-each-ref", "--format=%(refname)", full_ref)
    if listed.returncode != 0:
        raise GitError(
            f"`git for-each-ref {full_ref}` exited {listed.returncode}: {_stderr_detail(listed)}"
        )
    if full_ref not in listed.stdout.decode("utf-8", "replace").splitlines():
        # Also detects malformed exact refs; descendant warnings and trace output
        # from for-each-ref do not describe the requested ref.
        symbolic = run("symbolic-ref", "--quiet", "--no-recurse", full_ref)
        if symbolic.returncode == 1:
            # Git omits an all-zero or otherwise broken exact ref from the listing
            # and symbolic-ref reports it as not symbolic; only show-ref's 1 means absent.
            probe = run("show-ref", "--verify", "--quiet", full_ref)
            if probe.returncode == 1:
                return None
            raise GitError(
                f"`git show-ref --verify {full_ref}` exited {probe.returncode}: {_stderr_detail(probe)}"
            )
        if symbolic.returncode != 0:
            raise GitError(
                f"`git symbolic-ref {full_ref}` exited {symbolic.returncode}: {_stderr_detail(symbolic)}"
            )

    done = run("rev-parse", "--verify", "--quiet", f"{full_ref}^{{commit}}")
    if done.returncode == 0:
        return done.stdout.decode("ascii", "replace").strip()
    detail = _stderr_detail(done, "the ref does not resolve to a commit")
    raise GitError(
        f"`git rev-parse --verify {full_ref}^{{commit}}` exited {done.returncode}: {detail}"
    )


def base_commit(run):
    """The merge base of HEAD with the first ref in `BASE_REFS` that exists, else None.

    `run` runs one git command and returns a `subprocess.CompletedProcess` with
    bytes streams (typically a wrapper around `git_run` carrying the calling
    gate's root, deadline, output limits and environment). Raises `GitError`
    when a ref is broken or `merge-base` fails or produces no commit.
    """
    for ref in BASE_REFS:
        if ref_commit(run, ref) is not None:
            out = git_output(run, "merge-base", "HEAD", ref).decode("utf-8", "replace").strip()
            if not out:
                raise GitError(f"`git merge-base HEAD {ref}` produced no merge base")
            return out
    return None


def positive_int_env(name, default, unit, *, deadline=False):
    """Parse positive-integer env var `name` in `unit`, defaulting to `default`.

    Raises `ValueError` for a non-integer, zero, or negative value. When
    `deadline` is true, the value must also convert to a float so it can be
    added to a monotonic clock deadline before a child starts (STD-02 R28).
    """
    raw = os.environ.get(name, str(default))
    try:
        value = int(raw)
    except (TypeError, ValueError):
        value = 0
    if value <= 0:
        raise ValueError(f"{name} must be a positive integer number of {unit}, got {raw!r}")
    if deadline:
        try:
            float(value)
        except OverflowError:
            raise ValueError(
                f"{name} is too large to count {unit} in a deadline, got {raw!r}"
            ) from None
    return value
