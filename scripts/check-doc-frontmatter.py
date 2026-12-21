#!/usr/bin/env python3
"""Check the frontmatter of the repository's Markdown documents.

STD-09 R15: every Markdown document at the repository root and under
`docs/` opens with YAML frontmatter carrying `type` and a one-sentence
`summary`. The root `README.md` and agent instruction files at the root and
under `docs/` are exempt, and so is the vendored `docs/standards/` (its own
check verifies it).

STD-09 R29: every document R15 covers carries `created_date` and
`updated_date` as `YYYY-MM-DD` (the literal placeholder in
`docs/design/_templates/`), `updated_date` not before `created_date`, and no
legacy `created`, `updated` or `last_updated` key.

STD-06 R4: every numbered design doc (`docs/design/<feature>/<n>_*.md`, the
templates included) carries `title`, `owner`, `created_date`,
`updated_date`, `status`, `feature`, `doc_role` and `summary` (the dates as
R29 above), and `status` is `Draft`, `Accepted` or `Deprecated`.

STD-09 R29 also requires `updated_date` to change with every content edit.
For each covered document whose body (everything after the closing `---` of
the frontmatter) differs from the base, `updated_date` must differ from the
base value and not precede it, with one exception: a base value within a day
of today (UTC, or `CHECK_DOC_FRONTMATTER_TODAY`) may stay unchanged, since a
second edit on the day of the last one already carries its date. That
exception is a recorded deviation from STD-09@8 §R29 and STD-06@8 §R4
(`docs/design/kit/4_decisions.md`, declared in `canon.toml`). No
`created_date` or `updated_date` may be later than tomorrow, so no edit passes
on an invented date; a frontmatter-only change, unchecked here, can correct
one. The base is the merge base of `HEAD` with
`origin/agent-main`, else with local `agent-main`; the working tree is
compared, so committed, staged, unstaged and untracked edits all count. When
neither ref resolves, or the script's root is not a git work tree root, one
`skip` line is printed and this check passes. Any other Git failure (a missing
executable, a command past `CHECK_DOC_FRONTMATTER_GIT_TIMEOUT` seconds, default
60, a command whose stdout passes `CHECK_DOC_FRONTMATTER_GIT_OUTPUT_LIMIT`
bytes, default 16 MiB, one whose stderr passes 8 KiB, or a nonzero exit) is a
breach, so an unreadable base never passes as a new document and a partial
base blob is never compared. Output past a limit stops Git's process group
with SIGKILL directly, unlike a timeout (SIGTERM, a GIT_GRACE wait, then
SIGKILL in the final sweep) (STD-03 R15); an oversized stderr diagnostic
carries the first stderr bytes and says it is truncated, while oversized
stdout fails closed with a byte-limit message. SIGTERM, SIGHUP or SIGINT
while Git runs stops Git's isolated
process group (SIGTERM, a short grace, then SIGKILL, then reap) and exits
128 plus the signal number without a verdict. A frontmatter-only change, a
document new against the base and a body equal to the base's are not checked.
Limit: the check requires a changed or current date, not the correct one: a
date in the past that differs from the base passes, and the one-day slack lets
an edit keep yesterday's date.

Prints one line per breach and exits 1 when there is one. Embedded carriage
returns and newlines in breach paths or diagnostics are shown as `\\r` and
`\\n`, keeping each breach on one physical line.
"""

from pathlib import Path
import contextlib
import ctypes
import datetime
import re
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time

try:
    import yaml  # type: ignore[import-not-found]
except ImportError:
    yaml = None

ROOT = Path(__file__).resolve().parent.parent


def _positive_int_env(name, default, unit, *, deadline=False):
    """Validate the positive integer environment variable `name` at load (STD-02 R28).

    A `deadline` value is added to a float clock, so it must also convert to a
    float here; a larger one fails at load rather than after Git has started.
    """
    raw = os.environ.get(name, str(default))
    try:
        value = int(raw)
    except (TypeError, ValueError):
        value = 0
    if value <= 0:
        print(
            f"doc-frontmatter: {name} must be a positive integer number of {unit}, got {raw!r}",
            file=sys.stderr,
        )
        sys.exit(1)
    if deadline:
        try:
            float(value)
        except OverflowError:
            print(
                f"doc-frontmatter: {name} is too large to count {unit} in a deadline, got {raw!r}",
                file=sys.stderr,
            )
            sys.exit(1)
    return value


