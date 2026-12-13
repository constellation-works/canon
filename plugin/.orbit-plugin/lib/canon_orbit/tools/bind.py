"""canon.bind: write the standards note and `standards` tag onto tasks in the calling workspace.

Which standards bind a task, and which rules its text cites, is `canon resolve` over the task's
tags, `context_files` and words, run in the workspace against its vendored copy. The adapter adds
the Orbit half: the fixed-form note comment, the pilot's picks and the per-adopter report.

- One task (`task_id`): read with orbit.task.show; a note is appended, and the tag added, when the
  note is missing or its `inputs:` digest is stale.
- A sweep (no `task_id`): this workspace's open tasks through orbit.task.list, writing at most
  `limit`, then the workspace's adopter report in plugin state, which canon.status reads.

Orbit appends comments and cannot edit one, so the newest standards note is authoritative. The
task pilot's `standards` note is untrusted text: each line `STD-nn §Rn: <why>` naming a rule a
bound standard's pinned version defines becomes a `pilot` citation, at most eight; any other line
is dropped and named, never copied. Description, criteria, plan and selectors are never written.
"""

import hashlib
import json
import os
import re

from ..errors import ToolError
from . import resolve as resolve_tool

TAG = "standards"
TERMINAL = ("done", "archived", "rejected")
OPEN = ("proposed", "backlog", "in-progress", "review", "blocked", "someday")
SOURCES = ("filer", "pilot", "review")
DEFAULT_LIMIT = 20
LIST_LIMIT = 500
TASK_FIELDS = ["id", "status", "title", "description", "acceptance_criteria", "tags",
               "context_files", "comments", "pilot_notes"]
PILOT_LABEL = "standards"
PILOT_MAX_RULES = 8
PILOT_LINE_ECHO = 120
REPORT_DIRECTORY = "adopters"

_INPUTS_LINE = re.compile(r"^inputs:\s+(sha256:[0-9a-f]{16,64})$")
_ENTRY = re.compile(r"^(STD-\d+)@(\d+|\?)\s+\[([^\]]+)\](.*)$")
_SOURCE_GROUP = re.compile(r"((?:§R\d+\s+)+)\((filer|pilot|review)\)")
_RULE_TOKEN = re.compile(r"§(R\d+)")
_PICK_LINE = re.compile(r"^(STD-\d{1,6}) §(R[1-9]\d{0,5}): (\S.*)$")


def run(request, ctx):
    task_id = request.get("task_id")
    if task_id is not None and "limit" in request:
        raise ToolError("invalid_input",
                        "limit applies only to a workspace sweep; omit task_id or omit limit")
    if task_id is None and request.get("review"):
        raise ToolError("invalid_input", "review applies to one task; name task_id")
    pins = Pins(ctx)
    pins.adopted()  # an adopter with nothing vendored is refused before Orbit is called
    with ctx.lock("bind"):
        if task_id is not None:
            review = review_extra(pins, request.get("review"))
            return bind_one(ctx, pins, task_id, review)
        return _sweep(ctx, pins, request.get("limit", DEFAULT_LIMIT))


class Pins:
    """The workspace's vendored standards, read through `canon resolve`, cached for one call."""

    def __init__(self, ctx):
        self.ctx = ctx
        self._full = {}
        self._adopted = None

    def adopted(self):
        """canon's answer for the workspace with no inputs: refuses a non-adopter."""
        if self._adopted is None:
            self._adopted = resolve_tool.resolve(self.ctx)
        return self._adopted

    def standard(self, std_id):
        """`(version, defined rule numbers)` of one adopted standard, or None when not adopted."""
        if std_id not in self._full:
            payload = resolve_tool.resolve(self.ctx, standard=std_id)
            found = next((s for s in payload.get("standards") or () if s.get("id") == std_id),
                         None)
            if found is None:
                self._full[std_id] = None
            else:
                self._full[std_id] = (found.get("version"), rule_numbers(found.get("index")))
        return self._full[std_id]


def rule_numbers(index):
    """The live rule numbers of a full index."""
    numbers = set()
    for cluster in (index or {}).get("clusters") or ():
        for rule in cluster.get("rules") or ():
            rule_id = str(rule.get("id") or "")
            if re.match(r"^R\d+$", rule_id):
                numbers.add(int(rule_id[1:]))
    return numbers


