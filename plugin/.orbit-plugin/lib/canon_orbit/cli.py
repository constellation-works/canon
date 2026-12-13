"""The ways in: Orbit's exec envelope on stdin, or `inbox-backend` when canon runs this plugin as
its inbox command. Stdout carries one JSON document and nothing else; diagnostics go to stderr."""

import json
import sys
import traceback

from . import inbox_backend, schema
from .context import Context, resolve_config, workspace_root
from .errors import ToolError
from .tools import amend, bind, certify, drift, due, gap, intake, misses, resolve, status, sync

TOOLS = {
    "status": status.run,
    "resolve": resolve.run,
    "due": due.run,
    "certify": certify.run,
    "amend": amend.run,
    "sync": sync.run,
    "drift": drift.run,
    "bind": bind.run,
    "misses": misses.run,
    "gap": gap.run,
    "intake": intake.run,
}


def call(verb, request, raw_config, context, make_context=Context):
    """Check the request against its schema, then run the tool. Raises ToolError."""
    handler = TOOLS.get(verb)
    if handler is None:
        raise ToolError("unknown_tool", "this plugin serves %s, not %r" % (sorted(TOOLS), verb))
    if not isinstance(request, dict):
        raise ToolError("invalid_input", "the tool input must be a JSON object")
    problems = schema.validate(schema.load(verb + ".request"), request)
    if problems:
        problems.sort(key=lambda problem: "unknown key" not in problem)
        raise ToolError("invalid_input", "invalid input: " + "; ".join(problems[:3]),
                        detail={"problems": problems[:20]})
    config = resolve_config(raw_config)
    return handler(request, make_context(config, workspace_root(context)))


def respond(verb, request, raw_config, context, make_context=Context):
    """One response envelope; an unexpected exception is a tool error, never a crash."""
    try:
        return {"ok": True, "output": call(verb, request, raw_config, context, make_context)}
    except ToolError as error:
        return error.envelope()
    except Exception as error:  # noqa: BLE001 - reported as a tool error
        traceback.print_exc(file=sys.stderr)
        return ToolError("internal_error", "%s: %s" % (type(error).__name__, error)).envelope()


def envelope_main():
    """Orbit's exec protocol: one request envelope in, one response envelope out, exit 0."""
    try:
        envelope = json.load(sys.stdin)
        verb = str(envelope["tool"]).rsplit(".", 1)[-1]
        request = envelope.get("input")
        request = {} if request is None else request
        context = envelope.get("context") or {}
        config = context.get("config")
    except (ValueError, KeyError, TypeError, AttributeError):
        response = ToolError("invalid_envelope",
                             "stdin is not an Orbit exec request envelope").envelope()
    else:
        response = respond(verb, request, config, context)
    json.dump(response, sys.stdout)
    sys.stdout.write("\n")
    return 0


def main(argv):
    if argv == ["inbox-backend"]:
        return inbox_backend.main()
    if argv:
        print("usage: canon-orbit [inbox-backend]  (Orbit runs it with no arguments)",
              file=sys.stderr)
        return 2
    return envelope_main()
