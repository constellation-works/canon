"""Shared helpers for the adapter's tests: the plugin's paths, a fake orbit and fixture repos."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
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

sys.path.insert(0, os.path.join(PLUGIN, "lib"))


def canon_program():
    """The canon binary the integration tests run: CANON_BIN, else the debug build."""
    named = os.environ.get("CANON_BIN")
    if named:
        return os.path.abspath(named)
    built = os.path.join(REPO, "target", "debug", "canon")
    return built if os.path.isfile(built) else shutil.which("canon")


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
