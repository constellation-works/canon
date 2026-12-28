"""Shared helpers for the adapter's tests: the plugin's paths, a fake orbit and fixture repos."""

import base64
import contextlib
import fcntl
import http.server
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PLUGIN = os.path.dirname(HERE)
REPO = os.path.dirname(os.path.dirname(PLUGIN))
BACKEND = os.path.join(PLUGIN, "bin", "canon-orbit")
FIXTURE_CANON = os.path.join(REPO, "crates", "canon", "tests", "fixture", "canon")
# Seconds a child process (an adapter invocation or a native canon call) may run before its wait
# fails, so a stalled child cannot hold the suite until the job timeout.
CHILD_TIMEOUT = 120
# Captured native output stays bounded, while leaving room for the adapter's large test fixtures.
OUTPUT_LIMIT = 16 * 1024 * 1024
# Seconds a native child, once told to stop, gets to end on SIGTERM and so to sweep its own
# backend, before the runner sends SIGKILL (STD-03 R12).
STOP_GRACE = 10
# Seconds between probes of a running native child's process group.
POLL = 0.05

sys.path.insert(0, os.path.join(PLUGIN, "lib"))

# Puts each inherited descriptor on the number Orbit uses, closes the original, then becomes the
# program: `<from>:<to>,... <argv>`. An unlisted 3 or 4 stays closed.
AS_HOST = """\
import os, sys
for pair in sys.argv[1].split(","):
    source, target = map(int, pair.split(":"))
    os.dup2(source, target)
    os.close(source)
os.execvp(sys.argv[2], sys.argv[2:])
"""


@contextlib.contextmanager
def as_host(argv, host_route=True):
    """`argv` as Orbit's host starts it, and the descriptors its `Popen` must pass.

    The program gets the callback session on descriptor 3 and, with `host_route`, one end of a
    datagram socket pair on 4, as Orbit does from 0.62.0.
    """
    with contextlib.ExitStack() as held:
        session = held.enter_context(tempfile.TemporaryFile())
        session.write(b"callback session\n")
        session.flush()
        handed = [(session, 3)]
        if host_route:
            host_end, child_end = socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM)
            held.enter_context(host_end)
            handed.append((held.enter_context(child_end), 4))
        pairs = []
        for source, target in handed:
            # Above the targets, so that placing one never closes another.
            lifted = fcntl.fcntl(source.fileno(), fcntl.F_DUPFD_CLOEXEC, 10)
            held.callback(os.close, lifted)
            pairs.append((lifted, target))
        yield ([sys.executable, "-I", "-c", AS_HOST,
                ",".join("%d:%d" % pair for pair in pairs), *argv],
               tuple(lifted for lifted, _ in pairs))


def canon_program():
    """The canon binary the integration tests run: CANON_BIN, else the debug build."""
    named = os.environ.get("CANON_BIN")
    if named:
        return os.path.abspath(named)
    built = os.path.join(REPO, "target", "debug", "canon")
    return built if os.path.isfile(built) else shutil.which("canon")