def review_extra(pins, review):
    """The review citations a caller asks to add, as `{standard: [rule, ...]}`, each checked
    against the workspace's pin so a miss is never recorded against text a worker cannot read."""
    extra = {}
    for item in review or ():
        std_id, rule = item["standard"], item["rule"]
        found = pins.standard(std_id)
        if found is None:
            raise ToolError("standard_not_adopted",
                            "%s is not adopted by this workspace, so %s cannot be recorded on "
                            "its tasks" % (std_id, rule))
        if int(rule[1:]) not in found[1]:
            raise ToolError("rule_not_defined",
                            "%s@%s defines no %s; the workspace's vendored copy is what a worker "
                            "reads" % (std_id, found[0], rule))
        extra.setdefault(std_id, []).append(rule)
    return extra


def bind_one(ctx, pins, task_id, review=None):
    """Bind one task; the output names what was written."""
    task = ctx.orbit.call("orbit.task.show", {"id": task_id, "fields": TASK_FIELDS + ["terminal"]})
    status = task.get("status")
    if task.get("terminal") or status in TERMINAL:
        raise ToolError("task_terminal",
                        "task %s is %s and cannot be bound" % (task_id, status or "terminal"))
    task = dict(task, id=task.get("id") or task_id)
    plan = plan_task(ctx, pins, task, review)
    written, unchanged, unbound = [], [], []
    if plan["kind"] == "write":
        written.append(_apply(ctx, task, plan))
    elif plan["kind"] == "unchanged":
        unchanged.append(_unchanged(task["id"], plan))
    else:
        unbound.append({"task_id": task["id"], "errors": plan["errors"]})
    return _output("single", 1, written, unchanged, unbound, [], [], False, None)


def _sweep(ctx, pins, limit):
    listed = ctx.orbit.call("orbit.task.list", {
        "status": list(OPEN), "limit": LIST_LIMIT, "fields": list(TASK_FIELDS)})
    tasks = [task for task in listed.get("tasks") or () if task.get("status") in OPEN]
    truncated = bool(listed.get("truncated"))
    written, unchanged, unbound, waiting, failed = [], [], [], [], []
    for task in tasks:
        task_id = task.get("id")
        if not task_id:
            continue
        try:
            plan = plan_task(ctx, pins, task)
        except ToolError as error:
            failed.append({"task_id": task_id, "code": error.code, "message": error.message})
            continue
        if plan["kind"] == "unchanged":
            unchanged.append(_unchanged(task_id, plan))
        elif plan["kind"] == "unbound":
            unbound.append({"task_id": task_id, "errors": plan["errors"]})
        elif len(written) + len(failed) >= limit:
            waiting.append(task_id)
        else:
            try:
                written.append(_apply(ctx, task, plan))
            except ToolError as error:
                failed.append({"task_id": task_id, "code": error.code, "message": error.message})
    report = write_report(ctx, tasks, written, unchanged, unbound, truncated)
    out = _output("sweep", limit, written, unchanged, unbound, waiting, failed, truncated, report)
    if failed:
        raise ToolError("bind_incomplete",
                        "%d task(s) could not be bound; see detail.failed" % len(failed),
                        retryable=True, detail=out)
    return out


def write_report(ctx, tasks, written, unchanged, unbound, truncated):
    """Replace this workspace's adopter report; a failed write is reported, never raised."""
    noted = sum(1 for task in tasks if latest_note(task.get("comments")) is not None)
    report = {
        "workspace_root": ctx.workspace_root,
        "name": os.path.basename(ctx.workspace_root),
        "written_at": int(ctx.now()),
        "open_tasks": len(tasks),
        "noted": noted + sum(1 for item in written if item["action"] in ("bound", "updated")
                             and not _was_noted(tasks, item["task_id"])),
        "bound_written": len(written),
        "unchanged": len(unchanged),
        "unbound": len(unbound),
        "tasks_truncated": truncated,
    }
    directory = os.path.join(ctx.state, REPORT_DIRECTORY)
    key = hashlib.sha256(ctx.workspace_root.encode("utf-8")).hexdigest()[:16]
    path = os.path.join(directory, key + ".json")
    try:
        os.makedirs(directory, mode=0o700, exist_ok=True)
        staged = path + ".tmp-%d" % os.getpid()
        with open(staged, "w", encoding="utf-8") as handle:
            json.dump(report, handle, sort_keys=True)
        os.replace(staged, path)
    except OSError as error:
        return dict(report, written=False, message=str(error)[:300])
    return dict(report, written=True, message=None)


