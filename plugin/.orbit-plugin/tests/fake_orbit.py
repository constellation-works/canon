#!/usr/bin/env python3
"""A stand-in for `orbit tool run <tool> --input-file <file> --format json` in the adapter tests.

It keeps its tasks, frictions and artifacts in `db.json` beside itself, so the inbox backend
(whose environment canon narrows to the listed names) reaches the same store through ORBIT_BIN.
Every call is appended to `calls.jsonl` there. It answers only what the adapter calls.

Like Orbit, it answers only a process that still holds what the host handed the backend: the
callback session on descriptor 3 and the host route, a datagram socket, on descriptor 4.
`db["host_route"]` false stands for an Orbit before 0.62.0, which hands over no route; the fake
then refuses a call that carries anything on descriptor 4, since only the adapter can have put it
there.

`db["lose_friction_replies"]`, a count, makes that many friction adds store their friction and
then fail with no answer, as a call whose reply is lost after Orbit wrote does.

`db["artifact_preamble"]`, when set, is written to stderr ahead of a missing artifact's refusal,
the way Orbit prints a tracing line before the error object. `db["artifact_message"]` replaces
that refusal's message; unset, the message is the broker's missing-artifact text. False prints
no error object, so the preamble is all the call says. `db["artifact_indent"]`, when set, is
passed as `indent` to `json.dumps` for that refusal object.
"""

import json
import os
import socket
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DB = os.path.join(HERE, "db.json")
TERMINAL = ("done", "archived", "rejected")
FRICTION_TITLE_LIMIT = 120
SESSION_FD, ROUTE_FD = 3, 4
SESSION = b"callback session\n"


def load():
    with open(DB, encoding="utf-8") as handle:
        return json.load(handle)


def save(db):
    with open(DB + ".tmp", "w", encoding="utf-8") as handle:
        json.dump(db, handle, indent=1)
    os.replace(DB + ".tmp", DB)


def fail(message):
    print("error: " + message, file=sys.stderr)
    sys.exit(1)


def is_open(fd):
    try:
        os.fstat(fd)
    except OSError:
        return False
    return True


def is_datagram_socket(fd):
    try:
        with socket.socket(fileno=os.dup(fd)) as held:
            return held.type == socket.SOCK_DGRAM
    except OSError:
        return False


def check_descriptors(tool, route_open, host_route):
    """Refuse a caller that lost a descriptor the host handed the backend."""
    try:
        session = os.pread(SESSION_FD, len(SESSION) + 1, 0)
    except OSError:
        session = b""
    if session != SESSION:
        fail("policy denied: '%s' needs the callback session on descriptor %d"
             % (tool, SESSION_FD))
    if host_route and not is_datagram_socket(ROUTE_FD):
        fail("policy denied: '%s' runs only on the host that started this plugin backend, and "
             "this process holds no route to it (descriptor %d is closed or is not the host "
             "route)" % (tool, ROUTE_FD))
    if not host_route and route_open:
        fail("descriptor %d reached orbit although the host handed over no route" % ROUTE_FD)


def pick(task, fields):
    out = {key: task.get(key) for key in fields} if fields else dict(task)
    if "terminal" in (fields or ()):
        out["terminal"] = task.get("status") in TERMINAL
    return out


def task_list(db, request):
    tasks = [task for task in db["tasks"]
             if (not request.get("status") or task["status"] in request["status"])
             and all(tag in task.get("tags", []) for tag in request.get("tag") or ())]
    limit = request.get("limit") or 50
    return {"tasks": [pick(task, request.get("fields")) for task in tasks[:limit]],
            "total": len(tasks), "truncated": len(tasks) > limit}


def find(db, task_id):
    for task in db["tasks"]:
        if task["id"] == task_id:
            return task
    fail("not_found: task %s" % task_id)


def task_add(db, request):
    for tool in request.get("required_tools") or ():
        if tool in db.get("agent_refused", ()):
            fail("invalid input: required_tools cannot require '%s': its mutating plugin tool "
                 "requires operator or runner capability and cannot be called by "
                 "agent_implement (invalid_input)" % tool)
    task = dict(request, id="T-%d" % (len(db["tasks"]) + 1), status="backlog", comments=[])
    # Orbit stores tags in lower case.
    task["tags"] = [tag.lower() for tag in task.get("tags") or ()]
    db["tasks"].append(task)
    return {"id": task["id"], "title": task["title"], "status": task["status"]}


