"""canon.sync: re-vendor the calling workspace at one canon commit, then run its check.

canon writes each file by staging a sibling and renaming it, and Orbit cannot grant a workspace's
root, so `canon sync` runs in a staging copy under plugin state: the workspace's `canon.toml`, its
instruction file and its vendored directory. When `canon.toml` may declare a profile, the copy
also holds an empty file for each other file name in the workspace, because canon detects profile
keys from names; no contents are read. The adapter then writes back only what changed: the
vendored directory (a write root) and the instruction file in place (a write-files grant, through
an in-workspace link when it is one; `instruction.py` makes that write safe to cut off). Nothing
else in the workspace is written, and nothing is written when canon refuses. A second call with no
canon change writes nothing.

The vendored copy must exist already, at the default `docs/standards` with `AGENTS.md`: the first
vendoring of a repository is `canon sync` run by its owner.

A preflight (`preflight: true`) runs the same staged `canon sync`: the same program, data
directory, environment and publication check, as the account Orbit runs this plugin as. It writes
nothing to the workspace and runs no check. It answers `ready` with the exact commit read and the
files a sync would change, or a hold: the refusal's code, a reason with any credential removed,
and the owner's route. A caller admits source work only on a ready preflight; the adapter never
fetches, clones or passes credentials.

The backend has no network. With `canon_mirrors` set, `canon sync` confirms the commit in the
mirror that `canon fetch` last filled on this host, outside any task, and refuses one the mirror
does not show. Without it, canon asks the declared source, which only a local one can answer here.
"""

import datetime
import errno
import os
import re
import shutil
import stat
import tempfile
import unicodedata

from .. import durable, instruction
from ..errors import ToolError, inside, io_error, io_failed, redact

VENDORED = "docs/standards"
INSTRUCTION = "AGENTS.md"
CHECK_LINES = 40
# Seconds a preflight's `canon sync` may take, the publication check included. It
# stays well inside the backend's 120 s call budget, beside canon.drift's `canon status` call.
PREFLIGHT_TIMEOUT = 60
REASON_WIDTH = 300
FULL_COMMIT = re.compile(r"^([0-9a-f]{40}|[0-9a-f]{64})$")
NEVER = (" Never hand credentials, a token, a local canon clone or wider filesystem access to "
         "agent work, and never edit %s by hand." % VENDORED)
NATIVE = ("Owner: run `canon sync --to %(commit)s` natively, with your own credentials, in a "
          "checkout of this workspace and deliver that diff; canon.sync cannot write it.")
# The owner's route for each refusal a preflight can meet; every other code gets DEFAULT_ROUTE.
FETCH = ("Owner, on this host and outside any task: run `canon fetch` in a checkout that adopts "
         "this canon, as the account whose data directory [plugins.canon] canon_mirrors names, "
         "then run canon.drift again.")
ROUTES = {
    "canon_not_fetched": FETCH,
    "canon_commit_not_fetched": "Land %(commit)s on a branch or tag of the canon first. " + FETCH,
    "canon_source_unreadable": (
        "The plugin has no network. Owner, on this host and outside any task: run `canon fetch` "
        "as the account Orbit runs this plugin as and set [plugins.canon] canon_mirrors to "
        "the canons directory it fills, as the plugin's README says, or re-pin natively with "
        "`canon fetch`, then `canon sync --to %(commit)s`, and deliver that diff. "
        "Then run canon.drift again."),
    "program_timeout": (
        "The canon's declared source did not answer within %(seconds)d s. Owner: check this "
        "host's network path and git access to it, then run canon.drift again."),
    "canon_commit_unpublished": (
        "Land %(commit)s on a branch or tag of the canon's declared source, or point "
        "[plugins.canon] canon_ref at a published one, then run canon.drift again."),
    "shallow_clone": (
        "Owner: run `git -C %(canon_root)s fetch --unshallow` with your own credentials, then "
        "run canon.drift again."),
    "rev_unknown": (
        "Owner: run `git -C %(canon_root)s fetch origin` with your own credentials so the canon "
        "checkout holds %(commit)s, then run canon.drift again."),
    "canon_unavailable": (
        "Owner: install canon on the backend's PATH and run `orbit plugin enable canon` again."),
    "declaration_not_granted": NATIVE,
    "layout_not_granted": NATIVE,
    "not_synced": NATIVE,
    "adopt_not_declared": NATIVE,
    "instruction_file_missing": NATIVE,
}
DEFAULT_ROUTE = ("Owner: clear the cause above on this host, outside any task, then run "
                 "canon.drift again.")
