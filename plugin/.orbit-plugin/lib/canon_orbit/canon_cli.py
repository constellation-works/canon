"""Calls to the `canon` command line, the one source of every reading about standards.

Each call is `canon --root <data dir> --json <command> ...` with no shell. canon prints its payload
on stdout and, on failure, one JSON line `{"error", "code", "hint"}` on stderr after any warnings;
a refusal here keeps canon's own code, so a caller sees the code `canon` documents.

The data directory is the adapter's own, under plugin state. Its `config.toml` names this plugin's
inbox backend command, so every item canon files, lists or resolves is kept as an Orbit friction.
"""

import json
import os
import shutil
import socket
import stat

from . import durable, process
from .errors import ToolError

PROGRAM = "canon"
DEFAULT_TIMEOUT = 120
# A refusal another attempt can clear: a writer that overtook this one, or a backend that stalled.
RETRYABLE = {"concurrent_edit", "item_changed", "inbox_backend_timeout", "program_timeout"}
WARNING_LIMIT = 20
WARNING_WIDTH = 300
# The variables canon passes to the inbox command beside PATH and HOME: what `orbit tool run`
# needs to call back as this plugin's session, and the scope the backend lists frictions in.
INBOX_ENV = [
    "ORBIT_BIN",
    "ORBIT_HOST_API",
    "ORBIT_PLUGIN",
    "ORBIT_PLUGIN_BROKER",
    "ORBIT_PLUGIN_CALLBACK",
    "ORBIT_PLUGIN_CALLBACK_FD",
    "ORBIT_PLUGIN_ROOT",
    "ORBIT_PLUGIN_STATE",
    "ORBIT_PLUGIN_VERSION",
    "ORBIT_ROOT",
    "ORBIT_TOOL_CWD",
    "ORBIT_TOOL_NAME",
    "ORBIT_WORKSPACE_ROOT",
    "CANON_ORBIT_INBOX_SCOPE",
]
INBOX_TIMEOUT_SECONDS = 60
# The canon commands that can start the inbox command, which alone calls Orbit; `amend` does so
# only with `--item`. A canon command that starts to read or write the inbox belongs here.
INBOX_COMMANDS = {"gap", "inbox", "status"}
# Where Orbit puts the socket to the host that started the backend. Orbit fixes the number and
# names it in no variable.
HOST_ROUTE_FD = 4
PLUGIN_ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))


class Canon:
    """One data directory and the program on PATH."""

    def __init__(self, data_root, inbox_scope="shared", timeout=DEFAULT_TIMEOUT):
        self.data_root = data_root
        self.inbox_scope = inbox_scope
        self.timeout = timeout
        self.program = shutil.which(PROGRAM)

    def call(self, args, stdin=None, cwd=None, keep_payload=False, timeout=None):
        """Run one command and return `(payload, warnings)`.

        With `keep_payload`, a failing command that still printed its payload (`check`) returns
        `(payload, warnings, error)` instead of raising, `error` being None on success. `timeout`
        narrows this call's seconds below the client's own.
        """
        if not self.program:
            raise ToolError(
                "canon_unavailable",
                "canon is not on the backend's PATH. Install canon 0.2.0 from a trusted npm "
                "registry with `npm install -g @orbit-tools/canon@0.2.0` (the package verifies "
                "the signed release checksums), or follow the release installer guide "
                "with `version=v0.2.0` and a release signing key you already trust "
                "(https://github.com/constellation-works/canon/blob/"
                "76e8235fc7648d4fb9039dd3a8ede3d184b6a6a5/docs/reference/install.md"
                "#install-from-a-release). To build from source, run `cargo install --git "
                "https://github.com/constellation-works/canon --rev "
                "76e8235fc7648d4fb9039dd3a8ede3d184b6a6a5 --locked canon`. "
                "Contributors inside a trusted canon checkout can run "
                "`cargo install --path crates/canon --locked`. Then run "
                "`orbit plugin enable canon` again so the sandbox grants it",
            )
        prepare_data_root(self.data_root)
        env = dict(os.environ)
        env.pop("CANON_ROOT", None)
        env.pop("CANON_FORMAT", None)
        env["CANON_ORBIT_INBOX_SCOPE"] = self.inbox_scope
        argv = [self.program, "--root", self.data_root, "--json"] + list(args)
        code, out, err = process.run(argv, stdin=stdin, cwd=cwd, env=env,
                                     timeout=min(timeout or self.timeout, self.timeout),
                                     pass_fds=callback_fds() if reaches_inbox(args) else ())
        payload = _payload(out)
        error, warnings = _stderr(err)
        if code == 0:
            if payload is None:
                raise ToolError("canon_failed", "canon %s printed no JSON payload" % args[0])
            return (payload, warnings, None) if keep_payload else (payload, warnings)
        failure = _failure(args[0], code, error, err)
        if keep_payload and payload is not None:
            return payload, warnings, failure
        raise failure