def task_update(db, request):
    task = find(db, request["id"])
    for key in ("title", "description", "tags"):
        if key in request:
            task[key] = request[key]
    if "hold" in request:
        # Orbit keeps one hold per task; `{}` releases it.
        task["hold"] = request["hold"] or None
    if request.get("comment"):
        task.setdefault("comments", []).append({"by": "canon", "message": request["comment"]})
    return {"id": task["id"], "title": task["title"], "status": task["status"]}


def friction(db, request):
    # Orbit refuses an over-long friction title on add and update, and stores nothing.
    title = request.get("title") or ""
    if len(title) > FRICTION_TITLE_LIMIT:
        fail("invalid input: friction `title` must be at most %d characters, got %d"
             % (FRICTION_TITLE_LIMIT, len(title)))
    if request["action"] == "add":
        number = len(db["frictions"]) + 1
        record = {"id": "fr-%d" % number, "canonical_id": "FR-%04d" % number,
                  "title": request["title"], "body": request["body"],
                  "tags": request.get("tags", []), "status": "open"}
        db["frictions"].append(record)
        return dict(record)
    if request["action"] == "update":
        for record in db["frictions"]:
            if request["id"] in (record["id"], record["canonical_id"]):
                for key in ("title", "body", "status"):
                    if key in request:
                        record[key] = request[key]
                return dict(record)
        fail("not_found: friction %s" % request["id"])
    fail("unknown friction action %r" % request["action"])


def search(db, request):
    if request.get("kind") != "friction":
        fail("the fake searches frictions only")
    # Orbit's flat hit: the whole body rides in `snippet`; there is no nested record.
    found = [{"kind": "friction", "source": "lexical", "id": record["id"],
              "canonical_id": record["canonical_id"], "title": record["title"],
              "status": record["status"], "snippet": record["body"], "workspace": None}
             for record in db["frictions"] if request.get("query", "") in record["body"]]
    return {"results": found[:request.get("limit") or 20]}


def artifact(db, request):
    if request.get("action") != "get":
        fail("the fake serves artifact get only")
    content = db["artifacts"].get("%s/%s" % (request["id"], request["path"]))
    if content is None:
        preamble = db.get("artifact_preamble") or ""
        if preamble:
            sys.stderr.write(preamble)
        message = db.get("artifact_message")
        if message is False:
            sys.exit(1)
        if not isinstance(message, str):
            message = "task artifact not found: %s/%s; absent" % (request["id"], request["path"])
        print(json.dumps({"code": "plugin_broker_call_failed", "message": message,
                          "retryable": False}, indent=db.get("artifact_indent")), file=sys.stderr)
        sys.exit(1)
    return {"content": content}


TOOLS = {
    "orbit.task.list": task_list,
    "orbit.task.show": lambda db, request: pick(find(db, request["id"]), request.get("fields")),
    "orbit.task.add": task_add,
    "orbit.task.update": task_update,
    "orbit.friction": friction,
    "orbit.search": search,
    "orbit.task.artifact": artifact,
}


def main(argv):
    # Read before this process opens a file of its own, which could take the number.
    route_open = is_open(ROUTE_FD)
    if argv[:2] != ["tool", "run"] or "--input-file" not in argv:
        fail("unexpected arguments %r" % argv)
    tool = argv[2]
    with open(argv[argv.index("--input-file") + 1], encoding="utf-8") as handle:
        request = json.load(handle)
    with open(os.path.join(HERE, "calls.jsonl"), "a", encoding="utf-8") as log:
        log.write(json.dumps({
            "tool": tool,
            "input": request,
            "orbit_root": os.environ.get("ORBIT_ROOT"),
        }) + "\n")
    if tool not in TOOLS:
        fail("tool %s is not granted" % tool)
    db = load()
    check_descriptors(tool, route_open, db.get("host_route", True))
    result = TOOLS[tool](db, request)
    lost = tool == "orbit.friction" and request.get("action") == "add" \
        and db.get("lose_friction_replies", 0) > 0
    if lost:
        db["lose_friction_replies"] -= 1
    save(db)
    if lost:
        fail("the reply to friction add was lost after the friction was stored")
    json.dump(result, sys.stdout)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
