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
REFUSAL_MESSAGE_LIMIT = 300
_DECODER = json.JSONDecoder()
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
            # A caller that classifies the failure reads `detail["refusal"]` for JSON refusals or
            # the message for plain refusals. `stderr` is a diagnostic: its first STDERR_LIMIT
            # characters can miss the refusal behind a long warning, or hold a warning that says
            # something else.
            parsed_message, parsed_code, is_json = parse_refusal(out, err, code)
            detail = {"tool": tool, "exit_code": code, "stderr": (err or out)[:STDERR_LIMIT]}
            if is_json:
                detail["refusal"] = {
                    "message": parsed_message[:STDERR_LIMIT],
                    "code": parsed_code[:STDERR_LIMIT] if parsed_code is not None else None,
                }
            raise ToolError(
                "orbit_callback_failed",
                "%s failed: %s" % (tool, _format_refusal(parsed_message, parsed_code)),
                retryable=True,
                detail=detail,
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


def _last_json_refusal(text):
    """Return `(message, code)` for the last standalone top-level JSON refusal object in `text`."""
    found = None
    next_min = 0
    offset = 0
    for line in text.splitlines(keepends=True):
        start = offset
        offset += len(line)
        if start < next_min:
            continue
        stripped = line.lstrip()
        if not stripped.startswith("{") or LOG_LINE.match(stripped):
            continue
        brace = start + len(line) - len(stripped)
        try:
            value, end = _DECODER.raw_decode(text, brace)
        except ValueError:
            continue
        line_end = text.find("\n", end)
        if text[end:None if line_end == -1 else line_end].strip():
            continue
        next_min = end
        if isinstance(value, dict):
            message = (value.get("error") if isinstance(value.get("error"), str)
                       else value.get("message"))
            if isinstance(message, str):
                code_name = value.get("code")
                found = (message, code_name if isinstance(code_name, str) else None)
    return found


def _format_refusal(message, code_name):
    text = message + (" (%s)" % code_name if isinstance(code_name, str) else "")
    return text[:REFUSAL_MESSAGE_LIMIT]


def parse_refusal(out, err, code):
    """Return `(message, code, is_json)` for what `orbit tool run` refused with.

    Orbit writes tracing lines (`<time>  WARN ...`) to stderr ahead of the `{"error", "code"}` or
    `{"message", "code"}` object, which may be compact or formatted across multiple lines.
    """
    found = _last_json_refusal(err) or _last_json_refusal(out)
    if found is not None:
        return found[0], found[1], True
    lines = [line.strip() for line in (out + "\n" + err).splitlines() if line.strip()]
    plain = [line for line in lines if not LOG_LINE.match(line)]
    return (plain[-1] if plain else "exit %d" % code), None, False


def refusal(out, err, code):
    """What `orbit tool run` refused with: its JSON error, not a log line printed before it.

    Orbit writes tracing lines (`<time>  WARN ...`) to stderr ahead of the `{"error", "code"}`
    object, so the first line is often a warning and not the refusal.
    """
    message, code_name, _ = parse_refusal(out, err, code)
    return _format_refusal(message, code_name)
