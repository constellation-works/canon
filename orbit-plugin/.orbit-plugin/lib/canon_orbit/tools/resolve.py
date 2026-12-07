"""canon.resolve: which of the calling workspace's adopted standards bind a change.

Read-only and offline: `canon resolve --dir <workspace>` over the declaration and the vendored
copy in the workspace. The adapter adds the scope check: every path is the workspace's, so an
absolute path outside it or a `..` segment is refused before canon runs.
"""

import os
import posixpath

from ..errors import ToolError

SELECTOR_KINDS = ("file:", "dir:", "symbol:")
TEXT_LIMIT = 100000


def run(request, ctx):
    return resolve(ctx, request.get("tags"), request.get("paths"), request.get("text"),
                   standard=request.get("standard"), as_of=request.get("as_of"))


def resolve(ctx, tags=None, paths=None, text=None, standard=None, as_of=None):
    """canon's resolve payload for the calling workspace."""
    args = ["resolve", "--dir=" + ctx.workspace_root]
    paths = [check_path(ctx.workspace_root, path) for path in paths or ()]
    if tags:
        args.append("--tags=" + ",".join(_listed("tag", tag) for tag in tags))
    if paths:
        args.append("--paths=" + ",".join(_listed("path", path) for path in paths))
    if text:
        args.append("--text=" + text[:TEXT_LIMIT])
    if standard:
        args.append("--standard=" + standard)
    if as_of:
        args.append("--as-of=" + as_of)
    payload, _ = ctx.canon.call(args, cwd=ctx.workspace_root)
    return payload


def check_path(root, selector):
    """A path selector the workspace owns, refused with `path_outside_workspace` otherwise.

    An absolute path beneath the workspace is made relative, as canon reads it.
    """
    kind = next((prefix for prefix in SELECTOR_KINDS if selector.startswith(prefix)), "")
    path = selector[len(kind):]
    if kind == "symbol:":
        path = path.split("#", 1)[0]
    if os.path.isabs(path):
        relative = os.path.relpath(os.path.normpath(path), root)
        if relative == os.pardir or relative.startswith(os.pardir + os.sep):
            raise _outside(selector)
        rest = selector[len(kind) + len(path):]
        return kind + relative.replace(os.sep, "/") + rest
    if os.pardir in posixpath.normpath(path).split("/") or os.pardir in path.split("/"):
        raise _outside(selector)
    return selector


def _outside(selector):
    return ToolError(
        "path_outside_workspace",
        "%r is not a path in the calling workspace; give a path from its root" % selector,
    )


def _listed(kind, value):
    if "," in value:
        raise ToolError("invalid_input", "a %s cannot hold a comma: %r" % (kind, value))
    return value