def _process_table():
    """`{pid: (ppid, pgid, state, start)}` for every process, from ps (Linux and macOS).

    `start` is the process's start time as ps prints it: with the pid it names one process, so a
    recycled pid reads as another. Raises OSError when ps cannot answer, so a failed probe is
    never read as an empty table.
    """
    with subprocess.Popen(["ps", "-A", "-o", "pid=,ppid=,pgid=,stat=,lstart="],
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
                          env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"}) as listing:
        try:
            out = listing.communicate(timeout=CHILD_TIMEOUT)[0]
        except subprocess.TimeoutExpired as error:
            # `Popen.__exit__` waits with no timeout and without killing the child, so a
            # stalled `ps` would hang there: terminate and reap the probe first (STD-03 R12).
            listing.kill()
            listing.wait()
            raise OSError("ps did not answer") from error
    if listing.returncode != 0:
        raise OSError("ps exited with status %s" % listing.returncode)
    table = {}
    for line in out.splitlines():
        fields = line.split()
        if len(fields) >= 5 and all(field.isdigit() for field in fields[:3]):
            table[int(fields[0])] = (int(fields[1]), int(fields[2]), fields[3],
                                     " ".join(fields[4:]))
    # The probe itself is a child of this process; it is not one of the table's processes.
    table.pop(listing.pid, None)
    return table


def _live(entry):
    return not entry[2].startswith("Z")


def _closure(table, seeds):
    """`seeds` and every process under them, whatever process group or session it is in."""
    found, queue = set(seeds), list(seeds)
    while queue:
        parent = queue.pop()
        for pid, entry in table.items():
            if entry[0] == parent and pid not in found:
                found.add(pid)
                queue.append(pid)
    return found


def descendants(pid):
    """Every live descendant of `pid`, whatever process group or session it is in."""
    table = _process_table()
    return sorted(member for member in _closure(table, [pid])
                  if member != pid and _live(table[member]))


def alive(pid):
    """Whether `pid` is a running process; a zombie waiting to be reaped is not.

    A probe that cannot answer counts as survival (STD-03 R12).
    """
    try:
        entry = _process_table().get(pid)
    except OSError:
        return True
    return entry is not None and _live(entry)


class SweepError(RuntimeError):
    """A native child's group could not be proven gone, or the child would not end."""


class OutputLimitExceeded(RuntimeError):
    """A native child wrote more captured output than the fixture permits."""


class Child:
    """One native child under a deadline, owned until it is reaped (STD-03 R11 to R14, R18).

    The child leads its own process group. Its output is read by threads, so the wait never
    reaps it: the leader stays a zombie, and so keeps its pid and group reserved, until the group
    has been probed and swept. A stop, whether on a timeout, on leaving the `with` block early or
    after a clean exit that left members behind, sends SIGTERM to the group, so the child's own
    supervisor can stop and sweep a backend it put in a group of its own. If the probe still
    finds a live member after `grace` seconds it sends SIGKILL to the group and to each live
    descendant seen while the child ran. A probe that cannot answer counts as survival. Only
    then is the child reaped, and nothing is signalled after that. A clean exit with nothing
    left in the group sends no signal at all.
    """

    def __init__(self, argv, grace=STOP_GRACE, env=None, cwd=None, output_limit=OUTPUT_LIMIT,
                 pass_fds=()):
        self.argv, self.grace = list(argv), grace
        self.output_limit = output_limit
        self._capture_lock = threading.Lock()
        self._captured_bytes = 0
        self._output_overflow = threading.Event()
        self.process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                        stderr=subprocess.PIPE, env=env, cwd=cwd,
                                        pass_fds=pass_fds,
                                        start_new_session=True)
        self.pid = self.process.pid
        self.returncode = None
        self._reaped = False
        # Each descendant seen while the child ran, by pid and start time: once the child is
        # gone, a backend in a group of its own is reparented and only this finds it again.
        self._known = {}
        self._chunks = {"stdout": [], "stderr": []}
        self._readers = [threading.Thread(target=self._drain, args=(name, stream), daemon=True)
                         for name, stream in (("stdout", self.process.stdout),
                                              ("stderr", self.process.stderr))]
        for reader in self._readers:
            reader.start()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self._finish()

    def _drain(self, name, stream):
        # Read as the child writes, so a full pipe never stalls it (STD-03 R15).
        try:
            while True:
                chunk = stream.read1(65536)
                if not chunk:
                    return
                with self._capture_lock:
                    remaining = max(0, self.output_limit - self._captured_bytes)
                    kept = chunk[:remaining]
                    if kept:
                        self._chunks[name].append(kept)
                        self._captured_bytes += len(kept)
                    if len(kept) != len(chunk):
                        self._output_overflow.set()
        except (OSError, ValueError):
            return

    def _output(self):
        return tuple(b"".join(self._chunks[name]).decode("utf-8", "replace")
                     for name in ("stdout", "stderr"))

    def observe(self):
        """The process table now, noting the child's descendants; None when ps cannot answer."""
        try:
            table = _process_table()
        except OSError:
            return None
        for member in self._members(table):
            if member != self.pid:
                self._known[member] = table[member][3]
        return table

    def _members(self, table):
        """The live processes of the child's group and of its descendants, by pid."""
        seeds = {pid for pid, entry in table.items() if entry[1] == self.pid}
        seeds |= {pid for pid, start in self._known.items()
                  if pid in table and table[pid][3] == start}
        return sorted(pid for pid in _closure(table, seeds) if _live(table[pid]))

    def _probe(self):
        """The live members of the child's tree; None when ps cannot answer, which is survival."""
        table = self.observe()
        return None if table is None else self._members(table)

    def _signal(self, target, number, group=False):
        # The reap is the last moment a pid or group may be signalled (STD-03 R14).
        if self._reaped or self.process.returncode is not None:
            return
        try:
            (os.killpg if group else os.kill)(target, number)
        except (ProcessLookupError, PermissionError):
            pass

    def collect(self, timeout=CHILD_TIMEOUT):
        """Wait for the child to exit without reaping it, then sweep its group and reap it.

        Returns the child's `(stdout, stderr)`. On a timeout it stops the child and raises
        `subprocess.TimeoutExpired`.
        """
        deadline = time.monotonic() + timeout
        while True:
            if self._output_overflow.is_set():
                self._finish()
                raise OutputLimitExceeded("native child output exceeded %s bytes" % self.output_limit)
            table = self.observe()
            if table is not None and self.pid in table and not _live(table[self.pid]):
                break
            if time.monotonic() >= deadline:
                self._finish()
                out, err = self._output()
                raise subprocess.TimeoutExpired(self.argv, timeout, output=out, stderr=err)
            time.sleep(POLL)
        self._finish()
        if self._output_overflow.is_set():
            raise OutputLimitExceeded("native child output exceeded %s bytes" % self.output_limit)
        return self._output()

    def _finish(self):
        """Sweep the group while the child is unreaped, then reap it and end its readers.

        A leader that the caller already reaped through `process.poll()` or `wait()` is neither
        swept nor signalled, since its pid may be reused (STD-03 R14). Report known survivors
        or readers that cannot finish instead of silently claiming cleanup succeeded.
        """
        if self._reaped:
            return
        if self.process.returncode is not None:
            self._reaped, self.returncode = True, self.process.returncode
            self._close_readers()
            left = []
            if self._known:
                try:
                    table = _process_table()
                except OSError:
                    left = None
                else:
                    seeds = {pid for pid, start in self._known.items()
                             if pid in table and table[pid][3] == start}
                    left = sorted(pid for pid in _closure(table, seeds) if _live(table[pid]))
            if left != [] or any(reader.is_alive() for reader in self._readers):
                raise SweepError("could not prove the group of %s gone; left: %s" %
                                 (self.pid, left))
            return
        left = self._sweep()
        try:
            self.process.wait(timeout=self.grace)
        except subprocess.TimeoutExpired as error:
            raise SweepError("the child %s did not end after SIGKILL" % self.pid) from error
        self._reaped, self.returncode = True, self.process.returncode
        self._close_readers()
        if left != []:
            raise SweepError("could not prove the group of %s gone; left: %s" % (self.pid, left))

    def _close_readers(self):
        """Join the output reader threads and close both pipes once they have finished."""
        for reader in self._readers:
            reader.join(self.grace)
        for stream in (self.process.stdout, self.process.stderr):
            if not any(reader.is_alive() for reader in self._readers):
                stream.close()

    def _sweep(self):
        """Stop whatever is live under the child; the live members that remain, or None unknown."""
        members = self._probe()
        if members == []:
            return []
        # The child leads its group, so this reaches the child and its group at once.
        self._signal(self.pid, signal.SIGTERM, group=True)
        members = self._wait_gone(self.grace)
        if members == []:
            return []
        self._signal(self.pid, signal.SIGKILL, group=True)
        for member in members or []:
            self._signal(member, signal.SIGKILL)
        return self._wait_gone(self.grace)

    def _wait_gone(self, grace):
        """Probe until no member is live or `grace` seconds pass; the members, or None."""
        deadline = time.monotonic() + grace
        while True:
            members = self._probe()
            if members == [] or time.monotonic() >= deadline:
                return members
            time.sleep(POLL)


