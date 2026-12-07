"""canon.sync: re-vendor the calling workspace at one canon commit, then run its check.

canon writes each file by staging a sibling and renaming it, and Orbit cannot grant a workspace's
root, so `canon sync` runs in a staging copy under plugin state: the workspace's `canon.toml`, its
instruction file and its vendored directory. The adapter then writes back only what changed: the
vendored directory (a write root) and the instruction file in place (a write-files grant, through
an in-workspace link when it is one). Nothing else in the workspace is written, and nothing is
written when canon refuses. A second call with no canon change writes nothing.

The vendored copy must exist already, at the default `docs/standards` with `AGENTS.md`: the first
vendoring of a repository is `canon sync` run by its owner.
"""

import os
import shutil
import tempfile

from ..errors import ToolError

VENDORED = "docs/standards"
INSTRUCTION = "AGENTS.md"
CHECK_LINES = 40


def run(request, ctx):
    canon_root = ctx.canon_root()
    to = request.get("canon_commit") or ctx.config["canon_ref"]
    root = ctx.workspace_root
    with ctx.lock("sync"):
        staging = _stage(ctx, root)
        try:
            declaration = os.path.join(staging, "canon.toml")
            with open(declaration, "rb") as handle:
                original_declaration = handle.read()
            payload, warnings = ctx.canon.call(
                ["sync", "--dir=" + staging, "--canon=" + canon_root, "--to=" + to],
                cwd=staging)
            if payload.get("path") != VENDORED or payload.get("instruction_file") != INSTRUCTION:
                raise ToolError(
                    "layout_not_granted",
                    "this workspace vendors into %s with %s; the plugin may write only %s and %s"
                    % (payload.get("path"), payload.get("instruction_file"), VENDORED,
                       INSTRUCTION),
                )
            with open(declaration, "rb") as handle:
                if handle.read() != original_declaration:
                    raise ToolError(
                        "declaration_not_granted",
                        "sync needs to update canon.toml; run `canon sync` as the workspace owner",
                    )
            changed, removed = write_back(staging, root)
        finally:
            shutil.rmtree(os.path.dirname(staging), ignore_errors=True)
    check = _check(ctx, root, canon_root, payload.get("commit") or to)
    return {
        "sync": dict(payload, root="."),
        "warnings": warnings,
        "changed": changed,
        "removed": removed,
        "check": check,
    }


def _stage(ctx, root):
    vendored = os.path.join(root, VENDORED)
    if os.path.islink(vendored) or not os.path.isdir(vendored):
        raise ToolError(
            "not_synced",
            "%s has no vendored copy at %s; vendor it once with `canon sync`, then this tool "
            "keeps it current" % (root, VENDORED),
        )
    config = os.path.join(root, "canon.toml")
    if os.path.islink(config) or not os.path.isfile(config):
        raise ToolError("adopt_not_declared", "%s has no canon.toml regular file" % root)
    instruction = instruction_target(root)
    parent = os.path.join(ctx.state, "sync")
    os.makedirs(parent, mode=0o700, exist_ok=True)
    staging = os.path.join(tempfile.mkdtemp(prefix="stage-", dir=parent), "repo")
    os.makedirs(os.path.join(staging, "docs"))
    shutil.copyfile(config, os.path.join(staging, "canon.toml"))
    shutil.copyfile(instruction, os.path.join(staging, INSTRUCTION))
    shutil.copytree(vendored, os.path.join(staging, VENDORED), symlinks=True)
    return staging


def instruction_target(root):
    """The file the managed block lives in: AGENTS.md, or the in-workspace file it links to."""
    path = os.path.join(root, INSTRUCTION)
    if not os.path.lexists(path):
        raise ToolError("instruction_file_missing", "%s has no %s" % (root, INSTRUCTION))
    target = os.path.realpath(path)
    git = os.path.join(root, ".git")
    if not target.startswith(root + os.sep) or target.startswith(git + os.sep):
        raise ToolError("path_outside_workspace",
                        "%s links outside the workspace or into .git" % INSTRUCTION)
    if not os.path.isfile(target):
        raise ToolError("instruction_file_missing", "%s is not a regular file" % INSTRUCTION)
    return target


