"""canon.amend: one change to one standard in the calling workspace, the canon's checkout.

`canon amend <workspace>` writes every file the change touches in the working tree and commits
nothing. The change is canon's amend input, or the change drafted on an inbox item.
"""

import json

from ..errors import ToolError


def run(request, ctx):
    change, item = request.get("change"), request.get("item")
    if (change is None) == (item is None):
        raise ToolError("invalid_input", "give exactly one of change (an amend input) or item "
                                         "(an inbox item whose drafted change to write)")
    args = ["amend", ctx.workspace_root]
    if item is not None:
        payload, _ = ctx.canon.call(args + ["--item=" + item], cwd=ctx.workspace_root)
    else:
        payload, _ = ctx.canon.call(args + ["--input=-"], stdin=json.dumps(change),
                                    cwd=ctx.workspace_root)
    return payload
