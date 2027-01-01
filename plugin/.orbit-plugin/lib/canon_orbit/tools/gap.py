"""canon.gap: file one inbox item through `canon gap`, kept as an Orbit friction.

canon owns the item's rules (the rule's form, the kinds, a correction's quote); this plugin's
inbox backend stores it as a friction, so items federate across hosts. With `miss: {task_id}` the
item is a miss: a reviewer found the rule violated on that task and its standards note did not
cite it. The rule is then added to the task's note with source `review` (tools/notes.py).

A miss already on the note, a standard the workspace does not adopt, a rule its vendored copy
lacks and a finished task are refused before anything is filed. When the item is filed and the
note write then fails, the item is recorded under plugin state until the note lands, so a retry
writes the note only and files no second item.
"""

import hashlib
import json
import os
import re

from .. import durable
from ..errors import ToolError
from . import notes

FILED_DIRECTORY = "filed-misses"
_RULE = re.compile(r"^(STD-\d{1,6})@\d+ (?:§)?(R[1-9]\d{0,5})$")


def run(request, ctx):
    miss, correction = request.get("miss"), request.get("correction")
    if miss is not None and correction is not None:
        raise ToolError("invalid_input", "an item is a miss or a correction, not both")
    if miss is None:
        args = _args(ctx, request, request.get("at"))
        if correction is not None:
            args += ["--correction", "--quote=" + correction["quote"],
                     "--source=" + correction["source"]]
        item, _ = ctx.canon.call(args, cwd=ctx.workspace_root)
        return {"item": item, "miss": None}
    return file_miss(ctx, request, miss["task_id"])


def _args(ctx, request, at):
    args = ["gap", ctx.workspace_root, "--rule=" + request["rule"], "--text=" + request["text"]]
    if at:
        args.append("--at=" + at)
    return args


def file_miss(ctx, request, task_id, pins=None):
    """File a miss on `task_id` and add its rule to the task's note; refuses before filing."""
    match = _RULE.match(request["rule"])
    if not match:
        raise ToolError("invalid_input",
                        "a miss names a violated rule as STD-nn@version §Rn, got %r"
                        % request["rule"])
    std_id, rule = match.group(1), match.group(2)
    pins = pins or notes.Pins(ctx)
    notes.require_rule(pins, std_id, rule)
    with ctx.lock("bind"):
        task = ctx.orbit.call("orbit.task.show", {"id": task_id,
                                                  "fields": ["id", "status", "comments", "terminal"]})
        if task.get("terminal") or task.get("status") in notes.TERMINAL:
            raise ToolError("task_terminal", "task %s is %s; a miss is filed on a task still open"
                            % (task_id, task.get("status") or "terminal"))
        note = notes.latest_note(task.get("comments"))
        if note is not None and rule in note["citations_by_source"]["review"].get(std_id, []):
            raise ToolError("already_recorded",
                            "%s §%s is already on %s's standards note as a review citation"
                            % (std_id, rule, task_id))
        record = _record_path(ctx, task_id, std_id, rule)
        item = _recorded(record)
        if item is None:
            args = _args(ctx, request, request.get("at") or task_id) + ["--miss"]
            item, _ = ctx.canon.call(args, cwd=ctx.workspace_root)
            _record(record, item)
        bound = notes.bind_one(ctx, pins, task_id, {std_id: [rule]})
        try:
            os.remove(record)
        except FileNotFoundError:
            pass
    return {"item": item, "miss": {"task_id": task_id, "standard": std_id, "rule": rule,
                                   "bind": bound}}


def _record_path(ctx, task_id, std_id, rule):
    key = hashlib.sha256(("%s\0%s\0%s\0%s" % (ctx.workspace_root, task_id, std_id, rule))
                         .encode("utf-8")).hexdigest()[:24]
    return os.path.join(ctx.state, FILED_DIRECTORY, key + ".json")


def _recorded(path):
    try:
        with open(path, encoding="utf-8") as handle:
            item = json.load(handle)
    except (OSError, ValueError):
        return None
    return item if isinstance(item, dict) and item.get("id") else None


def _record(path, item):
    os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
    durable.replace_file(path, json.dumps(item).encode("utf-8"), 0o600)