def _was_noted(tasks, task_id):
    task = next((item for item in tasks if item.get("id") == task_id), {})
    return latest_note(task.get("comments")) is not None


def _output(mode, limit, written, unchanged, unbound, waiting, failed, truncated, report):
    return {
        "mode": mode,
        "limit": limit,
        "written": written,
        "unchanged": unchanged,
        "unbound": unbound,
        "waiting": waiting,
        "failed": failed,
        "list_truncated": truncated,
        "report": report,
    }


def _unchanged(task_id, plan):
    return {"task_id": task_id, "digest": plan["digest"], "standards": plan["standards"],
            "errors": plan["errors"], "pilot": plan["pilot"]}


def _task_text(task):
    parts = [task.get("title") or "", task.get("description") or ""]
    parts.extend(str(item) for item in task.get("acceptance_criteria") or () if item is not None)
    return "\n".join(parts)


def _why(reasons):
    """Bracket tokens saying why a standard bound: matched tags, `glob`, or `citation` alone."""
    tokens, seen, glob = [], set(), False
    for reason in reasons:
        if reason.get("kind") == "tag":
            tag = str(reason.get("tag") or "")
            if tag and tag.lower() not in seen:
                seen.add(tag.lower())
                tokens.append(tag)
        elif reason.get("kind") == "glob":
            glob = True
    if glob:
        tokens.append("glob")
    return tokens or ["citation"]


def _sorted_rules(rules):
    return sorted(set(rules), key=lambda rule: int(rule[1:]))


def _selectors(ctx, context_files):
    """The task's selectors canon can take: in the workspace and without a comma."""
    kept = []
    for selector in context_files:
        try:
            kept.append(resolve_tool.check_path(ctx.workspace_root, selector))
        except ToolError:
            continue
    return [selector for selector in kept if "," not in selector]


def _errors(payload):
    return [
        {"code": error.get("code"), "standard": error.get("standard"),
         "rule": error.get("rule"), "pin": error.get("pin")}
        for error in payload.get("errors") or ()
        if error.get("standard") is not None
    ]


def plan_task(ctx, pins, task, review=None):
    """What binding one task would write: `kind` write, unchanged or unbound."""
    tags = [str(tag) for tag in task.get("tags") or () if "," not in str(tag)]
    context_files = [str(selector) for selector in task.get("context_files") or ()]
    existing = latest_note(task.get("comments") or ())
    payload = resolve_tool.resolve(ctx, tags, _selectors(ctx, context_files), _task_text(task))
    errors = _errors(payload)
    reasons, versions = {}, {}
    for standard in payload.get("standards") or ():
        reasons[standard["id"]] = standard.get("reasons") or []
        versions[standard["id"]] = standard.get("version")
    by_source = {}
    for citation in payload.get("citations") or ():
        if citation.get("source", "filer") == "filer" and not citation.get("retired"):
            by_source.setdefault(citation["standard"], {}).setdefault("filer", []).append(
                citation["rule"])
    pilot = read_pilot_note(task.get("pilot_notes"), reasons, pins)
    if existing is not None:
        carried = ("review",) if pilot is not None else ("pilot", "review")
        for source in carried:
            for std_id, rules in existing["citations_by_source"].get(source, {}).items():
                found = pins.standard(std_id)
                if found is None or (std_id not in reasons and source != "review"):
                    continue
                valid = [rule for rule in rules if int(rule[1:]) in found[1]]
                if valid:
                    by_source.setdefault(std_id, {}).setdefault(source, []).extend(valid)
                    versions.setdefault(std_id, found[0])
    if pilot is not None:
        for std_id, rules in pilot["picks"].items():
            by_source.setdefault(std_id, {}).setdefault("pilot", []).extend(rules)
    for std_id, rules in (review or {}).items():
        by_source.setdefault(std_id, {}).setdefault("review", []).extend(rules)
        versions.setdefault(std_id, pins.standard(std_id)[0])
    for std_id, sources in by_source.items():
        if "review" in sources and std_id not in reasons:
            reasons[std_id] = [{"kind": "citation", "rules": _sorted_rules(sources["review"])}]
    entries = []
    for std_id in sorted(reasons, key=lambda value: int(value[4:])):
        citations = {}
        for source in SOURCES:
            found = by_source.get(std_id, {}).get(source)
            if found:
                citations[source] = _sorted_rules(found)
        entries.append({"id": std_id, "version": versions.get(std_id), "why": _why(reasons[std_id]),
                        "citations": citations})
    digest = inputs_digest(tags, context_files, entries, errors,
                           pilot["operation_id"] if pilot is not None else None)
    return _decide(tags, existing, entries, errors, digest,
                   pilot["report"] if pilot is not None else None)