GIT_TIMEOUT = _positive_int_env("CHECK_DOC_FRONTMATTER_GIT_TIMEOUT", 60, "seconds", deadline=True)
# Captured Git output is bounded (STD-03 R15): a stdout past the limit fails
# closed rather than yielding a partial blob; stderr, which only feeds
# diagnostics, has a small fixed limit.
GIT_STDOUT_LIMIT = _positive_int_env("CHECK_DOC_FRONTMATTER_GIT_OUTPUT_LIMIT", 16 * 1024 * 1024, "bytes")
GIT_STDERR_LIMIT = 8 * 1024
GIT_GRACE = 0.5  # seconds between SIGTERM and SIGKILL for the Git group
EXEMPT_ROOT = {"README.md", "AGENTS.md", "CLAUDE.md", "GEMINI.md", "CODEX.md"}
EXEMPT_DOCS = {"AGENTS.md", "CLAUDE.md", "GEMINI.md", "CODEX.md"}
NUMBERED_FIELDS = (
    "title",
    "owner",
    "created_date",
    "updated_date",
    "status",
    "feature",
    "doc_role",
    "summary",
)
STATUSES = {"Draft", "Accepted", "Deprecated"}
DATE = re.compile(r"\d{4}-\d{2}-\d{2}")


def _today_env():
    """Today's UTC date, or `CHECK_DOC_FRONTMATTER_TODAY` (YYYY-MM-DD) for a test (STD-02 R28)."""
    raw = os.environ.get("CHECK_DOC_FRONTMATTER_TODAY")
    if raw is None:
        return datetime.datetime.now(datetime.timezone.utc).date()
    try:
        if not DATE.fullmatch(raw):
            raise ValueError
        return datetime.date.fromisoformat(raw)
    except ValueError:
        print(f"doc-frontmatter: CHECK_DOC_FRONTMATTER_TODAY must be YYYY-MM-DD, got {raw!r}", file=sys.stderr)
        sys.exit(1)


# A date is checked against UTC today with one day of slack either way, so a
# writer ahead of or behind UTC is neither refused nor forced to invent a date.
TODAY = _today_env()
LATEST = (TODAY + datetime.timedelta(days=1)).isoformat()
EARLIEST_TODAY = (TODAY - datetime.timedelta(days=1)).isoformat()
# A sentence end followed by more text: a second sentence.
SECOND_SENTENCE = re.compile(r"[.!?][\"')\]]*\s+\S")
KEY_LINE = re.compile(r"^([A-Za-z_][A-Za-z0-9_-]*):(?:[ \t]+(.*)|[ \t]*)$")
PLAIN_FORBIDDEN_START = frozenset("&*!%@`,?{}[]|>'\"")


class FrontmatterError(ValueError):
    """Raised when a frontmatter block is not valid YAML or not a mapping."""


def _parse_with_pyyaml(block):
    class UniqueBaseLoader(yaml.BaseLoader):
        pass

    def construct_mapping(loader, node, deep=False):
        mapping = {}
        for key_node, value_node in node.value:
            key = loader.construct_object(key_node, deep=deep)
            if key in mapping:
                raise FrontmatterError(f"duplicate key {key!r}")
            mapping[key] = loader.construct_object(value_node, deep=deep)
        return mapping

    UniqueBaseLoader.add_constructor(
        yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG,
        construct_mapping,
    )
    try:
        data = yaml.load(block, Loader=UniqueBaseLoader)
    except yaml.YAMLError as err:
        detail = str(err).splitlines()[0]
        raise FrontmatterError(detail) from err
    if data is None:
        return {}
    if not isinstance(data, dict):
        raise FrontmatterError("frontmatter must be a YAML mapping")
    return data


def _strip_inline_comment(text):
    """Remove an unquoted trailing ` # ...` comment from a scalar."""
    for idx, ch in enumerate(text):
        if ch == "#" and (idx == 0 or text[idx - 1] in " \t"):
            return text[:idx].rstrip(" \t")
    return text.rstrip(" \t")


def _parse_double_quoted(text, lineno):
    out = []
    idx = 1
    length = len(text)
    escapes = {
        '"': '"',
        "\\": "\\",
        "/": "/",
        "n": "\n",
        "r": "\r",
        "t": "\t",
        "0": "\0",
        " ": " ",
    }
    while idx < length:
        ch = text[idx]
        if ch == "\\":
            idx += 1
            if idx >= length:
                raise FrontmatterError(f"line {lineno}: unterminated escape in double-quoted string")
            esc = text[idx]
            if esc in escapes:
                out.append(escapes[esc])
                idx += 1
            elif esc == "x" and idx + 2 < length:
                out.append(chr(int(text[idx + 1 : idx + 3], 16)))
                idx += 3
            elif esc == "u" and idx + 4 < length:
                out.append(chr(int(text[idx + 1 : idx + 5], 16)))
                idx += 5
            else:
                raise FrontmatterError(f"line {lineno}: invalid escape \\{esc} in double-quoted string")
        elif ch == '"':
            rest = text[idx + 1 :].lstrip(" \t")
            if rest and not rest.startswith("#"):
                raise FrontmatterError(f"line {lineno}: unexpected content after closing quote")
            return "".join(out)
        else:
            out.append(ch)
            idx += 1
    raise FrontmatterError(f"line {lineno}: unterminated double-quoted string")


