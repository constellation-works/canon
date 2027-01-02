"""canon.drift: keep the calling workspace's one open sync task matched to the canon.

`canon status` reads the workspace's pins from git objects at the adopter's branch on origin,
never its working tree, against the canon at `canon_ref`. The adapter adds the task: when the
workspace is behind it files one sync task, moves a task that has not started to the new target,
and leaves a started one alone. With no drift it changes nothing and starts no agent. Every call
is bound to the calling workspace; Orbit, not this tool, dispatches the task and owns its worktree.

Before it files or refreshes a task, or while an unstarted one waits, it runs canon.sync's
preflight at the target commit: the sync task's own fetch path. A ready preflight's proof goes
into the task's description. A hold files nothing. It holds an unstarted task instead: `no-drain`
keeps Orbit's automatic admission off it, and the `canon-preflight-hold` tag marks the hold as this
tool's, so only a later ready call releases it. The call answers `held` with the hold's code,
reason and owner route, and the next call checks again.

What a sync task targets, and whether its text is current, are read from the tags this tool writes
with the description (`canon-target:`, `canon-proof:`), never from the description's words, which
may quote another task's.

A read can be older than the one a waiting task was written for, when `canon_ref` or the clone
behind it went back. A standard an older canon does not have yet looks the same as one the canon
removed, so a task whose proof tag names another commit is rewritten only for a read `read_order`
proves newer. When it cannot tell, the call answers `unordered` and the task stays as it is, marked
once with the `canon-order-unknown` tag and a comment. That tag holds nothing: the task can start.
"""

import hashlib
import os
import re
import shutil

from .. import process
from ..errors import ToolError
from . import sync

TAG_SYNC = "standards-sync"
TAGS = ["standards", TAG_SYNC, "canon-orbit"]
REQUIRED_TOOLS = ["canon.sync"]
REFRESHABLE = ("proposed", "backlog")
OPEN = ("proposed", "backlog", "in-progress", "review", "blocked", "someday")
BEHIND = ("behind", "unreadable")
TITLE_PREFIX = "Sync vendored standards: "
NO_DRAIN = "no-drain"
HOLD_TAG = "canon-preflight-hold"
HOLD_UNTIL = "canon.drift releases this hold on the first ready preflight of the target"
HOLD_REASON_WIDTH = 240
TARGET_TAG = "canon-target:"
PROOF_TAG = "canon-proof:"
ORDER_TAG = "canon-order-unknown"
# Orbit stores tags in lower case.
_TARGET = re.compile(re.escape(TARGET_TAG) + r"(std-\d+)@(\d+)")
_COMMIT = r"[0-9a-f]{40}|[0-9a-f]{64}"
_PROOF = re.compile(re.escape(PROOF_TAG) + r"(%s):[0-9a-f]{12}" % _COMMIT)
OLDER, NEWER = "older", "newer"
GIT_TIMEOUT = 10
GIT_OUTPUT_CAP = 64 * 1024
# The sealed settings canon's own git calls use (the kit's `cw_git::Git::sealed`): no config but the
# clone's, and nothing in that one that starts a program or reaches a network.
GIT_OPTIONS = ("-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false",
               "-c", "protocol.allow=never")
GIT_ENV = {"GIT_CONFIG_NOSYSTEM": "1", "GIT_ATTR_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null",
           "GIT_NO_REPLACE_OBJECTS": "1", "GIT_NO_LAZY_FETCH": "1", "GIT_ALLOW_PROTOCOL": "",
           "GIT_TERMINAL_PROMPT": "0", "LC_ALL": "C"}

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
    args = ["status", canon_root, "--rev=" + ctx.config["canon_ref"]]
    candidates = _candidate_adopters(ctx.config["clones"], ctx.workspace_root)
    if candidates:
        args.append("--clones=" + ctx.config["clones"])
        args.extend("--adopter=" + name for name in candidates)
    payload, _ = ctx.canon.call(args, cwd=canon_root)
    try:
        adopter = _adopter(payload, ctx.workspace_root)
    except ToolError as exc:
        if exc.code != "workspace_not_an_adopter" or not candidates:
            raise
        # The filtered call omits undeclared names; re-read canon.toml's full list without
        # --clones so the refusal names the declared adopters instead of reporting none.
        rev = payload.get("commit")
        if not isinstance(rev, str) or not rev:
            rev = ctx.config["canon_ref"]
        all_payload, _ = ctx.canon.call(["status", canon_root, "--rev=" + rev], cwd=canon_root)
        _adopter(all_payload, ctx.workspace_root)
        raise
    behind = [{"id": pin["id"], "pinned": pin.get("pinned"), "canon": pin.get("current")}
              for pin in adopter.get("pins") or ()
              if pin.get("distance") in BEHIND and isinstance(pin.get("current"), int)]
    commit = payload.get("commit")
    current = {item["id"]: item["version"] for item in payload.get("standards") or ()
               if isinstance(item.get("version"), int)}
    with ctx.lock("drift"):
        action, task, check = reconcile(
            ctx, commit, behind, lambda: sync.preflight(ctx, canon_root, commit), current)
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