def write_back(staging, root):
    """Make the workspace's vendored directory and instruction file equal the staging copy's.

    Returns the changed and removed paths, relative to the workspace.
    """
    changed, removed = [], []
    source_dir, target_dir = os.path.join(staging, VENDORED), os.path.join(root, VENDORED)
    wanted = _files(source_dir)
    present = _files(target_dir)
    for relative in sorted(wanted):
        source, target = os.path.join(source_dir, relative), os.path.join(target_dir, relative)
        if relative in present and _same(source, target):
            continue
        _replace(source, target, target_dir)
        changed.append(VENDORED + "/" + relative)
    for relative in sorted(set(present) - set(wanted), reverse=True):
        path = os.path.join(target_dir, relative)
        if os.path.isfile(path):
            os.remove(path)
        removed.append(VENDORED + "/" + relative)
    _prune(target_dir)
    source = os.path.join(staging, INSTRUCTION)
    target = instruction_target(root)
    if not _same(source, target):
        with open(source, "rb") as handle:
            data = handle.read()
        with open(target, "r+b") as handle:
            handle.write(data)
            handle.truncate()
            handle.flush()
            os.fsync(handle.fileno())
        changed.append(os.path.relpath(target, root).replace(os.sep, "/"))
    return changed, removed


def _files(top):
    found = {}
    for directory, dirs, names in os.walk(top):
        for name in dirs + names:
            path = os.path.join(directory, name)
            if os.path.islink(path):
                raise ToolError("vendored_link", "%s is a link; a vendored copy holds none" % path)
        for name in names:
            path = os.path.join(directory, name)
            found[os.path.relpath(path, top).replace(os.sep, "/")] = path
    return found


def _same(left, right):
    if not os.path.isfile(right) or os.path.islink(right):
        return False
    if (os.stat(left).st_mode & 0o777) != (os.stat(right).st_mode & 0o777):
        return False
    with open(left, "rb") as one, open(right, "rb") as two:
        return one.read() == two.read()


def _replace(source, target, top):
    """Stage beside the target, inside the vendored directory, then rename over it."""
    parent = os.path.dirname(target)
    if os.path.isdir(target) and not os.path.islink(target):
        shutil.rmtree(target)
    _make_dirs(parent, top)
    fd, staged = tempfile.mkstemp(prefix=".canon-orbit-", dir=parent)
    try:
        with os.fdopen(fd, "wb") as handle, open(source, "rb") as data:
            shutil.copyfileobj(data, handle)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(staged, os.stat(source).st_mode & 0o777)
        os.replace(staged, target)
    except BaseException:
        if os.path.lexists(staged):
            os.remove(staged)
        raise


def _make_dirs(parent, top):
    """Create `parent` under `top`, replacing a file that stands where a directory goes."""
    relative = os.path.relpath(parent, top)
    current = top
    for part in [] if relative == os.curdir else relative.split(os.sep):
        current = os.path.join(current, part)
        if os.path.isfile(current):
            os.remove(current)
        if not os.path.isdir(current):
            os.mkdir(current)


def _prune(top):
    for directory, _, _ in sorted(os.walk(top), key=lambda item: -len(item[0])):
        if directory != top and not os.listdir(directory):
            os.rmdir(directory)


def _check(ctx, root, canon_root, commit):
    """Run the vendored check.sh through `canon check`; its findings are reported, not raised."""
    try:
        payload, _, error = ctx.canon.call(
            ["check", "--dir=" + root, "--canon=" + canon_root, "--to=" + commit],
            cwd=root, keep_payload=True)
    except ToolError as refused:
        return {"ok": False, "exit": None, "code": refused.code, "lines": [refused.message],
                "standards": []}
    lines = payload.get("lines") or []
    return {
        "ok": error is None and payload.get("exit") == 0,
        "exit": payload.get("exit"),
        "code": error.code if error is not None else None,
        "lines": lines[-CHECK_LINES:],
        "standards": payload.get("standards") or [],
    }
