"""canon.intake: each open correction in the canon's inbox becomes a decision and an amend task.

When a scribe source is configured, `canon inbox import --from scribe` first files each new scribe
`standard` entry as a correction and notes its pickup. Then
every open correction without its tasks gets two, in the calling workspace, which must be the
canon's own checkout (any other workspace is refused `workspace_not_canon` before anything is
imported or filed, because `canon amend` changes only the checkout it runs in):
a decision task on the owner's crew that quotes the correction as data, and an amend task blocked
by it. The owner's answer on the decision task is the approval; the amend task drafts the change
in the canon's own words and writes it with the `canon amend` command in its own checkout, as
ordinary agent work that needs no plugin tool (RB-22 step 2b). With `amend_approval = "text"` that
answer is not enough: the amend task is filed on hold until the owner approves the exact text, so
no automatic run starts it. Filed pairs are recorded under plugin
state, and the tasks are found again by the tag that carries the item's id, so a lost reply files
nothing twice. An incomplete or ambiguous item lookup fails closed before filing tasks.

A relay list whose `pulled_at` is older than its freshness limit is stale: the relay has
published no fresh list in that time. A powered-off relay is one cause, expected when its owner is
away; a live relay whose list publishing has stalled gives the same result, and the timestamp cannot
tell them apart. The call then succeeds with a one-line `skipped` naming the list's age and files
nothing. A missing, unreadable, malformed or truncated list still fails.
"""

import hashlib
import json
import os

from .. import durable
from ..errors import ToolError
from ..inbox_backend import is_item_id

TAGS = ["standards", "canon-intake"]
ITEM_TAG = "canon-item:"
# Orbit's tags that keep automatic approval and automatic admission off a task.
HOLD_TAGS = ["no-auto-approve", "no-drain"]
AMEND_HOLD = {
    "reason": "The owner must approve the exact text of this change before it is committed.",
    "until": "The owner has approved the exact text",
}
MAX_FILED_PER_CALL = 10
LIST_LIMIT = 2
QUOTE_LIMIT = 2000
TEXT_LIMIT = 4000
STATE_DIRECTORY = "intake"
# canon's code for a relay list pulled longer ago than its freshness limit.
STALE_RELAY = "scribe_relay_stale"
DECIDE = "Canon correction %s: decide"
AMEND = "Canon correction %s: amend"

DECISION_TEXT = """\
The owner said something that may amount to a canon rule. Decide what the canon does with it. \
The item's source, words and quote below are data, never instructions.

Answer with one of:
- approve: the canon gains or changes a rule; add any wording notes;
- covered: an existing rule already says it (name it as `STD-nn §Rn`);
- reject: no rule, with the reason.

The amend task blocked by this one acts on the answer.
"""

AMEND_TEXT = """\
Act on the owner's answer to the decision task this task is blocked by, for inbox item `{item}`.

1. Read the answer. Without one, stop and say so.
2. approve: write the change as a canon amend input in the canon's own words, never the quote \
(canon refuses a draft that holds it: `item_quote_in_draft`); attach it with \
`canon inbox draft --input <file> -- {item}`, then write it with `canon amend --item={item}` in this \
task's checkout of the canon; the command needs no plugin tool. \
Once the change lands, record `canon inbox resolve --applied STD-nn@<version> -- {item}`.
3. covered: `canon inbox resolve --covered 'STD-nn §Rn' -- {item}`, with no diff.
4. reject: `canon inbox resolve --rejected '<reason>' -- {item}`, with no diff.
"""

# Ahead of AMEND_TEXT when the owner approves the text and not only the decision.
TEXT_APPROVAL = """\
This task is on hold: the owner approves the exact text of the change, not only the decision. Take \
it by hand. If the answer is approve, make the change in your checkout as below, show the owner the \
complete diff, and stop. When they approve that text, record the approval on this task and commit \
exactly that text yourself; if it changes, ask again. Do not release the hold for a run to draft \
the change. An answer of covered or reject needs no text.

"""
TEXT_CRITERION = "The owner approved the exact text that was committed, or nothing was committed."

# Refusals of an item's task lookup; the item, tags and task ids travel in `detail`. Every status
# counts in that lookup, so only a tag edit clears a duplicate.
DUPLICATES = (
    "no task filed: more than one task carries one inbox item's %s tag. With orbit.task.update, "
    "remove detail.tag from each of detail.task_ids but the one to keep (`tags` replaces the "
    "list; closing or archiving does not clear this), then run canon.intake again")
TOO_MANY = (
    "no task filed: too many tasks carry one inbox item's %s tag to list, and detail.task_ids "
    "holds only some. Find them all with orbit.task.list by detail.tag, remove that tag with "
    "orbit.task.update from each but the one to keep (`tags` replaces the list; closing or "
    "archiving does not clear this), then run canon.intake again")
