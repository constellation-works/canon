"""Callbacks into Orbit through `orbit tool run`, as the plugin's own callback session.

The host hands the backend an open descriptor on its session record; the child inherits it, and
that descriptor is what makes Orbit treat the call as this plugin's, bound to the workspace the
backend was spawned for. Nothing here names another workspace.
"""

import json
import os
import shutil
import tempfile

from . import process
from .canon_cli import callback_fds
from .errors import ToolError

CALL_TIMEOUT_SECONDS = 30
STDERR_LIMIT = 2000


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
            first = (err.strip() or out.strip() or "exit %d" % code).splitlines()[0][:300]
            raise ToolError(
                "orbit_callback_failed",
                "%s failed: %s" % (tool, first),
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
