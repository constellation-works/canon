"""One error type for every refusal; the envelope carries its fields. Here too: how a filesystem
error becomes one, and how credentials leave a text."""

import errno
import os
import re

# What a reason must not carry: a URL's user information, a credential-looking assignment and
# the shapes of GitHub tokens. `redact` meets whole outputs, so no pattern may start over at
# every word of a long text; the first one starts at `://` and leaves the scheme out.
_USERINFO = re.compile(r"://[^/\s]+@")
# A header value ends at the first line break without a continuation.
_AUTHORIZATION = re.compile(
    r"(?i)\b(authorization[ \t]*[:=][ \t]*)[^\r\n]*(?:\r?\n[ \t][^\r\n]*)*")
_ASSIGNED = re.compile(
    r"(?i)\b(token|password|passwd|secret|authorization|bearer|access_token|private_token)"
    r"(\s*[:=]\s*|\s+)(?:(?:bearer|basic|token)\s+)?\S+")
_TOKEN = re.compile(r"\b(gh[opsur]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{16,})\b")


class ToolError(Exception):
    """A refusal with a stable `code`, a message a person can act on and a bounded `detail`."""

    def __init__(self, code, message, retryable=False, detail=None):
        super().__init__(message)
        self.code = code
        self.message = message
        self.retryable = retryable
        self.detail = detail

    def envelope(self):
        """The exec protocol's failure envelope."""
        error = {"code": self.code, "message": self.message, "retryable": self.retryable}
        if self.detail is not None:
            error["detail"] = self.detail
        return {"ok": False, "error": error}


def redact(text):
    """`text` with a URL's user information, credential assignments and tokens replaced."""
    text = _USERINFO.sub("://***@", text)
    text = _AUTHORIZATION.sub(r"\1***", text)
    text = _ASSIGNED.sub(lambda match: match.group(1) + match.group(2) + "***", text)
    return _TOKEN.sub("***", text)


def inside(path, top):
    return top is not None and isinstance(path, str) and (
        path == top or path.startswith(top + os.sep))


def io_failed(message, detail):
    """A typed `io_failed` `ToolError` with credentials removed from its message and detail.

    A path and the system's error text can hold one. A sync answers with this error as it is,
    while a preflight's hold redacts again, which changes nothing. Lines stay apart here: `redact`
    reads an Authorization continuation by them.
    """
    return ToolError("io_failed", redact(message), detail={
        key: redact(value) if isinstance(value, str) else value for key, value in detail.items()})


def io_error(action, fallback_path, error, holder=None, named=True):
    """Wrap an `OSError` as a typed `io_failed` `ToolError` with resolved path and errno.

    The path is the one the error names, or `fallback_path` when it names none, when that one is
    inside `holder`, or when `named` is false because the error may name a temporary file or only
    a directory entry. An error for a full disk or quota that names both sides of a copy is the
    destination's.
    """
    raw_name = error.filename if named else None
    if named and error.errno in (errno.ENOSPC, errno.EDQUOT) and error.filename2 is not None:
        raw_name = error.filename2
    path = os.fsdecode(raw_name) if isinstance(raw_name, (str, bytes, os.PathLike)) else fallback_path
    if inside(path, holder):
        # `holder` is removed on cleanup, so point the owner at its surviving parent directory.
        path = fallback_path
    if error.errno is not None and error.strerror:
        reason = "[Errno %d] %s" % (error.errno, error.strerror)
    else:
        reason = str(error) if holder is None else str(error).replace(holder, fallback_path)
    detail = {"path": str(path)}
    if error.errno is not None:
        detail["errno"] = error.errno
        name = errno.errorcode.get(error.errno)
        if name:
            detail["code"] = name
    return io_failed("cannot %s (%s): %s" % (action, path, reason), detail)