IO_SPACE = ("Owner, on this host and outside any task: free disk space or quota on the "
            "filesystem holding the path named in the reason, then run canon.drift again.")
IO_PERMISSION = ("Owner, on this host and outside any task: check ownership and permissions on "
                 "the path named in the reason for the account Orbit runs this plugin as, then "
                 "run canon.drift again.")
IO_READ_ONLY = ("Owner, on this host and outside any task: make the filesystem holding the path "
                "named in the reason writable, then run canon.drift again.")
ROUTES["io_failed"] = (
    "Owner, on this host and outside any task: inspect the path and filesystem error named in "
    "the reason, clear its cause, then run canon.drift again.")
IO_ROUTES = {
    errno.ENOSPC: IO_SPACE,
    errno.EDQUOT: IO_SPACE,
    errno.EACCES: IO_PERMISSION,
    errno.EPERM: IO_PERMISSION,
    errno.EROFS: IO_READ_ONLY,
}
# What a real sync's write-back error adds. Each file is compared again by the next sync, so it
# finishes the job. An instruction file whose write was cut off is finished from its saved texts.
PARTLY_CHANGED = (". The workspace may be partly changed. Clear the cause, then run canon.sync "
                  "again to finish it.")
CUT_OFF = (". The write of this file was cut off. Its old and new text are saved as `before` and "
           "`after` in %s. Clear the cause, then run canon.sync again before you edit the file: "
           "it finishes the write.")
UNFINISHED = "instruction_write_unfinished"
ROUTES[UNFINISHED] = (
    "Owner: run canon.sync once in this workspace. It finishes the interrupted write, or refuses "
    "and names the saved texts to compare. Then run canon.drift again.")
# A shallow clone when `canon_mirrors` is set: the commit is confirmed in the mirror there, never
# from canon_root's refs, so a shallow clone that refuses is that mirror. `canon fetch` clones
# whole, so the source is usually the shallow one, and a fresh fetch helps once it is complete.
SHALLOW_MIRROR = (
    "Owner, on this host and outside any task: the mirror of the canon's source in %(mirrors)s "
    "is a shallow clone that cannot show the commit. If the source is itself shallow, complete it "
    "there first with `git fetch --unshallow`. Then remove that mirror's directory, the one the "
    "reason names, and run `canon fetch` as the account whose data directory [plugins.canon] "
    "canon_mirrors names. Then run canon.drift again.")

def run(request, ctx):
    canon_root = ctx.canon_root()
    to = request.get("canon_commit") or ctx.config["canon_ref"]
    root = ctx.workspace_root
    if request.get("preflight"):
        return {"preflight": preflight(ctx, canon_root, to)}
    with ctx.lock("sync"):
        finished = settle(ctx)
        try:
            payload, warnings, changed, removed = staged_sync(
                ctx, root, canon_root, to, apply=True)
        except ToolError as refused:
            if finished:
                refused.message = refused.message.rstrip(".") + ". Also, " + finished
            raise
        if finished:
            warnings = [finished, *warnings]
    check = _check(ctx, root, canon_root, payload.get("commit") or to)
    return {
        "sync": dict(payload, root="."),
        "warnings": warnings,
        "changed": changed,
        "removed": removed,
        "check": check,
    }