def _decide(tags, existing, entries, errors, digest, pilot_report):
    has_tag = any(tag.lower() == TAG for tag in tags)
    if not entries:
        if existing is None:
            return {"kind": "unbound", "errors": errors}
        if existing["digest"] == digest and not has_tag:
            return {"kind": "unchanged", "digest": digest, "standards": [], "errors": errors,
                    "pilot": pilot_report}
        return {
            "kind": "write", "action": "unbound", "digest": digest, "standards": [],
            "note": format_note([], digest, errors) if existing["digest"] != digest else None,
            "new_tags": [tag for tag in tags if tag.lower() != TAG] if has_tag else None,
            "tag_added": False, "tag_removed": has_tag, "errors": errors, "pilot": pilot_report,
        }
    labels = ["%s@%s" % (entry["id"], entry["version"] if entry["version"] is not None else "?")
              for entry in entries]
    if existing is not None and existing["digest"] == digest and has_tag:
        return {"kind": "unchanged", "digest": digest, "standards": labels, "errors": errors,
                "pilot": pilot_report}
    write_note = existing is None or existing["digest"] != digest
    return {
        "kind": "write",
        "action": "bound" if existing is None or not existing["entries"] else "updated",
        "digest": digest, "standards": labels,
        "note": format_note(entries, digest, errors) if write_note else None,
        "new_tags": list(tags) + [TAG] if not has_tag else None,
        "tag_added": not has_tag, "tag_removed": False, "errors": errors, "pilot": pilot_report,
    }


def _apply(ctx, task, plan):
    """Write only the comment and the tags."""
    payload = {"id": task["id"]}
    if plan["note"] is not None:
        payload["comment"] = plan["note"]
    if plan["new_tags"] is not None:
        payload["tags"] = plan["new_tags"]
    ctx.orbit.call("orbit.task.update", payload)
    return {
        "task_id": task["id"], "action": plan["action"], "digest": plan["digest"],
        "tag_added": plan["tag_added"], "tag_removed": plan["tag_removed"],
        "standards": plan["standards"], "note": plan["note"], "errors": plan["errors"],
        "pilot": plan["pilot"],
    }


def read_pilot_note(pilot_notes, bound, pins):
    """The pilot's `standards` note as validated picks, or None when the task carries none."""
    entry = None
    for item in pilot_notes if isinstance(pilot_notes, list) else ():
        if isinstance(item, dict) and item.get("label") == PILOT_LABEL:
            entry = item
            break
    if entry is None:
        return None
    operation_id, text = entry.get("operation_id"), entry.get("text")
    if not isinstance(operation_id, str) or not operation_id or not isinstance(text, str):
        return None
    picks, kept, dropped, seen = {}, [], [], set()
    for raw in text.splitlines():
        line = raw.strip()
        if not line:
            continue
        match = _PICK_LINE.match(line)
        reason = None
        if not match:
            reason = "not_parsed"
        else:
            std_id, rule = match.group(1), match.group(2)
            found = pins.standard(std_id) if std_id in bound else None
            if std_id not in bound:
                reason = "standard_not_bound"
            elif found is None or int(rule[1:]) not in found[1]:
                reason = "rule_not_defined"
            elif (std_id, rule) in seen:
                reason = "duplicate"
            elif len(kept) >= PILOT_MAX_RULES:
                reason = "too_many"
        if reason is not None:
            dropped.append({"line": line[:PILOT_LINE_ECHO], "reason": reason})
            continue
        seen.add((std_id, rule))
        kept.append("%s §%s" % (std_id, rule))
        picks.setdefault(std_id, []).append(rule)
    return {"operation_id": operation_id, "picks": picks,
            "report": {"operation_id": operation_id, "picks": kept, "dropped": dropped}}


