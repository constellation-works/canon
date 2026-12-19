"""canon.status: the canon and every adopter, as `canon status` reads them from git objects.

The adapter adds each adopter whose canon.lock pins a commit not reachable from the canon's
locally stored origin-tracking refs (`unpublished`). This offline audit does not check tags or the
current remote.
"""


def run(request, ctx):
    args = ["status", ctx.canon_root(), "--rev=" + ctx.config["canon_ref"]]
    if ctx.config["clones"]:
        args.append("--clones=" + ctx.config["clones"])
    payload, warnings = ctx.canon.call(args, cwd=ctx.canon_root())
    return {"canon": payload, "warnings": warnings, "unpublished": unpublished(payload)}


def unpublished(payload):
    """Each read adopter whose pin is not reachable from local origin-tracking refs."""
    adopters = payload.get("adopters") if isinstance(payload, dict) else None
    return [{"name": adopter.get("name"), "commit": adopter.get("locked_commit")}
            for adopter in adopters or []
            if isinstance(adopter, dict) and adopter.get("published") is False]