def staged_sync(ctx, root, canon_root, to, apply, timeout=None):
    """`canon sync` in a staging copy; with `apply`, write what changed back to the workspace.

    Returns `(payload, warnings, changed, removed)`; without `apply`, `changed` and `removed` are
    what a sync would write. A refusal raises before anything is written.
    """
    staging = _stage(ctx, root)
    try:
        declaration = os.path.join(staging, "canon.toml")
        with open(declaration, "rb") as handle:
            original_declaration = handle.read()
        try:
            args = ["sync", "--dir=" + staging, "--canon=" + canon_root, "--to=" + to]
            if ctx.config["canon_mirrors"]:
                args.append("--mirrors=" + ctx.config["canon_mirrors"])
            payload, warnings = ctx.canon.call(args, cwd=staging, timeout=timeout)
        except ToolError as refused:
            # canon names the directory it ran in; the caller knows the workspace.
            refused.message = refused.message.replace(staging, root)
            raise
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
        changed, removed = write_back(
            staging, root, instruction.folder(ctx.state, root), apply=apply)
        warnings = [warning.replace(staging, root) for warning in warnings]
    finally:
        _remove_staging(os.path.dirname(staging))
    return payload, warnings, changed, removed


def preflight(ctx, canon_root, to):
    """Whether this adapter's own sync confirms `to` as published by the canon's source.

    The answer is a record, never a refusal, except a held lock (retry): `ready` with the exact
    commit, the declared source, when its mirror was last fetched and the files a sync would
    change, or a `hold` with an owner's route. Nothing is written to the workspace.
    """
    checked_at = _utc(ctx.now())
    record = {"ready": False, "requested": to, "commit": None, "url": None,
              "fetched": None,
              "checked_at": checked_at, "standards": [], "changed": [], "removed": [],
              "hold": None}
    try:
        with ctx.lock("sync"):
            settle(ctx, apply=False)
            payload, _, changed, removed = staged_sync(
                ctx, ctx.workspace_root, canon_root, to, apply=False, timeout=PREFLIGHT_TIMEOUT)
    except ToolError as refused:
        if refused.code == "sync_locked":
            raise
        record["hold"] = hold(refused.code, refused.message, refused.retryable, to, canon_root,
                              ctx.config["canon_mirrors"], refused.detail)
        return record
    commit = payload.get("commit")
    if not isinstance(commit, str) or not FULL_COMMIT.match(commit) or (
            FULL_COMMIT.match(to) and commit != to):
        record["hold"] = hold(
            "commit_mismatch",
            "canon sync read %r for the requested %s; a preflight proves only the exact commit"
            % (commit, to), False, to, canon_root)
        return record
    record.update({
        "ready": True,
        "commit": commit,
        "url": redact(str(payload.get("url") or "")) or None,
        "fetched": payload.get("fetched"),
        "standards": [{"id": item.get("id"), "version": item.get("version"),
                       "from": item.get("from")} for item in payload.get("standards") or ()],
        "changed": changed,
        "removed": removed,
    })
    return record


def hold(code, message, retryable, to, canon_root, mirrors="", detail=None):
    """A hold's fields: the code, a one-line reason with credentials removed, the owner's route.

    `mirrors` is the configured `canon_mirrors`, or empty. `detail` carries structured error
    metadata (such as an `io_failed` errno) so routing never parses message text.
    """
    route = owner_route(code, mirrors, detail) % {
        "commit": to, "canon_root": canon_root, "seconds": PREFLIGHT_TIMEOUT, "mirrors": mirrors}
    # Redact first, while line structure still marks an Authorization continuation, then put
    # the reason on one line of at most REASON_WIDTH characters, as the README promises.
    # `splitlines` removes line separators without normalizing horizontal whitespace inside a
    # diagnostic. A mirror path is an owner recovery target, so consecutive spaces are significant.
    reason = " ".join(redact(message).splitlines())[:REASON_WIDTH]
    return {"code": code, "reason": reason, "route": route + NEVER,
            "retryable": bool(retryable)}


