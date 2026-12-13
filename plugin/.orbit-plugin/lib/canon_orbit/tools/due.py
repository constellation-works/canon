"""canon.due: the workspace's certification totals and next batch."""


def run(request, ctx):
    args = ["due", "--dir=" + ctx.workspace_root]
    if request.get("standard"):
        args.append("--standard=" + ",".join(request["standard"]))
    for key in ("limit", "lines"):
        if key in request:
            args.append("--%s=%s" % (key, request[key]))
    for glob in request.get("skip", []):
        args.append("--skip=" + glob)
    payload, _ = ctx.canon.call(args, cwd=ctx.workspace_root)
    return payload