def _candidate_adopters(clones, root):
    """Names under `clones` whose real path is the calling workspace `root`.

    `canon status` resolves each declared adopter's clone to `<clones>/<name>` (one plain path
    segment), so only matching entries can be this workspace; passing them via `--adopter` keeps
    `canon.drift` from scanning every other adopter's repository.
    """
    try:
        entries = sorted(os.listdir(clones))
    except OSError:
        base = os.path.basename(root)
        return [base] if base and os.path.realpath(os.path.join(clones, base)) == root else []
    return [name for name in entries if os.path.realpath(os.path.join(clones, name)) == root]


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


def _open_sync_tasks(ctx):
    """The open tasks that carry the sync tag, from one listing; refused when the listing is cut."""
    listed = ctx.orbit.call("orbit.task.list", {
        "tag": [TAG_SYNC], "status": list(OPEN), "limit": 50,
        "fields": ["id", "title", "status", "description", "tags"],
    })
    if listed.get("truncated"):
        raise ToolError("too_many_sync_tasks",
                        "more open tasks carry the %s tag than one call lists; close the extras"
                        % TAG_SYNC)
    return [task for task in listed.get("tasks") or ()
            if TAG_SYNC in (task.get("tags") or []) and task.get("status") in OPEN]


def _started(tasks):
    return [task for task in tasks if task["status"] not in REFRESHABLE]


