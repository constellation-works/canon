"""canon.certify: record a reader's claim in the workspace's ledger."""

from .resolve import check_path


def run(request, ctx):
    paths = [check_path(ctx.workspace_root, path) for path in request["paths"]]
    args = ["certify", "--dir=" + ctx.workspace_root, "--standard=" + request["standard"],
            "--by=" + request["by"]]
    if request.get("open"):
        args.append("--open=" + ",".join(request["open"]))
    args.extend(["--"] + paths)
    payload, _ = ctx.canon.call(args, cwd=ctx.workspace_root)
    return payload