def _parse_single_quoted(text, lineno):
    out = []
    idx = 1
    length = len(text)
    while idx < length:
        ch = text[idx]
        if ch == "'":
            if idx + 1 < length and text[idx + 1] == "'":
                out.append("'")
                idx += 2
            else:
                rest = text[idx + 1 :].lstrip(" \t")
                if rest and not rest.startswith("#"):
                    raise FrontmatterError(f"line {lineno}: unexpected content after closing quote")
                return "".join(out)
        else:
            out.append(ch)
            idx += 1
    raise FrontmatterError(f"line {lineno}: unterminated single-quoted string")


def _parse_flow(text, lineno):
    """Validate and parse a single-line flow sequence `[...]` or mapping `{...}`."""
    open_ch = text[0]
    close_ch = "]" if open_ch == "[" else "}"
    stack = [close_ch]
    idx = 1
    length = len(text)
    in_quote = None
    while idx < length and stack:
        ch = text[idx]
        if in_quote == '"':
            if ch == "\\":
                idx += 2
                continue
            if ch == '"':
                in_quote = None
        elif in_quote == "'":
            if ch == "'" and idx + 1 < length and text[idx + 1] == "'":
                idx += 2
                continue
            if ch == "'":
                in_quote = None
        else:
            if ch in ("'", '"'):
                in_quote = ch
            elif ch == "[":
                stack.append("]")
            elif ch == "{":
                stack.append("}")
            elif ch in ("]", "}"):
                if not stack or stack[-1] != ch:
                    raise FrontmatterError(f"line {lineno}: mismatched `{ch}` in flow collection")
                stack.pop()
            elif ch == ":" and stack[-1] == "]" and (idx + 1 == length or text[idx + 1] in " \t,[]"):
                raise FrontmatterError(f"line {lineno}: mapping values are not allowed in flow sequence")
        idx += 1
    if in_quote or stack:
        raise FrontmatterError(f"line {lineno}: unterminated flow collection")
    rest = text[idx:].lstrip(" \t")
    if rest and not rest.startswith("#"):
        raise FrontmatterError(f"line {lineno}: unexpected content after flow collection")
    return [] if open_ch == "[" else {}


def _parse_plain_scalar(text, lineno):
    value = _strip_inline_comment(text)
    if not value:
        return ""
    if value[0] in PLAIN_FORBIDDEN_START:
        raise FrontmatterError(f"line {lineno}: unquoted value starts with YAML indicator {value[0]!r}")
    if re.search(r":(?:[ \t]|$)", value):
        raise FrontmatterError(f"line {lineno}: mapping values are not allowed here (quote values containing `: `)")
    return value


def _parse_yaml_stdlib(block):
    """Strict stdlib YAML mapping parser used when PyYAML is not installed."""
    lines = block.splitlines()
    fields = {}
    idx = 0
    total = len(lines)
    while idx < total:
        raw = lines[idx]
        lineno = idx + 1
        if not raw.strip() or raw.lstrip(" ").startswith("#"):
            idx += 1
            continue
        if raw.startswith("\t"):
            raise FrontmatterError(f"line {lineno}: tab character not allowed for indentation")
        if raw.startswith(" "):
            raise FrontmatterError(f"line {lineno}: unexpected indentation")
        match = KEY_LINE.fullmatch(raw)
        if not match:
            raise FrontmatterError(f"line {lineno}: expected a YAML `key: value` mapping entry")
        key, rest = match.groups()
        if key in fields:
            raise FrontmatterError(f"line {lineno}: duplicate key {key!r}")
        rest = "" if rest is None else rest.lstrip(" \t")
        idx += 1
        if not rest or rest.startswith("#"):
            # Possibly a block sequence or nested mapping on indented lines.
            nested = []
            while idx < total:
                nxt = lines[idx]
                if not nxt.strip() or nxt.lstrip(" ").startswith("#"):
                    idx += 1
                    continue
                if nxt.startswith("\t"):
                    raise FrontmatterError(f"line {idx + 1}: tab character not allowed for indentation")
                if nxt.startswith(" "):
                    nested.append(nxt)
                    idx += 1
                else:
                    break
            if not nested:
                fields[key] = ""
            elif nested[0].lstrip(" ").startswith("-"):
                fields[key] = [line.lstrip(" ")[1:].strip() for line in nested]
            else:
                fields[key] = {}
        elif rest[0] == '"':
            fields[key] = _parse_double_quoted(rest, lineno)
        elif rest[0] == "'":
            fields[key] = _parse_single_quoted(rest, lineno)
        elif rest[0] in ("[", "{"):
            fields[key] = _parse_flow(rest, lineno)
        elif rest[0] in ("|", ">"):
            header = _strip_inline_comment(rest[1:])
            if not re.fullmatch(r"[-+]?[1-9]?|[1-9]?[-+]?", header):
                raise FrontmatterError(f"line {lineno}: invalid block scalar header {rest!r}")
            block_lines = []
            block_indent = None
            while idx < total:
                nxt = lines[idx]
                if not nxt.strip():
                    block_lines.append("")
                    idx += 1
                    continue
                if nxt.startswith("\t"):
                    raise FrontmatterError(f"line {idx + 1}: tab character not allowed for indentation")
                indent = len(nxt) - len(nxt.lstrip(" "))
                if indent == 0:
                    break
                if block_indent is None:
                    block_indent = indent
                block_lines.append(nxt[min(indent, block_indent) :])
                idx += 1
            joiner = "\n" if rest[0] == "|" else " "
            fields[key] = joiner.join(line for line in block_lines if line or rest[0] == "|").strip()
        else:
            fields[key] = _parse_plain_scalar(rest, lineno)
    return fields