def owner_route(code, mirrors, detail=None):
    """The owner's route for a refusal `code`, given the configured `canon_mirrors`.

    With `canon_mirrors` set, each `canon sync` passes `--mirrors`, so the commit is confirmed in
    that mirror, not from the refs of `canon_root`: a shallow clone is then the mirror. For
    `io_failed`, a structured integer `errno` in `detail` selects the route.
    """
    if code == "shallow_clone" and mirrors:
        return SHALLOW_MIRROR
    if code == "io_failed" and isinstance(detail, dict):
        err_no = detail.get("errno")
        if isinstance(err_no, int) and not isinstance(err_no, bool):
            route = IO_ROUTES.get(err_no)
            if route is not None:
                return route
    return ROUTES.get(code, DEFAULT_ROUTE)


def _utc(seconds):
    moment = datetime.datetime.fromtimestamp(seconds, datetime.timezone.utc)
    return moment.replace(microsecond=0).isoformat().replace("+00:00", "Z")


def _stage(ctx, root):
    vendored = os.path.join(root, VENDORED)
    if os.path.islink(vendored) or not os.path.isdir(vendored):
        raise ToolError(
            "not_synced",
            "%s has no vendored copy at %s; vendor it once with `canon sync`, then this tool "
            "keeps it current" % (root, VENDORED),
        )
    if os.path.realpath(vendored) != os.path.join(os.path.realpath(root), VENDORED):
        raise ToolError("path_outside_workspace", "%s is reached through a link" % VENDORED)
    config = os.path.join(root, "canon.toml")
    if os.path.islink(config) or not os.path.isfile(config):
        raise ToolError("adopt_not_declared", "%s has no canon.toml regular file" % root)
    instruction = instruction_target(root)
    try:
        with open(config, "rb") as handle:
            names = file_names(root) if b"profile" in handle.read() else []
    except OSError as error:
        raise io_error("read canon.toml", config, error) from error
    parent = os.path.join(ctx.state, "sync")
    try:
        os.makedirs(parent, mode=0o700, exist_ok=True)
        holder = tempfile.mkdtemp(prefix="stage-", dir=parent)
    except OSError as error:
        # mkdtemp's error names the directory it could not make, so the owner gets its parent.
        raise io_error("create staging directory", parent, error, holder=parent) from error
    action = "create staging directory"
    try:
        staging = os.path.join(holder, "repo")
        action = "create staging docs directory"
        os.makedirs(os.path.join(staging, "docs"))
        action = "copy canon.toml into staging"
        shutil.copyfile(config, os.path.join(staging, "canon.toml"))
        action = "copy %s into staging" % INSTRUCTION
        shutil.copyfile(instruction, os.path.join(staging, INSTRUCTION))
        action = "copy %s into staging" % VENDORED
        shutil.copytree(vendored, os.path.join(staging, VENDORED), symlinks=True)
        for name in names:
            path = os.path.join(staging, name)
            # The vendored directory is written back, so it holds only what was copied.
            if not name.startswith(VENDORED + os.sep) and not os.path.lexists(path):
                action = "create profile placeholder %s" % name
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "xb"):
                    pass
    except shutil.Error as error:
        _remove_staging(holder)
        raise _copytree_error(action, parent, error, holder=holder) from error
    except OSError as error:
        _remove_staging(holder)
        raise io_error(action, parent, error, holder=holder) from error
    except BaseException:
        # Nothing has been handed to staged_sync's try yet, so a failure here removes the
        # partly filled copy itself; non-I/O exceptions are raised again unchanged.
        _remove_staging(holder)
        raise
    return staging


