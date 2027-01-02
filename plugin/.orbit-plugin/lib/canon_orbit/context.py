"""What every tool shares: the resolved config, the calling workspace, plugin state and locks."""

import fcntl
import hashlib
import os
import re
import time
from contextlib import contextmanager

from .canon_cli import Canon
from .errors import ToolError, io_error
from .orbit_cli import Orbit

# The manifest default for a root it grants: a grant must name a directory, so "unset" is a
# directory that is never a canon, a clone set or a scribe store.
UNSET_ROOT = "/var/tmp"
DEFAULT_CANON_REF = "origin/agent-main"
REF = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9._/@{}~^-]{0,199}$")
LOCK_WAIT_SECONDS = 20


class Context:
    """One call: its config, its workspace and the clients bound to them."""

    def __init__(self, config, workspace_root, canon=None, orbit=None, now=None):
        self.config = config
        self.workspace_root = workspace_root
        self.state = plugin_state()
        self.canon = canon or Canon(os.path.join(self.state, "data"), config["inbox_scope"])
        self.orbit = orbit or Orbit(workspace_root)
        self.now = now if now is not None else time.time

    def canon_root(self):
        """The configured canon checkout, or `not_configured`."""
        root = self.config["canon_root"]
        if not root:
            raise ToolError(
                "not_configured",
                "set [plugins.canon] canon_root to the canon checkout on this host "
                "(an absolute path)",
            )
        if not os.path.isdir(root):
            raise ToolError("canon_unavailable", "canon_root %s is not a directory" % root)
        return root

    @contextmanager
    def lock(self, name):
        """A per-workspace lock under plugin state, so a manual call and a routine's never
        interleave a list-then-write. A lock file that cannot be opened is `io_failed`; a lock
        another call holds is `<name>_locked`, to retry."""
        directory = os.path.join(self.state, "locks")
        key = hashlib.sha256(self.workspace_root.encode("utf-8")).hexdigest()[:16]
        path = os.path.join(directory, "%s-%s.lock" % (name, key))
        try:
            os.makedirs(directory, mode=0o700, exist_ok=True)
            handle = open(path, "a+")
        except OSError as error:
            raise io_error("open the lock file", path, error) from error
        try:
            deadline = time.monotonic() + LOCK_WAIT_SECONDS
            while True:
                try:
                    fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    break
                except OSError:
                    if time.monotonic() >= deadline:
                        raise ToolError(
                            "%s_locked" % name,
                            "another canon.%s call holds the lock for this workspace; "
                            "retry" % name,
                            retryable=True,
                        ) from None
                    time.sleep(0.2)
            yield
        finally:
            handle.close()


def plugin_state():
    """`$ORBIT_PLUGIN_STATE`: the only directory the adapter writes for itself."""
    state = os.environ.get("ORBIT_PLUGIN_STATE")
    if not state or not os.path.isabs(state):
        raise ToolError(
            "state_unavailable",
            "ORBIT_PLUGIN_STATE is not set; run the tool through Orbit",
        )
    os.makedirs(state, mode=0o700, exist_ok=True)
    return state


def workspace_root(context):
    """The calling workspace from the envelope, resolved; every write stays inside it."""
    root = (context or {}).get("workspace_root")
    if not isinstance(root, str) or not os.path.isabs(root) or not os.path.isdir(root):
        raise ToolError(
            "workspace_unavailable",
            "the call carries no workspace root directory (context.workspace_root)",
        )
    return os.path.realpath(root)


def resolve_config(raw):
    """The plugin's `[plugins.canon]` section as the tools use it."""
    raw = raw or {}
    if not isinstance(raw, dict):
        raise ToolError("not_configured", "[plugins.canon] is a table")
    ref = _string(raw, "canon_ref", DEFAULT_CANON_REF)
    if not REF.match(ref):
        raise ToolError("not_configured", "canon_ref %r is not a git ref name" % ref)
    scope = _string(raw, "inbox_scope", "shared")
    if scope not in ("shared", "workspace"):
        raise ToolError("not_configured", "inbox_scope is shared or workspace, got %r" % scope)
    source = _string(raw, "scribe_source", "cli")
    if source not in ("cli", "relay"):
        raise ToolError("not_configured", "scribe_source is cli or relay, got %r" % source)
    approval = _string(raw, "amend_approval", "decision")
    if approval not in ("decision", "text"):
        raise ToolError("not_configured",
                        "amend_approval is decision or text, got %r" % approval)
    mirrors = _root(raw, "canon_mirrors")
    if mirrors and os.path.basename(mirrors) != "canons":
        # The data directory above it holds canon's config and audit log, which this never reads.
        raise ToolError("not_configured",
                        "canon_mirrors is the canons directory `canon fetch` fills, such as "
                        "~/.canon/canons written in full, got %r" % mirrors)
    return {
        "canon_root": _root(raw, "canon_root"),
        "canon_ref": ref,
        "canon_mirrors": mirrors,
        "clones": _root(raw, "clones"),
        "decision_crew": _string(raw, "decision_crew", ""),
        "amend_approval": approval,
        "scribe_root": _root(raw, "scribe_root"),
        "scribe_source": source,
        "scribe_program": _string(raw, "scribe_program", "scribe") or "scribe",
        "inbox_scope": scope,
    }


def _string(raw, key, default):
    value = raw.get(key, default)
    if value is None:
        return default
    if not isinstance(value, str):
        raise ToolError("not_configured", "[plugins.canon] %s is a string" % key)
    return value


def _root(raw, key):
    """An absolute directory, or "" when unset (empty or the /var/tmp sentinel)."""
    value = _string(raw, key, "")
    if value in ("", UNSET_ROOT):
        return ""
    if not os.path.isabs(value):
        raise ToolError("not_configured", "%s must be an absolute path, got %r" % (key, value))
    return os.path.realpath(value)