def prepare_data_root(root):
    """Make the data directory and write the `config.toml` that names the Orbit inbox backend.

    canon refuses a config that is a link, another user's or open to group or others, so both
    are owner-only; a file whose bytes already match is left alone.
    """
    os.makedirs(root, mode=0o700, exist_ok=True)
    os.chmod(root, 0o700)
    path = os.path.join(root, "config.toml")
    text = inbox_config()
    try:
        with open(path, encoding="utf-8") as handle:
            if handle.read() == text and not os.path.islink(path):
                return
    except OSError:
        pass
    durable.replace_file(path, text.encode("utf-8"), 0o600)


def inbox_config():
    """The data directory's config.toml: this plugin's backend command as canon's inbox."""
    command = [os.path.join(PLUGIN_ROOT, "bin", "canon-orbit"), "inbox-backend"]
    return (
        "# Written by the canon Orbit adapter before each call; an edit is replaced.\n"
        "[inbox]\n"
        "command = %s\n"
        "timeout = %d\n"
        "env = %s\n"
    ) % (json.dumps(command), INBOX_TIMEOUT_SECONDS, json.dumps(INBOX_ENV))


def reaches_inbox(args):
    """Whether this canon call can start the inbox command, and so needs to call Orbit."""
    if args[0] == "amend":
        return any(arg.startswith("--item=") for arg in args[1:])
    return args[0] in INBOX_COMMANDS


def callback_fds():
    """The descriptors a child needs to call Orbit as this backend, those of them it was handed.

    They are the callback session and, from Orbit 0.62.0, the route to the host that runs the
    call. Python closes every descriptor not named here in the child.
    """
    raw = os.environ.get("ORBIT_PLUGIN_CALLBACK_FD", "3")
    try:
        session = int(raw)
        os.fstat(session)
    except (ValueError, OSError):
        return ()
    return (session, HOST_ROUTE_FD) if _is_host_route(HOST_ROUTE_FD) else (session,)


def _is_host_route(fd):
    """Whether `fd` is a datagram Unix socket, as the route is.

    Being open is not enough: an Orbit without the route leaves the number free, and this process
    may since have opened a file of its own there, which no child should get.
    """
    try:
        if not stat.S_ISSOCK(os.fstat(fd).st_mode):
            return False
        with socket.socket(fileno=os.dup(fd)) as route:
            return route.family == socket.AF_UNIX and route.type == socket.SOCK_DGRAM
    except OSError:
        return False


def _payload(out):
    text = out.strip()
    if not text:
        return None
    try:
        value = json.loads(text)
    except ValueError:
        return None
    return value if isinstance(value, dict) else None


def _stderr(err):
    """The error object canon printed last, and the warning lines before it."""
    error, warnings = None, []
    for line in err.splitlines():
        stripped = line.strip()
        if not stripped:
            continue
        if stripped.startswith("{"):
            try:
                value = json.loads(stripped)
            except ValueError:
                value = None
            if isinstance(value, dict) and "code" in value:
                error = value
                continue
        if len(warnings) < WARNING_LIMIT:
            warnings.append(stripped[:WARNING_WIDTH])
    return error, warnings


def _failure(command, code, error, err):
    if error is None:
        tail = (err.strip().splitlines() or ["exit %d" % code])[-1][:WARNING_WIDTH]
        return ToolError("canon_failed", "canon %s exited %d: %s" % (command, code, tail))
    detail = {"exit": code}
    if error.get("hint"):
        detail["hint"] = str(error["hint"])[:WARNING_WIDTH * 2]
    return ToolError(
        str(error.get("code") or "canon_failed"),
        str(error.get("error") or "canon %s failed" % command),
        retryable=error.get("code") in RETRYABLE,
        detail=detail,
    )