def _remove_staging(holder):
    """Remove one attempt's private staging directory, restoring owner permissions on it first.

    Copied vendored directories keep their original modes, so a read-only directory such as
    `0o555` must gain owner `rwx` before `rmtree` can unlink its contents. Only real directories
    under `holder` are adjusted; symlinks are never followed.
    """
    root = _open_dir_writable(None, holder)
    if root is None:
        return
    try:
        stack = [(root, iter(os.listdir(root)))]
    except OSError:
        os.close(root)
        shutil.rmtree(holder, ignore_errors=True)
        return
    try:
        while stack:
            current, names = stack[-1]
            try:
                name = next(names)
            except StopIteration:
                stack.pop()
                os.close(current)
                continue
            child = _open_dir_writable(current, name)
            if child is None:
                continue
            try:
                stack.append((child, iter(os.listdir(child))))
            except OSError:
                os.close(child)
    finally:
        while stack:
            os.close(stack.pop()[0])
    shutil.rmtree(holder, ignore_errors=True)


def _open_dir_writable(parent_fd, name):
    """Open real directory `name` (relative to `parent_fd` when given) with owner `rwx`.

    Returns the open directory descriptor, or `None` if `name` is missing, unreadable, or not a
    real directory. Never follows symlinks.
    """
    try:
        st = (os.lstat(name) if parent_fd is None
              else os.stat(name, dir_fd=parent_fd, follow_symlinks=False))
    except OSError:
        return None
    if not stat.S_ISDIR(st.st_mode):
        return None
    mode = stat.S_IMODE(st.st_mode)
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    try:
        fd = os.open(name, flags) if parent_fd is None else os.open(name, flags, dir_fd=parent_fd)
    except OSError as error:
        if error.errno not in (errno.EACCES, errno.EPERM) or (mode & 0o700) == 0o700:
            return None
        try:
            if parent_fd is None:
                os.chmod(name, mode | 0o700)
                fd = os.open(name, flags)
            else:
                os.chmod(name, mode | 0o700, dir_fd=parent_fd)
                fd = os.open(name, flags, dir_fd=parent_fd)
        except OSError:
            return None
    try:
        opened = os.fstat(fd)
        opened_mode = stat.S_IMODE(opened.st_mode)
        if (opened_mode & 0o700) != 0o700:
            os.fchmod(fd, opened_mode | 0o700)
    except OSError:
        os.close(fd)
        return None
    return fd


def _copytree_error(action, fallback_path, error, holder=None):
    """Wrap a `shutil.Error` from `copytree` without inferring an errno from message text."""
    errors = error.args[0] if error.args and isinstance(error.args[0], list) else []
    if errors and isinstance(errors[0], tuple) and len(errors[0]) == 3:
        src, _, reason = errors[0]
        if holder is not None and isinstance(reason, str):
            reason = reason.replace(holder, fallback_path)
        path = ("%s -> %s" % (src, fallback_path)
                if isinstance(src, str) and not inside(src, holder) else fallback_path)
        return io_failed("cannot %s (%s): %s" % (action, path, reason),
                          {"path": str(fallback_path), "count": len(errors)})
    detail_text = str(error)
    if holder is not None:
        detail_text = detail_text.replace(holder, fallback_path)
    return io_failed("cannot %s (%s): %s" % (action, fallback_path, detail_text),
                      {"path": str(fallback_path)})


def file_names(root):
    """The regular files canon's own profile detection lists in `root`, relative to it.

    As there, `.git` in any case and `.DS_Store` are skipped, and so is a name with a backslash or
    a control character. A link is never followed and nothing is opened but directories.
    """
    def failed(error):
        raise io_error("list the workspace's files", root, error)

    def listed(name):
        return (name.lower() != ".git" and name != ".DS_Store" and "\\" not in name
                and not any(unicodedata.category(char) == "Cc" for char in name))

    found = []
    for directory, dirs, names, handle in os.fwalk(root, onerror=failed, follow_symlinks=False):
        dirs[:] = [name for name in dirs if listed(name)]
        for name in filter(listed, names):
            try:
                mode = os.stat(name, dir_fd=handle, follow_symlinks=False).st_mode
            except FileNotFoundError:
                continue
            if stat.S_ISREG(mode):
                found.append(os.path.relpath(os.path.join(directory, name), root))
    return found


