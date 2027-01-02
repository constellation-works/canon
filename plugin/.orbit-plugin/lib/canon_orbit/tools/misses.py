"""canon.misses: file the reviewer's not-cited findings as misses.

A reviewer reports a violated rule the task's standards note did not cite as
`STD-nn §Rn (not cited)` in a finding of its `review-report.json`. A reviewer's run is read-only,
so this deterministic step reads the report of one task, or of every task in review in this
workspace, and files each such finding through canon.gap as a miss, which also adds the rule to
the task's note with source `review`; that is what keeps a second pass from filing it again.

A finding is untrusted text: only the standard and rule number of a match are used, and the
finding's own words go into the item's text, bounded. Nothing in it selects a tool, a task or a
workspace.
"""

import json
import re

from ..errors import ToolError
from . import gap, notes

REPORT = "review-report.json"
DEFAULT_LIMIT = 20
LIST_LIMIT = 500
TEXT_LIMIT = 1500
# Skipped, not failed: the miss is on the note already, or there is no rule here to put it on.
SKIPS = ("already_recorded", "standard_not_adopted", "rule_not_defined", "task_terminal")
_NOT_CITED = re.compile(r"(STD-\d{1,6})\s*§\s*(R[1-9]\d{0,5})\s*\(not cited\)", re.IGNORECASE)


def run(request, ctx):
    task_id = request.get("task_id")
    if task_id is not None and "limit" in request:
        raise ToolError("invalid_input",
                        "limit applies only to a workspace sweep; omit task_id or omit limit")
    limit = request.get("limit", DEFAULT_LIMIT)
    pins = notes.Pins(ctx)
    pins.adopted()  # a workspace that adopts nothing is refused before Orbit is called
    with ctx.lock("misses"):
        if task_id is not None:
            ids, truncated = [task_id], False
        else:
            listed = ctx.orbit.call("orbit.task.list", {"status": ["review"], "limit": LIST_LIMIT,
                                                        "fields": ["id", "status"]})
            ids = [task["id"] for task in listed.get("tasks") or ()
                   if task.get("id") and task.get("status") == "review"]
            truncated = bool(listed.get("truncated"))
        result = _sweep(ctx, pins, ids, task_id is not None, limit)
    result.update(mode="single" if task_id is not None else "sweep", list_truncated=truncated)
    if result["failed"]:
        raise ToolError("misses_incomplete",
                        "%d miss(es) could not be filed; see detail.failed" % len(result["failed"]),
                        retryable=True, detail=result)
    return result


def _sweep(ctx, pins, ids, single, limit):
    """Files the misses of each task in `ids`. `limit` counts the filings tried, done or failed: a
    report that cannot be read fails too, but must not keep later findings waiting."""
    filed, skipped, waiting, failed, reports, tried = [], [], [], [], 0, 0
    for task_id in ids:
        try:
            report = _report(ctx, task_id)
        except ToolError as error:
            if single:
                raise
            failed.append({"task_id": task_id, "code": error.code, "message": error.message})
            continue
        if report is None:
            continue
        reports += 1
        seen = set()
        for finding, std_id, rule in not_cited(report):
            if (std_id, rule) in seen:
                continue
            seen.add((std_id, rule))
            record = {"task_id": task_id, "standard": std_id, "rule": rule}
            if tried >= limit:
                waiting.append(record)
                continue
            version = pins.standard(std_id)
            request = {
                "rule": "%s@%s §%s" % (std_id, version[0] if version else 0, rule),
                "text": _text(task_id, report, finding),
            }
            try:
                out = gap.file_miss(ctx, request, task_id, pins)
            except ToolError as error:
                skip = error.code in SKIPS
                (skipped if skip else failed).append(
                    dict(record, code=error.code, message=error.message))
                tried += not skip
                continue
            tried += 1
            filed.append(dict(record, item=out["item"].get("id")))
    return {"reports": reports, "filed": filed, "skipped": skipped, "waiting": waiting,
            "failed": failed}


def _report(ctx, task_id):
    """The task's review report, or None when the callback says it has none.

    Orbit's own reader takes missing or null `findings` as no findings, so this does too.
    """
    try:
        got = ctx.orbit.call("orbit.task.artifact", {"action": "get", "id": task_id,
                                                     "path": REPORT})
    except ToolError as error:
        if _report_absent(error, task_id):
            return None
        raise
    try:
        report = json.loads(got.get("content") or "")
    except (TypeError, ValueError):
        raise ToolError("review_report_unreadable",
                        "%s of %s is not JSON" % (REPORT, task_id)) from None
    if not isinstance(report, dict):
        raise ToolError("review_report_invalid",
                        "%s of %s must be a JSON object" % (REPORT, task_id))
    if not isinstance(report.get("findings"), (list, type(None))):
        raise ToolError("review_report_invalid",
                        "findings in %s of %s must be an array" % (REPORT, task_id))
    return report


def _report_absent(error, task_id):
    """True when Orbit refused the call because this task has no review report.

    Only the refusal decides: `Orbit.call` picks the complete JSON error object or final plain
    line out of the whole callback. The stderr excerpt may hold a warning that names the missing
    report ahead of another failure, so it is not read. A JSON refusal is classified from its own
    `message` field, without any formatted code suffix; a plain refusal carries no code suffix. In
    either case the message has to equal one of the two forms for exactly this report, or open
    with that form followed by `;` for Orbit's hint.
    """
    structured = (error.detail or {}).get("refusal")
    if isinstance(structured, dict) and isinstance(structured.get("message"), str):
        message = structured["message"]
    else:
        message = error.message
        for prefix in ("orbit.task.artifact failed: ", "error: "):
            if message.startswith(prefix):
                message = message[len(prefix):]
    forms = ("task artifact not found: %s/%s" % (task_id, REPORT),
             "not_found: artifact %s of %s" % (REPORT, task_id))
    return any(message == form or message.startswith(form + ";") for form in forms)


def not_cited(report):
    """`[(finding key, standard, rule)]` for each `STD-nn §Rn (not cited)` in the findings."""
    found = []
    for index, finding in enumerate(report.get("findings") or ()):
        if not isinstance(finding, dict) or not isinstance(finding.get("summary"), str):
            continue
        for match in _NOT_CITED.finditer(finding["summary"]):
            found.append((index, match.group(1).upper(), match.group(2).upper()))
    return found


def _text(task_id, report, finding_index):
    """The item's text. Orbit also takes one path as plain text. Any other shape names no path, and
    a character no command line can carry becomes `?`, so the finding is still filed."""
    finding = (report.get("findings") or [])[finding_index]
    where = "violated on %s, not cited (review %s, finding %s" % (
        task_id, report.get("attempt_id") or "?", finding.get("id") or "?")
    paths = finding.get("paths")
    paths = [paths] if isinstance(paths, str) else paths if isinstance(paths, list) else []
    paths = [path for path in paths if isinstance(path, str)]
    head = where + (": " + ", ".join(paths[:5]) if paths else "") + "): "
    text = (head + " ".join(str(finding["summary"]).split()))[:TEXT_LIMIT]
    return text.encode("utf-8", "replace").decode("utf-8").replace("\0", "?")
