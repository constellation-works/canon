"""The in-place write of a workspace's instruction file, made safe to cut off.

Orbit grants that single file, so it cannot be replaced by a rename. Its old and its new text are
saved under plugin state before the first byte changes, in a folder of their own per workspace, and
removed after a complete write. A folder that is left over tells the next sync how far the write
came.

A write first makes the file one byte longer than both texts. That byte stays NUL until the last
step cuts the file to the new text. So a file that holds the start of the new text and the rest of
the old, up to exactly that size, was cut off, and any other change to a whole file is the owner's.
"""

import hashlib
import os
import shutil
import stat
import tempfile
from collections import namedtuple

DIRECTORY = "instruction"
# `target` is the written file, relative to the workspace.
Saved = namedtuple("Saved", ("before", "after", "target"))


class NotACopy(Exception):
    """What stands at the saved folder's path is not one this module wrote."""


def folder(state, workspace_root):
    key = hashlib.sha256(workspace_root.encode("utf-8", "surrogateescape")).hexdigest()[:16]
    return os.path.join(state, DIRECTORY, key)


def _size_while_written(saved):
    return max(len(saved.before), len(saved.after)) + 1


def rewrite(handle, saved):
    """Make the open file hold `saved.after`. It holds `saved.before`, or what an earlier stop left.

    `handle` is unbuffered, so that a write that failed is not tried again when the file closes.
    """
    handle.truncate(_size_while_written(saved))
    write_all(handle, saved.after)
    handle.truncate(len(saved.after))
    os.fsync(handle.fileno())


def write_all(handle, text):
    """Write `text` over the start of the open file."""
    handle.seek(0)
    rest = memoryview(text)
    while rest:
        rest = rest[handle.write(rest):]


def save(path, saved):
    """Keep `saved` at the folder `path`, whole and flushed or not at all. None stands there."""
    parent = os.path.dirname(path)
    os.makedirs(parent, mode=0o700, exist_ok=True)
    _clear_staged(path)
    staged = tempfile.mkdtemp(prefix=os.path.basename(path) + ".", dir=parent)
    try:
        for name, data in zip(Saved._fields, saved):
            fd = os.open(os.path.join(staged, name), os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, "wb") as handle:
                handle.write(data)
                handle.flush()
                os.fsync(handle.fileno())
        _flush(staged)
        os.rename(staged, path)
    except BaseException:
        shutil.rmtree(staged, ignore_errors=True)
        raise
    _flush(parent)
    _flush(os.path.dirname(parent))


def load(path):
    """What `save` kept at `path`, or None when nothing stands there. A path that cannot be looked
    at is an error, never a missing copy. `NotACopy` is raised before anything else is read."""
    try:
        mode = os.lstat(path).st_mode
    except FileNotFoundError:
        return None
    if (not stat.S_ISDIR(mode) or stat.S_ISLNK(os.lstat(os.path.dirname(path)).st_mode)
            or set(os.listdir(path)) != set(Saved._fields)):
        raise NotACopy(path)
    texts = []
    for name in Saved._fields:
        entry = os.path.join(path, name)
        if not stat.S_ISREG(os.lstat(entry).st_mode):
            raise NotACopy(path)
        with os.fdopen(os.open(entry, os.O_RDONLY | os.O_NOFOLLOW), "rb") as handle:
            texts.append(handle.read())
    return Saved(*texts)


def discard(path):
    """Remove the folder: renamed away first, so that it is there whole or not at all."""
    _clear_staged(path)
    os.rename(path, path + ".done")
    _flush(os.path.dirname(path))
    _clear_staged(path)


def cut_off(text, saved):
    """Whether `text` is what a write of `saved` leaves when it stops between its first and its
    last step."""
    size = _size_while_written(saved)
    if len(text) != size:
        return False
    written = 0
    for one, two in zip(text, saved.after):
        if one != two:
            break
        written += 1
    return text[written:] == saved.before.ljust(size, b"\0")[written:]


def _clear_staged(path):
    """Remove what a killed `save` or `discard` of this folder left beside it."""
    parent, prefix = os.path.dirname(path), os.path.basename(path) + "."
    for name in os.listdir(parent):
        if name.startswith(prefix):
            shutil.rmtree(os.path.join(parent, name))


def _flush(directory):
    fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)