def inputs_digest(tags, context_files, entries, errors, pilot_operation_id=None):
    """SHA-256 of what the note says and why; the `standards` tag itself is left out."""
    payload = {
        "tags": sorted({str(tag).lower() for tag in tags if str(tag).lower() != TAG}),
        "context_files": sorted({str(selector) for selector in context_files}),
        "bound": [
            {"id": entry["id"], "version": entry["version"], "why": list(entry["why"]),
             "citations": {source: list(entry["citations"][source])
                           for source in SOURCES if source in entry["citations"]}}
            for entry in entries
        ],
        "errors": sorted("%s:%s@%s:%s" % (error["code"], error["standard"], error["pin"],
                                          error["rule"]) for error in errors),
    }
    if pilot_operation_id is not None:
        payload["pilot_operation_id"] = pilot_operation_id
    raw = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return "sha256:" + hashlib.sha256(raw).hexdigest()


def format_note(entries, digest, errors=()):
    """The fixed-form note: `standards: STD-07@20 [ui] §R4 (pilot); ...`, `inputs:`, `errors:`."""
    if not entries:
        first = "standards: none"
    else:
        parts = []
        for entry in entries:
            version = entry["version"] if entry["version"] is not None else "?"
            head = "%s@%s [%s]" % (entry["id"], version, ", ".join(entry["why"]))
            groups = ["%s (%s)" % (" ".join("§" + rule for rule in entry["citations"][source]),
                                   source)
                      for source in SOURCES if entry["citations"].get(source)]
            parts.append(head + " " + " ".join(groups) if groups else head)
        first = "standards: " + "; ".join(parts)
    lines = [first, "inputs: " + digest]
    if errors:
        described = []
        for error in errors:
            if error["code"] == "rule_not_defined":
                pin = error["pin"] if error["pin"] is not None else "?"
                described.append("%s §%s (rule_not_defined in %s@%s)"
                                 % (error["standard"], error["rule"], error["standard"], pin))
            else:
                described.append("%s §%s (%s)" % (error["standard"], error["rule"], error["code"]))
        lines.append("errors: " + "; ".join(described))
    return "\n".join(lines)


def parse_note(text):
    """One standards-note comment parsed, or None when `text` is not one."""
    if not isinstance(text, str):
        return None
    lines = [line.strip() for line in text.strip().splitlines() if line.strip()]
    if not 2 <= len(lines) <= 3 or not lines[0].startswith("standards: "):
        return None
    digest = _INPUTS_LINE.match(lines[1])
    if not digest or (len(lines) == 3 and not lines[2].startswith("errors: ")):
        return None
    body = lines[0][len("standards: "):].strip()
    entries, by_source = [], {source: {} for source in SOURCES}
    if body != "none":
        for chunk in body.split("; "):
            match = _ENTRY.match(chunk.strip())
            if not match:
                return None
            std_id, version, why, tail = match.groups()
            citations, position, tail = {}, 0, tail.strip()
            for group in _SOURCE_GROUP.finditer(tail):
                if tail[position:group.start()].strip():
                    return None
                position = group.end()
                rules = _RULE_TOKEN.findall(group.group(1))
                citations.setdefault(group.group(2), []).extend(rules)
                by_source[group.group(2)].setdefault(std_id, []).extend(rules)
            if tail[position:].strip():
                return None
            entries.append({"id": std_id, "version": int(version) if version.isdigit() else None,
                            "why": [part.strip() for part in why.split(",") if part.strip()],
                            "citations": citations})
    return {"digest": digest.group(1), "entries": entries, "citations_by_source": by_source}


def latest_note(comments):
    """The newest standards note among a task's comments, parsed, or None."""
    for item in reversed(list(comments or ())):
        message = item.get("message", "") if isinstance(item, dict) else str(item or "")
        parsed = parse_note(message)
        if parsed is not None:
            return parsed
    return None