def documents():
    """The documents R15 covers, as paths relative to the root."""
    out = [path for path in sorted(ROOT.glob("*.md")) if path.name not in EXEMPT_ROOT]
    docs = ROOT / "docs"
    if docs.is_dir():
        out += [
            path
            for path in sorted(docs.rglob("*.md"))
            if (docs / "standards") not in path.parents and path.name not in EXEMPT_DOCS
        ]
    return out


def frontmatter_of(text):
    """The parsed YAML frontmatter mapping of `text`, or None without frontmatter.

    Raises FrontmatterError when the frontmatter block is not valid YAML or
    does not parse to a mapping.
    """
    lines = text.splitlines()
    if not lines or lines[0] != "---" or "---" not in lines[1:]:
        return None
    block = "\n".join(lines[1 : lines.index("---", 1)])
    if yaml is not None:
        return _parse_with_pyyaml(block)
    return _parse_yaml_stdlib(block)


def frontmatter(path):
    return frontmatter_of(path.read_text(encoding="utf-8"))


def body_of(data):
    """The bytes after the closing `---` line of the frontmatter, or None without one."""
    lines = data.splitlines(keepends=True)
    if not lines or lines[0].rstrip(b"\r\n") != b"---":
        return None
    for idx in range(1, len(lines)):
        if lines[idx].rstrip(b"\r\n") == b"---":
            return b"".join(lines[idx + 1 :])
    return None


class GitError(Exception):
    """Git could not answer a question the content-edit check needs answered."""


def _signal_git_group(process, sig):
    """Signal the isolated Git group, including any hook still running."""
    try:
        os.killpg(process.pid, sig)
    except ProcessLookupError:
        pass
    except PermissionError:
        # Darwin can refuse a group containing only zombies. An exited
        # leader alone says nothing about surviving helpers.
        if not (sys.platform == "darwin" and _git_exited(process.pid)
                and _darwin_group_only_zombies(process.pid)):
            raise


def _darwin_group_only_zombies(pgid):
    """Accept a refused sweep only when a complete process snapshot proves it harmless."""
    try:
        snapshot = subprocess.run(
            ["/bin/ps", "-axo", "pid=,pgid=,stat="],
            capture_output=True, text=True, timeout=2, check=True,
            env={"LC_ALL": "C"},
        )
        leader_seen = False
        for line in snapshot.stdout.splitlines():
            fields = line.split()
            if len(fields) != 3 or not fields[0].isdigit() or not fields[1].isdigit() or not fields[2]:
                return False
            pid, group = int(fields[0]), int(fields[1])
            if group == pgid:
                if not fields[2].startswith("Z"):
                    return False
                leader_seen |= pid == pgid
        return leader_seen
    except (OSError, subprocess.SubprocessError, UnicodeError):
        return False


def _git_exited(pid):
    """Observe exit without releasing the child's process-group ID."""
    if hasattr(os, "waitid"):
        return os.waitid(os.P_PID, pid, os.WEXITED | os.WNOHANG | os.WNOWAIT) is not None
    if sys.platform != "darwin":
        raise OSError("waitid is unavailable")
    # Python before 3.13 omits os.waitid on macOS, though Darwin provides it.
    # The first four siginfo_t fields are int, int, int, pid_t; reserve more
    # than the entire structure and use Darwin's sys/wait.h constants.
    info = (ctypes.c_long * 32)()
    waitid = ctypes.CDLL(None, use_errno=True).waitid
    if waitid(1, pid, ctypes.byref(info), 0x04 | 0x01 | 0x20) != 0:
        err = ctypes.get_errno()
        raise OSError(err, os.strerror(err))
    return ctypes.cast(info, ctypes.POINTER(ctypes.c_int))[3] != 0


class Cancelled(BaseException):
    """The checker was told to stop (SIGTERM, SIGHUP or SIGINT) while Git ran.

    A `BaseException` so no `except GitError` or `except Exception` turns a
    cancellation into a breach report or, worse, a clean comparison.
    """

    def __init__(self, signum):
        super().__init__(signum)
        self.signum = signum