def reconcile(ctx, commit, behind, preflight, current=None):
    """The decision table. Returns `(action, task or None, preflight record or None)`.

    `preflight` runs only when work is behind and no task has started. A hold answers `held`:
    with no task it files nothing, and an unstarted task is held (`hold`, `no-drain`, marked) with
    its description left alone. A ready check files a task, or moves or refreshes an unstarted
    one, and releases the hold this tool set.

    What a rewrite may replace depends on the task's proof tags:

    - One that names this commit: the task is rewritten.
    - One that names another commit: only a read `read_order` proves newer rewrites the task. An
      older read leaves it, and so does an unknown order, which answers `unordered` on every call
      and marks the task once.
    - None: a task from before the tags is rewritten once.
    - Several, or one in another form: they name no single commit to protect, so the task is
      rewritten and the comment says so.

    The preflight can take a minute, and git up to 20 seconds more. When a task was open before
    them, the open tasks are listed again after both and that listing decides: a write sends the tag
    list Orbit holds then, so a tag written meanwhile is kept, and a task started meanwhile is left
    alone. An order holds only for the proof and targets it was read for. If the second listing has
    others and a rewrite would need an order for them, the call writes nothing and answers `none`;
    the next call compares again. With no task open before the preflight, nothing is listed again.

    The gap between the second listing and the update is still open. Nothing slow runs in it, and
    Orbit cannot close it: its update guarded by `expected_revision` takes no tags.
    """
    open_tasks = _open_sync_tasks(ctx)
    if not behind:
        return "none", (open_tasks[0] if open_tasks else None), None
    started = _started(open_tasks)
    if started:
        return "in_flight", started[0], None
    target = {item["id"]: item["canon"] for item in behind}
    current = current if current is not None else target
    check = preflight()
    compared = order = None
    if open_tasks:
        if check["ready"] and _needs_order(open_tasks[0], commit, target, current):
            compared = _record(open_tasks[0])
            order = read_order(ctx.canon_root(), commit, proof_of(open_tasks[0]))
        open_tasks = _open_sync_tasks(ctx)
        started = _started(open_tasks)
        if started:
            return "in_flight", started[0], check
    if not open_tasks:
        if not check["ready"]:
            return "held", None, check
        return "filed", _file(ctx, commit, behind, check), check
    task = open_tasks[0]
    if not check["ready"]:
        return "held", _hold(ctx, task, check), check
    rewrite, unordered = _outdated(task, commit, target, current), False
    if _needs_order(task, commit, target, current):
        if _record(task) != compared:
            return "none", task, check
        rewrite, unordered = order == NEWER, order is None
    tags = list(task.get("tags") or ())
    wanted = tags
    changes, notes = {}, []
    if rewrite:
        title, description = render(commit, behind, check)
        changes.update(title=title, description=description)
        wanted = [tag for tag in tags if not tag.startswith((TARGET_TAG, PROOF_TAG))]
        wanted += record_tags(commit, behind)
        if target_of(task) != target:
            notes.append("canon.drift moved this task's target to %s (canon %s)."
                         % (_target_text(behind), commit))
        else:
            notes.append("canon.drift refreshed this task's instructions and proof at canon %s."
                         % commit)
        if not proof_of(task) and any(tag.startswith(PROOF_TAG) for tag in tags):
            notes.append("Its proof tags named no single commit, so there was nothing to compare.")
    if unordered and ORDER_TAG not in tags:
        wanted = wanted + [ORDER_TAG]
        notes.append("canon.drift kept this task as it is: it could not tell whether canon %s is "
                     "newer than %s, which the task was written for. To have the task rewritten, "
                     "remove its `%s` tag." % (commit, proof_of(task), PROOF_TAG))
    elif not unordered and ORDER_TAG in tags:
        wanted = [tag for tag in wanted if tag != ORDER_TAG]
        if not rewrite:
            notes.append("canon.drift no longer needs the order of the two commits, so it removed "
                         "`%s`." % ORDER_TAG)
    if HOLD_TAG in tags:
        wanted = [tag for tag in wanted if tag not in (HOLD_TAG, NO_DRAIN)]
        if NO_DRAIN in tags:
            changes["hold"] = {}
        notes.append("canon.drift released its hold: canon %s has a ready preflight." % commit)
    if wanted != tags:
        changes["tags"] = wanted
    if not changes:
        return "unordered" if unordered else "none", task, check
    updated = ctx.orbit.call("orbit.task.update", dict(changes, id=task["id"],
                                                       comment=" ".join(notes)))
    task = dict(task, **{key: value for key, value in updated.items()
                         if key in ("id", "title", "status")})
    return "unordered" if unordered else "refreshed", task, check


def _outdated(task, commit, target, current):
    """Whether the task's targets or proof are not this read's, and no target is ahead of it."""
    held = target_of(task)
    if held == target:
        return not _current(task, commit)
    return not any(std_id in current and version > current[std_id]
                   for std_id, version in held.items())


def _needs_order(task, commit, target, current):
    """Whether a rewrite would replace the record of one other commit."""
    return proof_of(task) not in (None, commit) and _outdated(task, commit, target, current)


def _record(task):
    """What an order is read for: the task, the commit it was written for and its targets."""
    return task["id"], proof_of(task), target_of(task)


def _file(ctx, commit, behind, check):
    title, description = render(commit, behind, check)
    created = ctx.orbit.call("orbit.task.add", {
        "title": title,
        "description": description,
        "acceptance_criteria": list(ACCEPTANCE_CRITERIA),
        "tags": TAGS + record_tags(commit, behind),
        "required_tools": list(REQUIRED_TOOLS),
        "context_files": ["dir:docs/standards", "file:AGENTS.md"],
        "type": "chore",
        "complexity": "low",
        "origin": "automation",
    })
    if not created.get("id"):
        raise ToolError("orbit_callback_failed", "orbit.task.add answered without a task id")
    return created