def instruction_target(root):
    """The file the managed block lives in: AGENTS.md, or the in-workspace file it links to.

    No part of the target's path may be named `.git`, in any case, as canon's own writer has it:
    `.git` is a file in a linked worktree and in a submodule, and a directory elsewhere.
    """
    path = os.path.join(root, INSTRUCTION)
    if not os.path.lexists(path):
        raise ToolError("instruction_file_missing", "%s has no %s" % (root, INSTRUCTION))
    target = os.path.realpath(path)
    inside = target.startswith(root + os.sep)
    parts = os.path.relpath(target, root).split(os.sep)
    if not inside or any(part.lower() == ".git" for part in parts):
        raise ToolError("path_outside_workspace",
                        "%s links outside the workspace or into .git" % INSTRUCTION)
    if not os.path.isfile(target):
        raise ToolError("instruction_file_missing", "%s is not a regular file" % INSTRUCTION)
    return target


def write_back(staging, root, saved, apply=True):
    """Make the workspace's vendored directory and instruction file equal the staging copy's.

    Returns the changed and removed paths, relative to the workspace. Without `apply` it only
    compares, and writes nothing. `saved` is the folder that keeps the instruction file's texts
    while it is written. A filesystem error is `io_failed` and names the workspace's file,
    never a staged one. With `apply` it also says how the owner gets a whole sync.
    """
    changed, removed = [], []
    source_dir, target_dir = os.path.join(staging, VENDORED), os.path.join(root, VENDORED)
    at = target_dir
    try:
        wanted = _files(source_dir)
        present = _files(target_dir)
        for relative in sorted(wanted):
            source, at = os.path.join(source_dir, relative), os.path.join(target_dir, relative)
            if relative in present and _same(source, at):
                continue
            if apply:
                _replace(source, at, target_dir)
            changed.append(VENDORED + "/" + relative)
        for relative in sorted(set(present) - set(wanted), reverse=True):
            at = os.path.join(target_dir, relative)
            if apply and _is_file(at):
                os.remove(at)
            removed.append(VENDORED + "/" + relative)
        at = target_dir
        if apply:
            _prune(target_dir)
        source = os.path.join(staging, INSTRUCTION)
        at = instruction_target(root)
        if not _same(source, at):
            if apply:
                _write_in_place(source, at, root, saved)
            changed.append(os.path.relpath(at, root).replace(os.sep, "/"))
    except OSError as error:
        refused = io_error("write this file back" if apply else "compare this file", at, error,
                           holder=os.path.dirname(staging), named=False)
        if apply:
            refused.message += PARTLY_CHANGED
        raise refused from error
    return changed, removed


def _write_in_place(source, target, root, saved):
    """Rewrite `target` with `source`'s bytes through its single-file grant: no rename. Its old and
    new text stand in the folder `saved` from before the first byte changes until the last one is
    flushed. The old text is read from the file as opened, so that it is what the write replaces."""
    with open(source, "rb") as handle:
        after = handle.read()
    with open(target, "r+b", buffering=0) as handle:
        before = handle.read()
        copy = instruction.Saved(before, after, os.fsencode(os.path.relpath(target, root)))
        try:
            instruction.save(saved, copy)
        except OSError as error:
            refused = io_error("save a copy of %s" % INSTRUCTION, saved, error, named=False)
            refused.message += PARTLY_CHANGED
            raise refused from error
        _rewrite(handle, copy, target, saved)


def _rewrite(handle, copy, target, saved):
    """Write the new text of `copy` to the open `target`, then remove the folder `saved`."""
    try:
        instruction.rewrite(handle, copy)
    except OSError as error:
        refused = io_error("finish writing this file", target, error, named=False)
        refused.message += redact(CUT_OFF % saved)
        raise refused from error
    try:
        instruction.discard(saved)
    except OSError as error:
        refused = io_error("remove the saved copy of %s" % INSTRUCTION, saved, error, named=False)
        refused.message += PARTLY_CHANGED
        raise refused from error