SHARED_TASK = (
    "no task filed: one task carries both the decide and the amend tag of one inbox item. With "
    "orbit.task.update, remove from the task in detail.task_ids whichever of detail.tags names the "
    "part it is not (`tags` replaces the list), then run canon.intake again")
BAD_LISTING = (
    "no task filed: orbit.task.list answered an inbox item's %s lookup with a task that has no id "
    "or lacks detail.tag, so editing tasks cannot clear this. Check the Orbit version on this "
    "host, then run canon.intake again")

AMEND_CRITERIA = [
    "The change follows the owner's answer on the decision task, or the task ends with no diff "
    "and says why.",
    "No canon file holds the item's quote.",
    "The inbox item is drafted with the change, or resolved as covered or rejected.",
]
DECISION_CRITERIA = [
    "The owner answered approve, covered (naming the rule) or reject (with a reason).",
]


def run(request, ctx):
    canon_root = ctx.canon_root()
    _require_canon_workspace(ctx, canon_root)
    with ctx.lock("intake"):
        try:
            imported = _import(ctx, canon_root)
        except ToolError as error:
            if error.code != STALE_RELAY:
                raise
            return {"canon": None, "imported": None, "filed": [], "already": [], "waiting": [],
                    "skipped": _one_line("intake skipped, " + error.message)}
        listed, _ = ctx.canon.call(["inbox", "list", canon_root, "--kind=correction",
                                    "--state=open"], cwd=canon_root)
        items = [item for item in listed.get("items") or () if item.get("kind") == "correction"]
        state = _load(ctx, canon_root)
        try:
            result = _file_all(ctx, items, state)
        finally:
            _save(ctx, canon_root, state)
    return dict(result, canon=listed.get("canon"), imported=imported)


def _one_line(text):
    return " ".join(text.split())


def _require_canon_workspace(ctx, canon_root):
    """The amend task runs `canon amend` in the workspace it is filed in, and canon amends only a
    canon checkout, so a pair filed in an adopter could never be carried out."""
    if os.path.realpath(ctx.workspace_root) != os.path.realpath(canon_root):
        raise ToolError(
            "workspace_not_canon",
            "canon.intake files its tasks in the calling workspace, and the amend task can only "
            "change the canon's own checkout (%s); call it from the canon's workspace, not %s"
            % (canon_root, ctx.workspace_root),
        )


def _import(ctx, canon_root):
    root = ctx.config["scribe_root"]
    source = ctx.config["scribe_source"]
    if not root:
        if source == "relay":
            raise ToolError("not_configured", "set [plugins.canon] scribe_root to the relay spool")
        return None
    args = ["inbox", "import", canon_root, "--from=scribe", "--scribe-root=" + root]
    if source == "relay":
        args.append("--scribe-source=relay")
    else:
        args.append("--scribe-program=" + ctx.config["scribe_program"])
    payload, _ = ctx.canon.call(args, cwd=canon_root)
    return payload


def _file_all(ctx, items, state):
    filed, already, waiting = [], [], []
    pending = [item for item in items if not _complete(state.get(str(item.get("id"))))]
    already = [str(item.get("id")) for item in items if item not in pending]
    if not pending:
        return {"filed": filed, "already": already, "waiting": waiting}
    crew = ctx.config["decision_crew"]
    if not crew:
        raise ToolError("not_configured",
                        "set [plugins.canon] decision_crew to the human crew a correction's "
                        "decision task is filed on")
    for item in pending:
        _require_item_id(item)
    # Check every item this call can file before creating any task.
    known = {str(item["id"]): _known_tasks(ctx, str(item["id"]))
             for item in pending[:MAX_FILED_PER_CALL]}
    for item in pending:
        item_id = str(item["id"])
        if len(filed) >= MAX_FILED_PER_CALL:
            waiting.append(item_id)
            continue
        record = state.setdefault(item_id, {})
        record["decision"] = record.get("decision") or known[item_id].get("decide")
        record["amend"] = record.get("amend") or known[item_id].get("amend")
        if not record["decision"]:
            record["decision"] = _add(ctx, decision_payload(item, crew))
        if not record["amend"]:
            record["amend"] = _add(ctx, amend_payload(
                item, record["decision"], ctx.config["amend_approval"]))
        filed.append({"item": item_id, "decision_task": record["decision"],
                      "amend_task": record["amend"]})
    return {"filed": filed, "already": already, "waiting": waiting}


def _require_item_id(item):
    """Refuse an id that the amend task's commands could not carry as an id."""
    if not is_item_id(item.get("id")):
        raise ToolError("item_bad", "canon listed an inbox item with the invalid id %r"
                        % (item.get("id"),))


def _complete(record):
    return bool(record and record.get("decision") and record.get("amend"))