CANCEL_SIGNALS = tuple(
    getattr(signal, name) for name in ("SIGTERM", "SIGHUP", "SIGINT") if hasattr(signal, name)
)


@contextlib.contextmanager
def _cancellation():
    """Record a cancellation signal in `pending` instead of dying on the spot.

    Git runs in its own session, so the checker's foreground group no longer
    reaches it; the run loop must see the request, stop the Git group and only
    then give up. A signal that was ignored on entry stays ignored, and
    handlers cannot be installed off the main thread.
    """
    pending = []
    saved = {}
    for sig in CANCEL_SIGNALS:
        try:
            if signal.getsignal(sig) == signal.SIG_IGN:
                continue
            saved[sig] = signal.signal(sig, lambda signum, frame: pending.append(signum))
        except ValueError:
            break
    try:
        yield pending
    finally:
        for sig, handler in saved.items():
            signal.signal(sig, handler)


def _check_output_limits(command, stdout, stderr):
    """Raise on oversized output and let the caller kill the group once in finally.

    A second SIGKILL can race group exit on Darwin and obscure the limit
    error with EPERM. Read the excerpt without moving the writer's offset.
    """
    if os.fstat(stdout.fileno()).st_size > GIT_STDOUT_LIMIT:
        raise GitError(f"`{command}` wrote more than {GIT_STDOUT_LIMIT} bytes to stdout")
    if os.fstat(stderr.fileno()).st_size > GIT_STDERR_LIMIT:
        excerpt = os.pread(stderr.fileno(), GIT_STDERR_LIMIT, 0).decode("utf-8", "replace").strip()
        raise GitError(
            f"`{command}` wrote more than {GIT_STDERR_LIMIT} bytes to stderr; "
            f"first {GIT_STDERR_LIMIT} bytes (truncated): {excerpt}"
        )


def _git_run(*args, env=None):
    """Run git in the root with a bounded lifetime for its process group."""
    command = " ".join(["git", *args])
    try:
        # Files avoid a full pipe blocking Git while we observe its exit without
        # reaping it. The unreaped leader reserves the process group ID until
        # the final sweep has stopped any inherited helpers.
        with _cancellation() as pending, tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
            process = subprocess.Popen(
                ["git", "-C", str(ROOT), *args],
                stdin=subprocess.DEVNULL,
                stdout=stdout,
                stderr=stderr,
                env=env,
                start_new_session=True,
            )
            try:
                deadline = time.monotonic() + GIT_TIMEOUT
                while not pending and not _git_exited(process.pid):
                    _check_output_limits(command, stdout, stderr)
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        _signal_git_group(process, signal.SIGTERM)
                        time.sleep(GIT_GRACE)
                        raise GitError(f"`{command}` did not finish within {GIT_TIMEOUT} seconds")
                    time.sleep(min(0.01, remaining))
                if pending:
                    # Ask politely, give the group a moment, then the sweep
                    # below kills the survivors and reaps the leader.
                    _signal_git_group(process, signal.SIGTERM)
                    time.sleep(GIT_GRACE)
                else:
                    _check_output_limits(command, stdout, stderr)
            finally:
                try:
                    _signal_git_group(process, signal.SIGKILL)
                except OSError:
                    # Never block indefinitely on a leader that survived a
                    # refused signal; an exited leader is safe to reap.
                    if _git_exited(process.pid):
                        process.wait()
                    raise
                process.wait()
            if pending:
                raise Cancelled(pending[0])
            stdout.seek(0)
            stderr.seek(0)
            return subprocess.CompletedProcess(
                process.args, process.returncode, stdout.read(GIT_STDOUT_LIMIT), stderr.read(GIT_STDERR_LIMIT)
            )
    except OSError as err:
        raise GitError(f"could not run `{command}`: {err}")


def _git(*args, env=None):
    """Run git in the root; the stdout bytes. A nonzero exit raises GitError with git's stderr."""
    done = _git_run(*args, env=env)
    if done.returncode != 0:
        detail = done.stderr.decode("utf-8", "replace").strip() or "no error output"
        raise GitError(f"`git {' '.join(args)}` exited {done.returncode}: {detail}")
    return done.stdout


# Full ref names, so a tag with the same short name cannot stand in for a branch.
BASE_REFS = ("refs/remotes/origin/agent-main", "refs/heads/agent-main")


