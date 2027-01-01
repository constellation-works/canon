"""Callbacks into Orbit through `orbit tool run`, as the plugin's own callback session.

The host hands the backend an open descriptor on its session record; the child inherits it, and
that descriptor is what makes Orbit treat the call as this plugin's, bound to the workspace the
backend was spawned for. From Orbit 0.62.0 the host runs the call itself and hands the backend a
second descriptor, a socket the child sends the call over. Nothing here names another workspace.
"""

import json
import os
import re
import shutil
import tempfile

from . import process
from .canon_cli import callback_fds
from .errors import ToolError

CALL_TIMEOUT_SECONDS = 30
STDERR_LIMIT = 2000
# A tracing line: an RFC 3339 time, then a level.
LOG_LINE = re.compile(r"^\d{4}-\d{2}-\d{2}T\S+\s+(TRACE|DEBUG|INFO|WARN|ERROR)\b")


class Orbit:
    """`orbit tool run <tool> --input-file <file> --format json`, run in the workspace root."""

    def __init__(self, workspace_root, timeout=CALL_TIMEOUT_SECONDS):
        self.workspace_root = workspace_root
        self.program = os.environ.get("ORBIT_BIN") or shutil.which("orbit")
        self.timeout = timeout

    def call(self, tool, payload):
        """Run one tool with `payload` and return its JSON object."""
        if not self.program:
            raise ToolError(
                "orbit_unavailable",
                "the orbit program is not on the backend's PATH; the tool needs the "
                "orbit_tools grant",
            )
        state = os.environ.get("ORBIT_PLUGIN_STATE")
        directory = state if state and os.path.isdir(state) else None
        with tempfile.NamedTemporaryFile(
            "w", prefix="callback-", suffix=".json", encoding="utf-8", dir=directory
        ) as handle:
            json.dump(payload, handle)
            handle.flush()
            argv = [self.program, "tool", "run", tool, "--input-file", handle.name,
                    "--format", "json"]
            code, out, err = process.run(argv, cwd=self.workspace_root, timeout=self.timeout,
                                         pass_fds=callback_fds())
        if code != 0:
            # A caller that classifies the failure reads the message, which holds the refusal
            # alone. `stderr` is a diagnostic: its first STDERR_LIMIT characters can miss the
            # refusal behind a long warning, or hold a warning that says something else.
            raise ToolError(
                "orbit_callback_failed",
                "%s failed: %s" % (tool, refusal(out, err, code)),
                retryable=True,
                detail={"tool": tool, "exit_code": code, "stderr": (err or out)[:STDERR_LIMIT]},
            )
        try:
            result = json.loads(out)
        except ValueError:
            result = None
        if not isinstance(result, dict):
            raise ToolError(
                "orbit_callback_failed",
                "%s returned output that is not a JSON object" % tool,
                detail={"tool": tool},
            )
        return result


def refusal(out, err, code):
    """What `orbit tool run` refused with: its JSON error, not a log line printed before it.

    Orbit writes tracing lines (`<time>  WARN ...`) to stderr ahead of the `{"error", "code"}`
    object, so the first line is often a warning and not the refusal.
    """
    lines = [line.strip() for line in (out + "\n" + err).splitlines() if line.strip()]
    for line in reversed(lines):
        try:
            value = json.loads(line)
        except ValueError:
            continue
        message = (value.get("error") if isinstance(value.get("error"), str)
                   else value.get("message")) if isinstance(value, dict) else None
        if isinstance(message, str):
            code_name = value.get("code")
            text = message + (" (%s)" % code_name if isinstance(code_name, str) else "")
            return text[:300]
    plain = [line for line in lines if not LOG_LINE.match(line)]
    return (plain[-1] if plain else "exit %d" % code)[:300]