def run_native(argv, timeout=CHILD_TIMEOUT, grace=STOP_GRACE, **options):
    """`subprocess.run` for a native canon call, with its backend stopped on a timeout.

    Returns the finished `CompletedProcess` with text output; `options` are `env`, `cwd` and
    `pass_fds`.
    """
    with Child(argv, grace=grace, **options) as child:
        out, err = child.collect(timeout=timeout)
        return subprocess.CompletedProcess(argv, child.returncode, out, err)


def git(cwd, *args):
    env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid",
               GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid",
               GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    done = subprocess.run(["git", "-c", "init.defaultBranch=agent-main", *args], cwd=cwd,
                          env=env, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise AssertionError("git %s: %s" % (" ".join(args), done.stderr))
    return done.stdout.rstrip()


class AuthGitServer:
    """A loopback smart-HTTP git server for one directory of bare repositories, as a private
    canon host: it answers a request only with HTTP basic credentials `user:password`, and every
    other request with 401, as a host does for a client with no credentials. `git http-backend`
    serves the repositories. Use as a context manager; `url(name)` is a repository's URL.
    """

    def __init__(self, project_root, user, password):
        self.project_root = project_root
        self.expected = "Basic " + base64.b64encode(
            ("%s:%s" % (user, password)).encode("utf-8")).decode("ascii")
        self.refused = 0
        backend = os.path.join(subprocess.run(
            ["git", "--exec-path"], capture_output=True, text=True, check=True).stdout.strip(),
            "git-http-backend")
        server = self

        class Handler(http.server.BaseHTTPRequestHandler):

            def log_message(self, *_):
                pass

            def do_GET(self):
                self.serve()

            def do_POST(self):
                self.serve()

            def serve(self):
                if self.headers.get("Authorization") != server.expected:
                    server.refused += 1
                    self.send_response(401)
                    self.send_header("WWW-Authenticate", 'Basic realm="canon"')
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                path, _, query = self.path.partition("?")
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                env = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"),
                       "GIT_PROJECT_ROOT": server.project_root, "GIT_HTTP_EXPORT_ALL": "1",
                       "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
                       "REQUEST_METHOD": self.command, "PATH_INFO": path,
                       "QUERY_STRING": query, "REMOTE_USER": "canon", "REMOTE_ADDR": "127.0.0.1",
                       "CONTENT_TYPE": self.headers.get("Content-Type") or "",
                       "CONTENT_LENGTH": str(len(body))}
                for header, name in (("Content-Encoding", "HTTP_CONTENT_ENCODING"),
                                     ("Git-Protocol", "GIT_PROTOCOL")):
                    if self.headers.get(header):
                        env[name] = self.headers[header]
                done = subprocess.run([backend], input=body, env=env, capture_output=True,
                                      timeout=CHILD_TIMEOUT, check=False)
                head, _, payload = done.stdout.partition(b"\r\n\r\n")
                status, headers = 200, []
                for line in head.decode("latin-1").split("\r\n"):
                    name, _, value = line.partition(":")
                    if name.lower() == "status":
                        status = int(value.split()[0])
                    elif name:
                        headers.append((name, value.strip()))
                self.send_response(status)
                for name, value in headers:
                    self.send_header(name, value)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        self.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)

    def url(self, name):
        return "http://127.0.0.1:%d/%s" % (self.httpd.server_address[1], name)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.httpd.shutdown()
        self.httpd.server_close()
        self.thread.join(timeout=CHILD_TIMEOUT)