def _ref_exists(full_ref):
    """True when the full ref name `full_ref` names a commit, False when it is absent.

    Enumerating the full ref name distinguishes an absent ref from one that
    exists but has malformed contents. Once present, it must also resolve to
    a commit; a missing or invalid target is a Git failure, not absence.
    """
    if full_ref not in BASE_REFS:
        raise GitError(f"unsupported base ref `{full_ref}`")

    listed = _git_run("for-each-ref", "--format=%(refname)", full_ref)
    if listed.returncode != 0:
        detail = listed.stderr.decode("utf-8", "replace").strip() or "no error output"
        raise GitError(
            f"`git for-each-ref {full_ref}` exited {listed.returncode}: {detail}"
        )
    if full_ref not in listed.stdout.decode("utf-8", "replace").splitlines():
        # Also detects malformed exact refs; descendant warnings and trace output
        # from for-each-ref do not describe the requested ref.
        symbolic = _git_run("symbolic-ref", "--quiet", "--no-recurse", full_ref)
        if symbolic.returncode == 1:
            # Git omits an all-zero or otherwise broken exact ref from the listing
            # and symbolic-ref reports it as not symbolic; only show-ref's 1 means absent.
            probe = _git_run("show-ref", "--verify", "--quiet", full_ref)
            if probe.returncode == 1:
                return False
            detail = probe.stderr.decode("utf-8", "replace").strip() or "no error output"
            raise GitError(f"`git show-ref --verify {full_ref}` exited {probe.returncode}: {detail}")
        if symbolic.returncode != 0:
            detail = symbolic.stderr.decode("utf-8", "replace").strip() or "no error output"
            raise GitError(f"`git symbolic-ref {full_ref}` exited {symbolic.returncode}: {detail}")

    done = _git_run("rev-parse", "--verify", "--quiet", f"{full_ref}^{{commit}}")
    if done.returncode == 0:
        return True
    detail = (
        done.stderr.decode("utf-8", "replace").strip()
        or "the ref does not resolve to a commit"
    )
    raise GitError(
        f"`git rev-parse --verify {full_ref}^{{commit}}` exited {done.returncode}: {detail}"
    )


def _in_work_tree_root():
    """True when the script's root is the top of a git work tree; False when it is not in one.

    Only git's "not a git repository" answer counts as not being in one; any
    other failure raises GitError.
    """
    done = _git_run("rev-parse", "--show-toplevel", env={**os.environ, "LC_ALL": "C"})
    stderr = done.stderr.decode("utf-8", "replace").strip()
    if done.returncode != 0:
        if "not a git repository" in stderr:
            return False
        raise GitError(f"`git rev-parse --show-toplevel` exited {done.returncode}: {stderr or 'no error output'}")
    return Path(os.fsdecode(done.stdout).removesuffix("\n")).resolve() == ROOT


def base_commit():
    """The merge base of HEAD with origin/agent-main, else agent-main.

    None when the root is not a work tree root or neither ref resolves (the
    documented no-base case). Any other Git failure raises GitError.
    """
    if not _in_work_tree_root():
        return None
    for ref in BASE_REFS:
        if _ref_exists(ref):
            out = _git("merge-base", "HEAD", ref).decode("ascii", "replace").strip()
            if out:
                return out
    return None


def base_blob(base, rel):
    """The bytes of `rel` in `base`, or None when `base` has no such file.

    The tree lookup separates an absent path (empty listing) from a Git
    failure, which raises GitError.
    """
    listing = _git("ls-tree", "-z", base, "--", rel)
    if not listing:
        return None
    mode_type = listing.split(b"\t", 1)[0].split()
    if len(mode_type) < 2 or mode_type[1] != b"blob":
        return None
    return _git("show", f"{base}:{rel}")


def _quote_alt_dir(path):
    """Quote an object directory for `GIT_ALTERNATE_OBJECT_DIRECTORIES` when needed."""
    if os.pathsep in path or path.startswith('"') or '"' in path:
        escaped = path.replace("\\", "\\\\").replace('"', '\\"')
        return f'"{escaped}"'
    return path


