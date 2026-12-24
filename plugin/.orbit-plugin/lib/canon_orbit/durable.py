"""The adapter's durable file write: stage beside the target, flush, rename over it.

The parent directory is not flushed, so a rename is not promised to survive a power loss.
"""

import os
import tempfile


def replace_file(path, data, mode):
    """Replace `path`, whose directory exists, with the bytes `data` at permissions `mode`.

    A failure removes the staged file and is raised again, leaving `path` as it was.
    """
    fd, staged = tempfile.mkstemp(prefix=".canon-orbit-", dir=os.path.dirname(path))
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(staged, mode)
        os.replace(staged, path)
    except BaseException:
        if os.path.lexists(staged):
            os.remove(staged)
        raise
