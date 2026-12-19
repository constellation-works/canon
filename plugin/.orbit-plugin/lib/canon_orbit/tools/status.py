"""canon.status: the canon and every adopter, as `canon status` reads them from git objects.

The adapter adds `bind_reports`, the adopter reports a canon.bind sweep left in plugin state
before that tool was removed (an empty list when there are none; nothing writes new ones), and
lists each adopter whose canon.lock pins a commit not reachable from the canon's locally stored
origin-tracking refs (`unpublished`). This offline audit does not check tags or the current remote.
"""

import json
import os
import re

BIND_RUNNING_SECONDS = 15 * 60
REPORT_DIRECTORY = "adopters"
_REPORT_NAME = re.compile(r"^[0-9a-f]{16}\.json$")


def run(request, ctx):
    args = ["status", ctx.canon_root(), "--rev=" + ctx.config["canon_ref"]]
    if ctx.config["clones"]:
        args.append("--clones=" + ctx.config["clones"])
    payload, warnings = ctx.canon.call(args, cwd=ctx.canon_root())
    return {"canon": payload, "warnings": warnings, "bind_reports": bind_reports(ctx),
            "unpublished": unpublished(payload)}


def unpublished(payload):
    """Each read adopter whose pin is not reachable from local origin-tracking refs."""
    adopters = payload.get("adopters") if isinstance(payload, dict) else None
    return [{"name": adopter.get("name"), "commit": adopter.get("locked_commit")}
            for adopter in adopters or []
            if isinstance(adopter, dict) and adopter.get("published") is False]


def bind_reports(ctx):
    """Every adopter report on this host, newest state first, each with its age and state."""
    directory = os.path.join(ctx.state, REPORT_DIRECTORY)
    try:
        names = sorted(os.listdir(directory))
    except OSError:
        return []
    reports = []
    for name in names:
        if not _REPORT_NAME.match(name):
            continue
        try:
            with open(os.path.join(directory, name), encoding="utf-8") as handle:
                report = json.load(handle)
        except (OSError, ValueError):
            reports.append({"report": name, "state": "unreadable"})
            continue
        if not isinstance(report, dict):
            reports.append({"report": name, "state": "unreadable"})
            continue
        age = max(0, int(ctx.now() - float(report.get("written_at") or 0)))
        state = "running" if age < BIND_RUNNING_SECONDS else "stale"
        reports.append(dict(report, report=name, age_seconds=age, state=state))
    return reports
