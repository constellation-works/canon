"""Shared helpers for the adapter's tests: the plugin's paths, a fake orbit and fixture repos."""

import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = os.path.dirname(HERE)
PLUGIN = os.path.join(SOURCE, ".orbit-plugin")
REPO = os.path.dirname(SOURCE)
BACKEND = os.path.join(PLUGIN, "bin", "canon-orbit")
FIXTURE_CANON = os.path.join(REPO, "crates", "canon", "tests", "fixture", "canon")
# Seconds a child process (an adapter invocation or a native canon call) may run before its wait
# fails, so a stalled child cannot hold the suite until the job timeout.
CHILD_TIMEOUT = 120
# Seconds a timed-out native child gets to stop on SIGTERM, and so to sweep its own backend,
# before the runner sends SIGKILL (STD-03 R12).
STOP_GRACE = 10

sys.path.insert(0, os.path.join(PLUGIN, "lib"))


def canon_program():
    """The canon binary the integration tests run: CANON_BIN, else the debug build."""
    named = os.environ.get("CANON_BIN")
    if named:
        return os.path.abspath(named)
    built = os.path.join(REPO, "target", "debug", "canon")
    return built if os.path.isfile(built) else shutil.which("canon")


def _process_table():
    """`{pid: (ppid, state)}` for every process, from ps (Linux and macOS).

    Raises OSError when ps cannot answer, so a failed probe is never read as an empty table.
    """
    # ps runs as a child of this process; Popen gives its pid, so the table can leave it out.
    with subprocess.Popen(["ps", "-A", "-o", "pid=,ppid=,stat="], stdout=subprocess.PIPE,
                          text=True) as listing:
        out = listing.communicate()[0]
    if listing.returncode != 0:
        raise OSError("ps exited with status %s" % listing.returncode)
    table = {}
    for line in out.splitlines():
        fields = line.split()
        if len(fields) >= 3 and fields[0].isdigit() and fields[1].isdigit():
            table[int(fields[0])] = (int(fields[1]), fields[2])
    table.pop(listing.pid, None)
    return table


def descendants(pid):
    """Every live descendant of `pid`, whatever process group or session it is in."""
    table = _process_table()
    found, queue = [], [pid]
    while queue:
        parent = queue.pop()
        for child, (ppid, state) in table.items():
            if ppid == parent and child not in found and not state.startswith("Z"):
                found.append(child)
                queue.append(child)
    return found


def alive(pid):
    """Whether `pid` is a running process; a zombie waiting to be reaped is not.

    A probe that cannot answer counts as survival (STD-03 R12).
    """
    try:
        state = _process_table().get(pid)
    except OSError:
        return True
    return state is not None and not state[1].startswith("Z")


def _known_descendants(pid):
    """The descendants of `pid`, or none when ps cannot answer; the group sweep runs either way."""
    try:
        return descendants(pid)
    except OSError:
        return []


def _signal(pid, number, group=False):
    try:
        (os.killpg if group else os.kill)(pid, number)
    except (ProcessLookupError, PermissionError):
        pass


class Child:
    """One native child under a deadline, owned until it is reaped (STD-03 R11 to R13, R18).

    The child leads its own process group. A timeout, or leaving the `with` block early, sends
    SIGTERM to the child and its group, so the child's own supervisor can stop and sweep a
    backend it put in a group of its own. After `grace` seconds it sends SIGKILL to the group and
    to each descendant that was there when the stop began, then reaps the child. Survival is
    probed on the processes, never inferred from the lead child's exit. Killing the child alone
    would leave such a backend running.
    """

    def __init__(self, argv, grace=STOP_GRACE, **options):
        self.grace = grace
        self.process = subprocess.Popen(argv, start_new_session=True, **options)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop()

    def communicate(self, input=None, timeout=CHILD_TIMEOUT):
        """The child's `(stdout, stderr)`; on a timeout, stop it, sweep, then raise TimeoutExpired."""
        try:
            return self.process.communicate(input, timeout=timeout)
        except subprocess.TimeoutExpired:
            self.stop()
            raise

    def stop(self):
        """Stop the child and everything under it, and reap the child."""
        pid = self.process.pid
        members = _known_descendants(pid)
        # The child leads its group, so the group signal reaches the child too.
        _signal(pid, signal.SIGTERM, group=True)
        deadline = time.monotonic() + self.grace
        while time.monotonic() < deadline:
            if self.process.poll() is not None and not any(map(alive, members)):
                break
            time.sleep(0.05)
        # The group is probed, not the lead child's exit: a member that ignored SIGTERM is swept.
        members += [member for member in _known_descendants(pid) if member not in members]
        _signal(pid, signal.SIGKILL, group=True)
        for member in members:
            _signal(member, signal.SIGKILL)
            _signal(member, signal.SIGKILL, group=True)
        _signal(pid, signal.SIGKILL)
        self.process.wait()
        deadline = time.monotonic() + self.grace
        while any(map(alive, members)) and time.monotonic() < deadline:
            time.sleep(0.05)
        for stream in (self.process.stdin, self.process.stdout, self.process.stderr):
            if stream is not None:
                stream.close()


def run_native(argv, timeout=CHILD_TIMEOUT, grace=STOP_GRACE, **options):
    """`subprocess.run` for a native canon call, with its backend stopped on a timeout."""
    options.setdefault("stdout", subprocess.PIPE)
    options.setdefault("stderr", subprocess.PIPE)
    options.setdefault("text", True)
    with Child(argv, grace=grace, **options) as child:
        out, err = child.communicate(timeout=timeout)
        return subprocess.CompletedProcess(argv, child.process.returncode, out, err)


def git(cwd, *args):
    env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid",
               GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid",
               GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    done = subprocess.run(["git", "-c", "init.defaultBranch=agent-main", *args], cwd=cwd,
                          env=env, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise AssertionError("git %s: %s" % (" ".join(args), done.stderr))
    return done.stdout.rstrip()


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
        path = os.path.join(self.tmp, *parts)
        os.makedirs(path, exist_ok=True)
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
        return {"PATH": path, "HOME": self.tmp, "ORBIT_PLUGIN_STATE": self.state,
                "ORBIT_BIN": self.orbit_bin, "ORBIT_PLUGIN_ROOT": PLUGIN,
                "LC_ALL": "C.UTF-8"}

    def call(self, workspace, tool, request=None):
        """Run the backend once as Orbit does; return its response envelope."""
        envelope = {"schema_version": 1, "tool": "canon." + tool, "input": request or {},
                    "context": {"workspace_root": workspace, "config": self.config,
                                "task_id": None, "job_run_id": None}}
        done = subprocess.run([BACKEND], input=json.dumps(envelope), capture_output=True,
                              text=True, env=self.env(), cwd=workspace,
                              timeout=CHILD_TIMEOUT, check=False)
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
    path = os.path.join(HERE, os.pardir, ".orbit-plugin", "plugin.yaml")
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