def _hold(ctx, task, check):
    """Holds an unstarted sync task while its preflight is held, and returns it.

    A task already on `no-drain` is left as it is: a hold this tool set, or an operator's own.
    """
    tags = list(task.get("tags") or ())
    if NO_DRAIN in tags:
        return task
    hold = check["hold"]
    ctx.orbit.call("orbit.task.update", {
        "id": task["id"],
        "hold": {"reason": _line("canon.drift: canon.sync preflight held (%s): %s"
                                 % (hold["code"], hold["reason"])),
                 "until": HOLD_UNTIL},
        "tags": tags + [tag for tag in (HOLD_TAG, NO_DRAIN) if tag not in tags],
        "comment": "canon.drift held this task: canon.sync preflight %s, so automatic admission "
                   "skips it until a ready preflight." % hold["code"],
    })
    return task


def record_tags(commit, behind):
    """The tags that record what a description was rendered for: each target, then the proof."""
    return ["%s%s@%d" % (TARGET_TAG, item["id"].lower(), item["canon"])
            for item in behind] + [_proof_tag(commit)]


def _proof_tag(commit):
    """Names the commit a description proves and a digest of the instructions it carries."""
    digest = hashlib.sha256(INSTRUCTIONS.encode("utf-8")).hexdigest()[:12]
    return "%s%s:%s" % (PROOF_TAG, commit.lower(), digest)


def _current(task, commit):
    """Whether its only proof tag is the current proof of `commit`."""
    proofs = [tag for tag in task.get("tags") or () if tag.startswith(PROOF_TAG)]
    return proofs == [_proof_tag(commit)]


def _line(text):
    """`text` on one line, at most `HOLD_REASON_WIDTH` characters: the Orbit hold-field bound."""
    text = " ".join(text.split())
    return (text if len(text) <= HOLD_REASON_WIDTH
            else text[:HOLD_REASON_WIDTH - 3] + "...")


def target_of(task):
    """`{STD-nn: version}` a sync task was filed for, from its target tags."""
    matches = (_TARGET.fullmatch(tag) for tag in task.get("tags") or ())
    return {match.group(1).upper(): int(match.group(2)) for match in matches if match}


def proof_of(task):
    """The one commit a sync task's proof tag names, or None: no tag, several, or another form."""
    tags = [tag for tag in task.get("tags") or () if tag.startswith(PROOF_TAG)]
    match = _PROOF.fullmatch(tags[0]) if len(tags) == 1 else None
    return match.group(1) if match else None


def read_order(root, commit, proof):
    """Whether `commit` is `OLDER` or `NEWER` than `proof` in the canon clone `root`, or None.

    This is the adapter's one direct git call: no canon command says which of two commits came
    first, and only their ancestry tells a standard the canon removed from one an older commit does
    not have yet. It asks both ways, because a plain no also covers unrelated commits and a history
    a shallow clone cuts off.

    None means the order cannot be read, and never fails the tool: git is missing, refuses, stalls
    or lacks a commit, or an id is not a full one (`proof` is task data). git refuses a clone that
    another user owns, since the sealed settings drop any `safe.directory`. `canon status` runs
    under the same settings.
    """
    git = shutil.which("git")
    if not git or not all(re.fullmatch(_COMMIT, name) for name in (commit, proof)):
        return None
    for first, last, order in ((commit, proof, OLDER), (proof, commit, NEWER)):
        reached = _is_ancestor(git, root, first, last)
        if reached is None:
            return None
        if reached:
            return order
    return None


def _is_ancestor(git, root, first, last):
    env = dict(GIT_ENV, PATH=os.environ.get("PATH", os.defpath),
               GIT_CEILING_DIRECTORIES=os.path.dirname(root))
    argv = [git, "--no-pager", "-C", root, *GIT_OPTIONS, "merge-base", "--is-ancestor", first, last]
    try:
        code, _, _ = process.run(argv, env=env, timeout=GIT_TIMEOUT, output_cap=GIT_OUTPUT_CAP)
    except ToolError:
        return None
    return {0: True, 1: False}.get(code)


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
                  "workspace's adapter, before this target was set%s; it would change %d file(s)."
                  % (check["commit"], check.get("url") or "the declared source",
                     check["checked_at"],
                     ", as of the canon fetch of %s" % check["fetched"]
                     if check.get("fetched") else "",
                     len(check["changed"]) + len(check["removed"]))]
    return TITLE_PREFIX + ", ".join(parts), "\n".join(lines) + "\n"