class Sandbox(unittest.TestCase):
    """A temp directory with plugin state, a fake orbit and a way to call a tool."""

    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="canon-orbit-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.state = self.mkdir("state")
        self.orbit_dir = self.mkdir("orbit")
        self.orbit_bin = os.path.join(self.orbit_dir, "orbit")
        shutil.copy(os.path.join(HERE, "fake_orbit.py"), self.orbit_bin)
        os.chmod(self.orbit_bin, 0o755)
        self.db = {"tasks": [], "frictions": [], "artifacts": {},
                   "agent_refused": sorted(agent_refused_tools())}
        self.save_db()
        self.config = {}
        self.bin_dir = self.mkdir("bin")

    def mkdir(self, *parts):
        """An owner-only directory whatever the shell's umask: canon refuses a shared one."""
        path = self.tmp
        for part in parts:
            path = os.path.join(path, part)
            os.makedirs(path, exist_ok=True)
            os.chmod(path, 0o700)
        return path

    def save_db(self):
        with open(os.path.join(self.orbit_dir, "db.json"), "w", encoding="utf-8") as handle:
            json.dump(self.db, handle)

    def load_db(self):
        with open(os.path.join(self.orbit_dir, "db.json"), encoding="utf-8") as handle:
            self.db = json.load(handle)
        return self.db

    def calls(self):
        path = os.path.join(self.orbit_dir, "calls.jsonl")
        if not os.path.exists(path):
            return []
        with open(path, encoding="utf-8") as handle:
            return [json.loads(line) for line in handle]

    def env(self):
        path = os.pathsep.join([self.bin_dir, os.path.dirname(sys.executable), "/usr/bin",
                                "/bin"])
        return {"PATH": path, "HOME": self.tmp,
                "GIT_CONFIG_GLOBAL": os.path.join(self.tmp, ".gitconfig"),
                "GIT_CONFIG_SYSTEM": os.path.join(self.tmp, ".gitconfig-system"),
                "GIT_CONFIG_NOSYSTEM": "1", "ORBIT_PLUGIN_STATE": self.state,
                "ORBIT_BIN": self.orbit_bin, "ORBIT_PLUGIN_ROOT": PLUGIN,
                "LC_ALL": "C.UTF-8"}

    def run_hosted(self, argv, cwd=None, **options):
        """`subprocess.run` of `argv` with the descriptors Orbit hands a backend."""
        with as_host(argv, self.db.get("host_route", True)) as (hosted, fds):
            return subprocess.run(hosted, capture_output=True, text=True, check=False,
                                  env=self.env(), cwd=cwd, pass_fds=fds, timeout=CHILD_TIMEOUT,
                                  **options)

    def call(self, workspace, tool, request=None):
        """Run the backend once as Orbit does; return its response envelope."""
        envelope = {"schema_version": 1, "tool": "canon." + tool, "input": request or {},
                    "context": {"workspace_root": workspace, "config": self.config,
                                "task_id": None, "job_run_id": None}}
        done = self.run_hosted([BACKEND], input=json.dumps(envelope), cwd=workspace)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def ok(self, workspace, tool, request=None):
        response = self.call(workspace, tool, request)
        self.assertTrue(response.get("ok"), response)
        return response["output"]

    def refused(self, workspace, tool, request=None):
        response = self.call(workspace, tool, request)
        self.assertFalse(response.get("ok"), response)
        return response["error"]


def agent_refused_tools():
    """The manifest's mutating tools not marked agent_callable. Real Orbit refuses each of them as
    a task's required tool, because agent work cannot call them, and so does the fake."""
    path = os.path.join(PLUGIN, "plugin.yaml")
    refused, name, mutating, agent = set(), None, False, False
    with open(path, encoding="utf-8") as handle:
        for line in list(handle) + ["    - name: end\n"]:
            match = re.match(r"^    - name: (\S+)", line)
            if match:
                if name and mutating and not agent:
                    refused.add("canon." + name)
                name, mutating, agent = match.group(1), False, False
            elif line.strip() == "execution_kind: mutating":
                mutating = True
            elif line.strip() == "agent_callable: true":
                agent = True
    return refused
