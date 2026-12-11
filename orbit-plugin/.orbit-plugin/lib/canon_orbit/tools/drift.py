"""canon.drift: keep the calling workspace's one open sync task matched to the canon.

`canon status` reads the workspace's pins from git objects at the adopter's branch on origin,
never its working tree, against the canon at `canon_ref`. The adapter adds the task: when the
workspace is behind it files one sync task, moves a task that has not started to the new target,
and leaves a started one alone. With no drift it changes nothing and starts no agent. Every call
is bound to the calling workspace; Orbit, not this tool, dispatches the task and owns its worktree.

Before it files or refreshes a task, or while an unstarted one waits, it runs canon.sync's
preflight at the target commit: the sync task's own fetch path. A ready preflight's proof goes
into the task's description. A hold files and refreshes nothing: the call answers `held` with the
hold's code, reason and owner route, and the next call checks again.
"""

import os
import re

from ..errors import ToolError
from . import sync

TAG_SYNC = "standards-sync"
TAGS = ["standards", TAG_SYNC, "canon-orbit"]
REQUIRED_TOOLS = ["canon.sync"]
REFRESHABLE = ("proposed", "backlog")
OPEN = ("proposed", "backlog", "in-progress", "review", "blocked", "someday")
BEHIND = ("behind", "unreadable")
TITLE_PREFIX = "Sync vendored standards: "
_TARGET_LINE = re.compile(r"^Target: (.+)$", re.MULTILINE)
_TARGET_ITEM = re.compile(r"(STD-\d+)@(\d+)")

INSTRUCTIONS = """\
Re-vendor this repository's `docs/standards/` and the managed block in its `AGENTS.md` from the \
canon, at the commit named in `canon_commit` below. The pins here are behind it.

Steps:
1. Call `canon.sync` with `preflight: true` and this task's `canon_commit`. If `ready` is false, \
edit nothing and stop blocked on the hold, quoting its `code`, `reason` and `route`. Never run \
`canon fetch`, `git ls-remote` or a canon clone yourself, and never ask for credentials or wider \
access.
2. Call `canon.sync` with this task's `canon_commit`. It writes only the vendored copy and the \
block, then runs the vendored `check.sh`.
3. Read `changelog` in its `sync` output. For each new or changed rule this repository's code \
does not meet, file a `proposed` conformance task (relation `spawned_from` this task) citing \
`STD-nn@v §Rn`. Do not change code here. When a changed standard's adoption note requires a new \
gate before or with the re-pin and this repository has neither that gate nor a recorded \
deviation for it, file that gate's task first, revert the re-pin edits and stop blocked on it.
4. Leave the files for the pipeline to deliver.
"""

ACCEPTANCE_CRITERIA = [
    "`sh docs/standards/check.sh` passes.",
    "The pins in `docs/standards/canon.lock` equal the canon versions at `canon_commit`.",
    "The diff touches only `docs/standards/` and the managed block in `AGENTS.md`.",
    "Each changed rule has a conformance task or a line in the execution summary saying why "
    "none is needed.",
]


def run(request, ctx):
    canon_root = ctx.canon_root()
    if not ctx.config["clones"]:
        raise ToolError("not_configured",
                        "set [plugins.canon] clones to the directory holding the adopters' "
                        "clones (each at <clones>/<name>), so canon.drift can read this "
                        "workspace's pins from git objects")
    payload, _ = ctx.canon.call(["status", canon_root, "--rev=" + ctx.config["canon_ref"],
                                 "--clones=" + ctx.config["clones"]], cwd=canon_root)
    adopter = _adopter(payload, ctx.workspace_root)
    behind = [{"id": pin["id"], "pinned": pin.get("pinned"), "canon": pin.get("current")}
              for pin in adopter.get("pins") or ()
              if pin.get("distance") in BEHIND and isinstance(pin.get("current"), int)]
    commit = payload.get("commit")
    with ctx.lock("drift"):
        action, task, check = reconcile(
            ctx, commit, behind, lambda: sync.preflight(ctx, canon_root, commit))
    return {
        "canon_commit": commit,
        "adopter": adopter.get("name"),
        "ref": adopter.get("ref"),
        "behind": behind,
        "action": action,
        "task_id": task.get("id") if task else None,
        "task_status": task.get("status") if task else None,
        "preflight": check,
    }