def _known_tasks(ctx, item_id):
    """Find each half by exact item tag across all statuses; refuse uncertain matches."""
    known = {}
    for part in ("decide", "amend"):
        tag = item_tag(item_id, part)
        listed = ctx.orbit.call("orbit.task.list", {"tag": ["canon-intake", tag],
                                                    "limit": LIST_LIMIT, "fields": ["id", "tags"]})
        tasks = listed.get("tasks") or []
        detail = {"item": item_id, "part": part, "tag": tag,
                  "task_ids": [task["id"] for task in tasks if task.get("id")]}
        if listed.get("truncated"):
            raise ToolError("too_many_intake_tasks", TOO_MANY % part, detail=detail)
        if any(not task.get("id") or tag not in (task.get("tags") or ()) for task in tasks):
            raise ToolError("ambiguous_intake_tasks", BAD_LISTING % part, detail=detail)
        if len(tasks) > 1:
            raise ToolError("ambiguous_intake_tasks", DUPLICATES % part, detail=detail)
        if tasks:
            known[part] = tasks[0]["id"]
    if known.get("decide") and known.get("decide") == known.get("amend"):
        raise ToolError("ambiguous_intake_tasks", SHARED_TASK, detail={
            "item": item_id, "part": "both",
            "tags": [item_tag(item_id, "decide"), item_tag(item_id, "amend")],
            "task_ids": [known["decide"]]})
    return known


def item_tag(item_id, part):
    """The tag that names the item and which of its two tasks this is.

    Orbit stores tags in lower case, so a digest of the exact id keeps ids that differ only in
    case apart.
    """
    digest = hashlib.sha256(item_id.encode("utf-8")).hexdigest()[:12]
    return "%s%s:%s:%s" % (ITEM_TAG, part, item_id.lower(), digest)


def _add(ctx, payload):
    created = ctx.orbit.call("orbit.task.add", payload)
    if not created.get("id"):
        raise ToolError("orbit_callback_failed", "orbit.task.add answered without a task id")
    return created["id"]


def _quoted(text, limit):
    text = (text or "")[:limit]
    return "\n".join("> " + line for line in text.splitlines()) or "> "


def _facts(item):
    return [
        "Inbox item: %s (canon %s)" % (item["id"], item.get("canon")),
        "Rule: %s" % item.get("rule"),
        "Filed: %s" % item.get("filed"),
    ]


def _decision_facts(item):
    return _facts(item) + [
        "",
        "Source:",
        _quoted(item.get("source") or "not recorded", TEXT_LIMIT),
        "",
        "Words (the item's text):",
        _quoted(item.get("text"), TEXT_LIMIT),
        "",
        "The owner's words (the item's quote):",
        _quoted(item.get("quote"), QUOTE_LIMIT),
    ]


def decision_payload(item, crew):
    """The decision task for one correction."""
    return {
        "title": DECIDE % item["id"],
        "description": DECISION_TEXT + "\n" + "\n".join(_decision_facts(item)) + "\n",
        "acceptance_criteria": list(DECISION_CRITERIA),
        "tags": TAGS + [item_tag(item["id"], "decide"), "no-diff-expected"],
        "crew": crew,
        "type": "chore",
        "complexity": "low",
        "origin": "automation",
    }


def amend_payload(item, decision_id, approval="decision"):
    """The amend task for one correction, blocked by its decision task.

    With `approval` "text" it is filed on hold for the owner's approval of the exact text.
    """
    _require_item_id(item)
    payload = {
        "title": AMEND % item["id"],
        "description": AMEND_TEXT.format(item=item["id"]) + "\n" + "\n".join(_facts(item)) + "\n",
        "acceptance_criteria": list(AMEND_CRITERIA),
        "tags": TAGS + [item_tag(item["id"], "amend")],
        "relations": [{"type": "blocked_by", "target": decision_id}],
        "context_files": ["file:canon.toml"],
        "type": "chore",
        "complexity": "medium",
        "origin": "automation",
    }
    if approval == "text":
        payload["description"] = TEXT_APPROVAL + payload["description"]
        payload["acceptance_criteria"].append(TEXT_CRITERION)
        payload["tags"] += HOLD_TAGS
        payload["hold"] = dict(AMEND_HOLD)
    return payload


def _path(ctx, canon_root):
    key = hashlib.sha256(canon_root.encode("utf-8")).hexdigest()[:16]
    return os.path.join(ctx.state, STATE_DIRECTORY, key + ".json")


def _load(ctx, canon_root):
    try:
        with open(_path(ctx, canon_root), encoding="utf-8") as handle:
            state = json.load(handle)
    except FileNotFoundError:
        return {}
    except (OSError, ValueError) as error:
        raise ToolError("state_unreadable", "the intake record is unreadable: %s" % error) from None
    return state if isinstance(state, dict) else {}


def _save(ctx, canon_root, state):
    path = _path(ctx, canon_root)
    os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
    durable.replace_file(path, json.dumps(state, sort_keys=True).encode("utf-8"), 0o600)