def renamed_from(base, rels):
    """Map each of `rels` that git detects as renamed since `base` to its path in `base`.

    Compares the working tree with `base`, so staged, unstaged and committed
    renames all count. A scratch `GIT_DIR` (with `HEAD`, `commondir`, index and
    any `sharedindex.*` copies) and a scratch object directory pre-populated
    with the empty blob isolate `add --intent-to-add` and `diff` from the real
    index, split-index state and object store, while
    `GIT_ALTERNATE_OBJECT_DIRECTORIES` preserves reads from the effective
    repository and its existing alternates. Ignored documents are recorded as
    well. Raises GitError when git fails.
    """
    if not rels:
        return {}
    git_dir = os.fsdecode(_git("rev-parse", "--path-format=absolute", "--git-dir")).removesuffix("\n")
    common_dir = os.fsdecode(_git("rev-parse", "--path-format=absolute", "--git-common-dir")).removesuffix("\n")
    index = os.fsdecode(_git("rev-parse", "--path-format=absolute", "--git-path", "index")).removesuffix("\n")
    objects = os.fsdecode(_git("rev-parse", "--path-format=absolute", "--git-path", "objects")).removesuffix("\n")
    if not git_dir:
        raise GitError("git did not report a git directory")
    if not common_dir:
        raise GitError("git did not report a common directory")
    if not objects:
        raise GitError("git did not report an objects directory")
    scratch = os.path.abspath(tempfile.mkdtemp(prefix="doc-frontmatter-"))
    try:
        scratch_git = os.path.join(scratch, "git")
        os.makedirs(scratch_git)
        try:
            shutil.copyfile(os.path.join(git_dir, "HEAD"), os.path.join(scratch_git, "HEAD"))
        except OSError as err:
            raise GitError(f"could not copy git HEAD `{git_dir}`: {err}") from err
        try:
            # Git strips one trailing CR/LF from the commondir record, which
            # would eat a significant trailing CR or LF in the common-dir path
            # itself. A trailing slash keeps the record's final byte a
            # separator so the significant byte survives; it names the same
            # directory.
            commondir = os.fsencode(common_dir)
            if not commondir.endswith(b"/"):
                commondir += b"/"
            with open(os.path.join(scratch_git, "commondir"), "wb") as handle:
                handle.write(commondir + b"\n")
            try:
                shutil.copyfile(
                    os.path.join(git_dir, "config.worktree"),
                    os.path.join(scratch_git, "config.worktree"),
                )
            except FileNotFoundError:
                pass
        except OSError as err:
            raise GitError(f"could not stage scratch git metadata: {err}") from err
        copy = os.path.join(scratch_git, "index")
        try:
            shutil.copyfile(index, copy)
        except FileNotFoundError:
            pass  # an empty index still lets git compare the tracked files
        except OSError as err:
            raise GitError(f"could not copy git index `{index}`: {err}") from err
        try:
            for entry in os.scandir(git_dir):
                if entry.name.startswith("sharedindex.") and entry.is_file():
                    shutil.copyfile(entry.path, os.path.join(scratch_git, entry.name))
        except OSError as err:
            raise GitError(f"could not copy git shared index from `{git_dir}`: {err}") from err
        scratch_objects = os.path.join(scratch, "objects")
        os.makedirs(scratch_objects)
        base_env = {
            **os.environ,
            "GIT_DIR": scratch_git,
            "GIT_WORK_TREE": os.fspath(ROOT),
            "GIT_INDEX_FILE": copy,
            "GIT_OBJECT_DIRECTORY": scratch_objects,
        }
        base_env.pop("GIT_COMMON_DIR", None)
        # Pre-write the empty blob into scratch_objects without alternates so
        # `add --intent-to-add` finds it locally instead of freshening an
        # existing loose or packed empty blob in the real object store.
        prep_env = dict(base_env)
        prep_env.pop("GIT_ALTERNATE_OBJECT_DIRECTORIES", None)
        _git("hash-object", "-w", "--stdin", env=prep_env)
        existing_alts = os.environ.get("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        alternates = os.pathsep.join(
            part for part in (_quote_alt_dir(objects), existing_alts) if part
        )
        env = {
            **base_env,
            "GIT_ALTERNATE_OBJECT_DIRECTORIES": alternates,
        }
        # -f: git refuses the whole `add` when one path is ignored, which would
        # fail the check for every tracked edit. -c core.splitIndex=false keeps
        # `add` from splitting the scratch index, and scratch GIT_DIR keeps Git
        # from reading or freshening any real `sharedindex.*` file. `add` runs
        # without the alternates: it writes only the empty blob, and some Git
        # versions freshen a real pack holding it even when the scratch store
        # has it loose. Only the read-only `diff` reads the real objects.
        _git("-c", "core.splitIndex=false", "add", "--intent-to-add", "-f", "--", *rels, env=prep_env)
        out = _git("diff", "-M", "--name-status", "-z", base, "--", env=env)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
    fields = os.fsdecode(out).split("\0")
    moved = {}
    idx = 0
    while idx < len(fields) and fields[idx]:
        status = fields[idx]
        if status[0] in "RC" and idx + 2 < len(fields):
            if status[0] == "R":
                moved[fields[idx + 2]] = fields[idx + 1]
            idx += 3
        else:
            idx += 2
    return moved