def _adopter(payload, root):
    """The canon's adopter whose clone is the calling workspace, read; refused otherwise."""
    adopters = payload.get("adopters") or []
    for adopter in adopters:
        clone = adopter.get("clone")
        if isinstance(clone, str) and os.path.realpath(clone) == root:
            if adopter.get("state") != "read":
                raise ToolError(
                    "adopter_unread",
                    "canon status could not read this workspace's pins: %s%s"
                    % (adopter.get("reason"),
                       " (%s)" % adopter["error"] if adopter.get("error") else ""),
                    retryable=adopter.get("reason") == "ref_unavailable",
                )
            return adopter
    raise ToolError(
        "workspace_not_an_adopter",
        "%s is not the clone of any adopter canon.toml lists under clones (adopters: %s)"
        % (root, ", ".join(str(adopter.get("name")) for adopter in adopters) or "none"),
    )


def reconcile(ctx, commit, behind, preflight):
    """The decision table. Returns `(action, task or None, preflight record or None)`.

    `preflight` runs only when work is behind and no task has started: a hold answers `held`
    and files or refreshes nothing.
    """
    listed = ctx.orbit.call("orbit.task.list", {
        "tag": [TAG_SYNC], "status": list(OPEN), "limit": 50,
        "fields": ["id", "title", "status", "description", "tags"],
    })
    if listed.get("truncated"):
        raise ToolError("too_many_sync_tasks",
                        "more open tasks carry the %s tag than one call lists; close the extras"
                        % TAG_SYNC)
    open_tasks = [task for task in listed.get("tasks") or ()
                  if TAG_SYNC in (task.get("tags") or []) and task.get("status") in OPEN]
    if not behind:
        return "none", (open_tasks[0] if open_tasks else None), None
    started = [task for task in open_tasks if task["status"] not in REFRESHABLE]
    if started:
        return "in_flight", started[0], None
    check = preflight()
    if not check["ready"]:
        return "held", (open_tasks[0] if open_tasks else None), check
    if not open_tasks:
        return "filed", _file(ctx, commit, behind, check), check
    task = open_tasks[0]
    target = {item["id"]: item["canon"] for item in behind}
    held = target_of(task)
    if held == target or any(version > target.get(std_id, 0) for std_id, version in held.items()):
        return "none", task, check
    title, description = render(commit, behind, check)
    updated = ctx.orbit.call("orbit.task.update", {
        "id": task["id"], "title": title, "description": description,
        "comment": "canon.drift moved this task's target to %s (canon %s)."
                   % (_target_text(behind), commit),
    })
    return "refreshed", dict(task, **{key: value for key, value in updated.items()
                                      if key in ("id", "title", "status")}), check


def _file(ctx, commit, behind, check):
    title, description = render(commit, behind, check)
    created = ctx.orbit.call("orbit.task.add", {
        "title": title,
        "description": description,
        "acceptance_criteria": list(ACCEPTANCE_CRITERIA),
        "tags": list(TAGS),
        "required_tools": list(REQUIRED_TOOLS),
        "context_files": ["dir:docs/standards", "file:AGENTS.md"],
        "type": "chore",
        "complexity": "low",
        "origin": "automation",
    })
    if not created.get("id"):
        raise ToolError("orbit_callback_failed", "orbit.task.add answered without a task id")
    return created


def target_of(task):
    """`{STD-nn: version}` a sync task was filed for, from its `Target:` line."""
    match = _TARGET_LINE.search(task.get("description") or "")
    if not match:
        return {}
    return {std_id: int(version) for std_id, version in _TARGET_ITEM.findall(match.group(1))}


def _target_text(behind):
    return ", ".join("%s@%d" % (item["id"], item["canon"]) for item in behind)


def render(commit, behind, check=None):
    """The sync task's title and description for this target, with a ready preflight's proof."""
    parts = ["%s@%s → @%d" % (item["id"], item["pinned"] if item["pinned"] is not None else "?",
                              item["canon"]) for item in behind]
    lines = [INSTRUCTIONS, "canon_commit: %s" % commit, "Target: %s" % _target_text(behind), "",
             "Behind:"]
    lines += ["- %s: pinned %s, canon %d"
              % (item["id"], item["pinned"] if item["pinned"] is not None else "unreadable",
                 item["canon"]) for item in behind]
    if check and check.get("ready"):
        lines += ["", "Source proof: canon.sync preflight read %s from %s at %s, through this "
                  "workspace's adapter, before this target was set; it would change %d file(s)."
                  % (check["commit"], check.get("url") or "the declared source",
                     check["checked_at"], len(check["changed"]) + len(check["removed"]))]
    return TITLE_PREFIX + ", ".join(parts), "\n".join(lines) + "\n"