def settle(ctx, apply=True):
    """Deal with an instruction file whose write an earlier sync did not finish, before this one
    reads it. Returns a warning when it finished the write, else None.

    A file that holds the old or the new text needs nothing but the copy's removal, once it is
    flushed: until then those bytes may be in the system's cache only. A cut-off write is finished.
    Anything else may be the owner's edit, so it is refused. Without `apply` nothing changes, and a
    write to finish is refused too.
    """
    root, saved = ctx.workspace_root, instruction.folder(ctx.state, ctx.workspace_root)
    try:
        copy = instruction.load(saved)
        if copy is None:
            return None
        target = instruction_target(root)
        with open(target, "r+b" if apply else "rb", buffering=0) as handle:
            text = handle.read()
            if os.fsencode(os.path.relpath(target, root)) != copy.target:
                raise _unfinished("%s now leads to %s, and the write was to %s" % (
                    INSTRUCTION, target, os.path.join(root, os.fsdecode(copy.target))), saved)
            if text in (copy.before, copy.after):
                if apply:
                    os.fsync(handle.fileno())
                    instruction.discard(saved)
                return None
            if not instruction.cut_off(text, copy):
                raise _unfinished("%s holds neither its old text, its new text nor a cut-off "
                                  "mix of both, so it may have been edited since" % target, saved)
            if not apply:
                raise ToolError(UNFINISHED, redact(
                    "an earlier write of %s was cut off; canon.sync finishes it from the copy in "
                    "%s" % (target, saved)))
            _rewrite(handle, copy, target, saved)
    except instruction.NotACopy:
        raise _unfinished("the saved folder is not as canon.sync wrote it", saved) from None
    except ToolError as error:
        if error.code not in ("instruction_file_missing", "path_outside_workspace"):
            raise
        raise _unfinished(error.message, saved) from error
    except OSError as error:
        raise io_error("finish an interrupted write of %s" % INSTRUCTION, saved, error) from error
    return redact("an earlier write of %s was cut off and has now been finished; look at it with "
                  "`git diff`" % os.path.relpath(target, root))


def _unfinished(reason, saved):
    """The refusal that leaves the instruction file and its saved copy to the owner."""
    return ToolError(UNFINISHED, redact(
        "an earlier write of %s was cut off, and canon.sync does not overwrite it now: %s. Compare "
        "the file with `before` and `after` in %s, put the right text in it, delete that folder, "
        "then run canon.sync again" % (INSTRUCTION, reason, saved)))


def _raise(error):
    """`os.walk` leaves out a directory it cannot list; here that is an error."""
    raise error


def _is_file(path):
    """Whether a regular file, not a link, stands at `path`. Unlike `os.path.isfile`, a path that
    cannot be looked at is an error, never a missing file."""
    try:
        return stat.S_ISREG(os.lstat(path).st_mode)
    except (FileNotFoundError, NotADirectoryError):
        return False


def _files(top):
    """Every file under `top`, complete or an error: a file that is not listed here is removed."""
    found = {}
    for directory, dirs, names in os.walk(top, onerror=_raise):
        for name in dirs + names:
            path = os.path.join(directory, name)
            if stat.S_ISLNK(os.lstat(path).st_mode):
                raise ToolError("vendored_link", "%s is a link; a vendored copy holds none" % path)
        for name in names:
            path = os.path.join(directory, name)
            found[os.path.relpath(path, top).replace(os.sep, "/")] = path
    return found


def _same(left, right):
    if not _is_file(right):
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
    with open(source, "rb") as handle:
        data = handle.read()
    durable.replace_file(target, data, os.stat(source).st_mode & 0o777)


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
    for directory, _, _ in sorted(os.walk(top, onerror=_raise), key=lambda item: -len(item[0])):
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