def check_content_edits(paths, fail):
    """STD-09 R29: a body edit against the base needs a changed, not earlier, `updated_date`.

    A Git failure fails the check, never passes it: an unreadable base is not a new document.
    """
    try:
        base = base_commit()
        if base is None:
            print("doc-frontmatter: skip content-edit check: no base ref (origin/agent-main or agent-main)")
            return
        rels = [path.relative_to(ROOT).as_posix() for path in paths]
        moved = renamed_from(base, rels)
    except GitError as err:
        fail("content-edit check", f"git failed, so the base cannot be compared: {err} (STD-09 R29)")
        return
    for path, rel in zip(paths, rels):
        try:
            old = base_blob(base, rel)
            if old is None and rel in moved:
                old = base_blob(base, moved[rel])  # renamed: compare with the pre-rename document
        except GitError as err:
            fail(rel, f"git cannot read the base version: {err} (STD-09 R29)")
            continue
        if old is None:
            continue  # a new document
        new = path.read_bytes()
        old_body, new_body = body_of(old), body_of(new)
        if old_body is None or new_body is None or old_body == new_body:
            continue
        try:
            old_date = (frontmatter_of(old.decode("utf-8")) or {}).get("updated_date")
            new_date = (frontmatter_of(new.decode("utf-8")) or {}).get("updated_date")
        except (FrontmatterError, UnicodeDecodeError):
            continue  # the other checks report an unreadable frontmatter
        if not (isinstance(old_date, str) and isinstance(new_date, str)):
            continue
        if not (DATE.fullmatch(old_date) and DATE.fullmatch(new_date)):
            continue
        if new_date == old_date:
            # A second edit on the day of the last one already carries its date.
            if not EARLIEST_TODAY <= old_date <= LATEST:
                fail(rel, "content edited, updated_date unchanged (STD-09 R29)")
        elif new_date < old_date:
            fail(rel, f"content edited, updated_date {new_date} precedes the base value {old_date} (STD-09 R29)")


def check_dates(rel, fields, template, fail):
    for key in ("created", "updated", "last_updated"):
        if key in fields:
            fail(rel, f"`{key}` is a legacy key: use `created_date` and `updated_date` (STD-09 R29)")
    dates = {}
    for key in ("created_date", "updated_date"):
        value = fields.get(key)
        if not value:
            fail(rel, f"no `{key}` in the frontmatter (STD-09 R29)")
        elif not isinstance(value, str):
            fail(rel, f"`{key}` is not YYYY-MM-DD: {value!r} (STD-09 R29)")
        elif template and value == "YYYY-MM-DD":
            continue
        elif not DATE.fullmatch(value):
            fail(rel, f"`{key}` is not YYYY-MM-DD: {value!r} (STD-09 R29)")
        else:
            dates[key] = value
    if len(dates) == 2 and dates["updated_date"] < dates["created_date"]:
        fail(rel, "`updated_date` is before `created_date` (STD-09 R29)")
    for key, value in dates.items():
        if value > LATEST:
            fail(rel, f"`{key}` {value} is after today, {TODAY.isoformat()} UTC (STD-09 R29)")


def check_document(rel, fields, fail):
    if fields is None:
        fail(rel, "no YAML frontmatter at the top (STD-09 R15)")
        return
    for key in ("type", "summary"):
        value = fields.get(key)
        if not isinstance(value, str) or not value.strip():
            fail(rel, f"no `{key}` in the frontmatter (STD-09 R15)")
    summary = fields.get("summary")
    if isinstance(summary, str) and SECOND_SENTENCE.search(summary):
        fail(rel, "`summary` is more than one sentence (STD-09 R15)")


def check_numbered(rel, fields, fail):
    for key in NUMBERED_FIELDS:
        if key in ("created_date", "updated_date"):
            continue  # R29's own lines name these
        value = fields.get(key)
        if not isinstance(value, str) or not value.strip():
            fail(rel, f"no `{key}` in the frontmatter (STD-06 R4)")
    status = fields.get("status")
    if isinstance(status, str) and status and status not in STATUSES:
        fail(rel, f"`status` is {status!r}, not Draft, Accepted or Deprecated (STD-06 R4)")


def main():
    breaches = []

    def fail(rel, message):
        # Keep multiline Git diagnostics inside their one logical breach.
        line = f"{rel}: {message}"
        breaches.append(line.replace("\r", "\\r").replace("\n", "\\n"))

    covered = documents()
    for path in covered:
        rel = path.relative_to(ROOT).as_posix()
        try:
            fields = frontmatter(path)
        except FrontmatterError as err:
            fail(rel, f"invalid YAML frontmatter: {err} (STD-09 R15)")
            continue
        check_document(rel, fields, fail)
        parts = path.relative_to(ROOT).parts
        template = parts[:3] == ("docs", "design", "_templates")
        if fields is not None:
            check_dates(rel, fields, template, fail)
        numbered = (
            len(parts) == 4
            and parts[:2] == ("docs", "design")
            and re.match(r"\d_", parts[3]) is not None
        )
        if numbered and fields is not None:
            check_numbered(rel, fields, fail)

    check_content_edits(covered, fail)

    for line in breaches:
        print(f"doc-frontmatter: {line}", file=sys.stderr)
    if breaches:
        print(f"doc-frontmatter: {len(breaches)} breach(es)", file=sys.stderr)
        return 1
    print(f"doc-frontmatter: ok ({len(covered)} document(s))")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Cancelled as cancelled:
        print(f"doc-frontmatter: cancelled by signal {cancelled.signum}; no comparison was made", file=sys.stderr)
        sys.exit(128 + cancelled.signum)
