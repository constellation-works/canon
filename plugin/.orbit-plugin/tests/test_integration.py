"""The tools end to end: the backend as Orbit runs it, the real canon and a fake orbit.

Fixtures: a canon (the repository's own two-rule example, plus an adopter entry) committed in a
git repository, and an adopter clone `app` vendored from it at version 1 and pushed to a bare
remote, so `canon status --clones` reads it at origin/agent-main.
"""

import datetime
import errno
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import unittest
from unittest import mock

import support
from canon_orbit import canon_cli, inbox_backend, schema
from canon_orbit.orbit_cli import STDERR_LIMIT
from support import git

CANON = support.canon_program()
ADOPTER = """
[[canon.adopter]]
name = "app"
url = "https://example.invalid/app"
branch = "agent-main"
"""
ADOPT = '[adopt]\ncanon = "https://example.invalid/canon"\nstandards = ["STD-01"]\n'
# The fixture host's password: it must never appear in any output.
PRIVATE_SECRET = "s3cret-canon-reader-pass"
R2_CHANGE = {
    "op": "change", "standard": "STD-01", "expect_version": 1, "rule": "R2",
    "text": "A TODO MUST say what is left in one sentence.",
    "changelog": "R2 becomes a MUST.",
}


def relay_entry(number, *, author="agent", name="intake-test", quote=None, picked_up=False,
                status="active"):
    return {
        "id": "standard-%s" % number,
        "tag": "standard",
        "status": status,
        "project": "canon",
        "author": {"kind": author, "name": name},
        "content": "A rule proposed for the canon.",
        "quote": quote,
        "action": {"picked_up": picked_up, "past_cancel_window": True},
    }


# Skipped only when nothing names a binary; with CANON_BIN set (make orbit-plugin-test) a missing
# one fails.
@unittest.skipUnless(os.environ.get("CANON_BIN") or CANON, "no canon binary: set CANON_BIN")
class Adapter(support.Sandbox):

    def setUp(self):
        super().setUp()
        self.assertTrue(CANON and os.path.isfile(CANON), "no canon binary at %s" % CANON)
        os.symlink(CANON, os.path.join(self.bin_dir, "canon"))
        self.canon_dir = os.path.join(self.tmp, "canon")
        shutil.copytree(support.FIXTURE_CANON, self.canon_dir)
        with open(os.path.join(self.canon_dir, "canon.toml"), "a", encoding="utf-8") as handle:
            handle.write(ADOPTER)
        git(self.canon_dir, "init", "-q")
        # The adopter declares the canon at https://example.invalid/canon; the git configuration
        # in HOME serves that URL from the local canon, so the source a sync confirms its commit
        # on is read without a network.
        self.write(self.tmp, ".gitconfig",
                   '[url "%s"]\n\tinsteadOf = https://example.invalid/canon\n' % self.canon_dir)
        git(self.canon_dir, "add", "-A")
        git(self.canon_dir, "commit", "-qm", "canon")
        self.v1 = git(self.canon_dir, "rev-parse", "HEAD")
        self.clones = self.mkdir("clones")
        self.app = self.mkdir("clones", "app")
        git(self.app, "init", "-q")
        self.write(self.app, "canon.toml", ADOPT)
        self.write(self.app, "AGENTS.md", "# Agents\n")
        self.write(self.app, "src/main.rs", "fn main() {}\n")
        self.canon("sync", "--dir=" + self.app, "--canon=" + self.canon_dir, "--to=" + self.v1)
        git(self.app, "add", "-A")
        git(self.app, "commit", "-qm", "adopt")
        remote = os.path.join(self.tmp, "app.git")
        git(self.tmp, "init", "-q", "--bare", remote)
        git(self.app, "remote", "add", "origin", remote)
        git(self.app, "push", "-q", "origin", "agent-main")
        git(self.app, "fetch", "-q", "origin")
        self.config = {"canon_root": self.canon_dir, "canon_ref": "agent-main",
                       "clones": self.clones, "decision_crew": "owner"}

    def write(self, root, name, text):
        path = os.path.join(root, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as handle:
            handle.write(text)

    def read(self, root, name):
        with open(os.path.join(root, name), encoding="utf-8") as handle:
            return handle.read()

    def canon(self, *args, stdin=None):
        done = subprocess.run([CANON, "--root", os.path.join(self.tmp, "canon-data"), "--json",
                               *args], input=stdin, capture_output=True, text=True, check=False,
                              env=dict(os.environ, HOME=self.tmp))
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout) if done.stdout.strip() else None

    def bump_canon(self):
        """STD-01 goes to version 2 in the canon, committed."""
        self.canon("amend", self.canon_dir, "--input=-", stdin=json.dumps(R2_CHANGE))
        git(self.canon_dir, "add", "-A")
        git(self.canon_dir, "commit", "-qm", "STD-01@2")
        return git(self.canon_dir, "rev-parse", "HEAD")

    def add_task(self, **fields):
        self.load_db()
        task = {"id": "T-%d" % (len(self.db["tasks"]) + 1), "status": "backlog",
                "title": "a task", "description": "", "acceptance_criteria": [], "tags": [],
                "context_files": [], "comments": [], "pilot_notes": []}
        task.update(fields)
        self.db["tasks"].append(task)
        self.save_db()
        return task["id"]

    def task(self, task_id):
        return next(task for task in self.load_db()["tasks"] if task["id"] == task_id)

    # status

    def test_status_reads_the_canon_and_the_adopter_at_its_remote(self):
        out = self.ok(self.app, "status")
        self.assertEqual(out["canon"]["commit"], self.v1)
        [adopter] = out["canon"]["adopters"]
        self.assertEqual(adopter["name"], "app")
        self.assertEqual([(pin["id"], pin["pinned"], pin["current"]) for pin in adopter["pins"]],
                         [("STD-01", 1, 1)])
        self.assertEqual(out["bind_reports"], [])
        self.assertEqual(out["unpublished"], [])

    def test_status_lists_an_adopter_pinned_to_a_commit_not_on_the_canons_origin(self):
        git(self.canon_dir, "update-ref", "refs/remotes/origin/agent-main", self.v1)
        out = self.ok(self.app, "status")
        [adopter] = out["canon"]["adopters"]
        self.assertIs(adopter["published"], True)
        self.assertEqual(out["unpublished"], [])
        # A canon commit never pushed to the canon's origin, synced into the adopter.
        v2 = self.bump_canon()
        self.canon("sync", "--dir=" + self.app, "--canon=" + self.canon_dir, "--to=" + v2)
        git(self.app, "add", "-A")
        git(self.app, "commit", "-qm", "sync an unpushed canon commit")
        git(self.app, "push", "-q", "origin", "agent-main")
        git(self.app, "fetch", "-q", "origin")
        out = self.ok(self.app, "status")
        self.assertEqual(out["unpublished"], [{"name": "app", "commit": v2}])
        self.assertTrue(any("canon.lock pins %s" % v2 in line for line in out["warnings"]),
                        out["warnings"])

    # sync, drift

    def test_sync_rewrites_only_docs_standards_and_agents_and_is_idempotent(self):
        v2 = self.bump_canon()
        out = self.ok(self.app, "sync")
        self.assertEqual(out["sync"]["commit"], v2)
        self.assertTrue(out["check"]["ok"], out["check"])
        self.assertIn("docs/standards/canon.lock", out["changed"])
        self.assertIn("AGENTS.md", out["changed"])
        self.assertIn("`STD-01@2`", self.read(self.app, "AGENTS.md"))
        changed = sorted(line[3:] for line in git(self.app, "status", "--porcelain").splitlines())
        self.assertTrue(all(path == "AGENTS.md" or path.startswith("docs/standards/")
                            for path in changed), changed)
        again = self.ok(self.app, "sync", {"canon_commit": v2})
        self.assertEqual((again["changed"], again["removed"]), ([], []))
        self.assertEqual(os.listdir(os.path.join(self.state, "sync")), [])

    def test_sync_answers_a_lock_of_a_later_format_unsupported_and_writes_nothing(self):
        lock = os.path.join(self.app, "docs", "standards", "canon.lock")
        text = self.read(self.app, "docs/standards/canon.lock")
        self.assertIn("format = 1", text)
        self.write(self.app, "docs/standards/canon.lock", text.replace("format = 1", "format = 3"))
        git(self.app, "commit", "-qam", "a later lock")
        self.bump_canon()
        self.assertEqual(self.refused(self.app, "sync")["code"], "format_unsupported")
        self.assertEqual(git(self.app, "status", "--porcelain"), "")
        self.assertTrue(os.path.isfile(lock))
        self.assertEqual(os.listdir(os.path.join(self.state, "sync")), [])

    def format_two(self, profile):
        """A format 2 canon and an adopter with `profile` and a Rust source, synced natively."""
        source = os.path.join(support.REPO, "crates", "canon-core", "tests", "fixture",
                              "canon-two")
        canon = os.path.join(self.tmp, "canon-two")
        shutil.copytree(source, canon)
        git(canon, "init", "-q")
        git(canon, "add", "-A")
        git(canon, "commit", "-qm", "format two canon")
        with open(os.path.join(self.tmp, ".gitconfig"), "a", encoding="utf-8") as handle:
            handle.write('[url "%s"]\n\tinsteadOf = https://example.invalid/canon-two\n' % canon)
        app = self.mkdir("format-two-app")
        git(app, "init", "-q")
        self.write(app, "canon.toml", '[adopt]\nformat = 2\nprofile = %s\n'
                   'canon = "https://example.invalid/canon-two"\nstandards = ["STD-02"]\n'
                   % json.dumps(profile))
        self.write(app, "AGENTS.md", "# Agents\n")
        self.write(app, "src/main.rs", "fn main() {}\n")
        self.canon("sync", "--dir=" + app, "--canon=" + canon, "--to=agent-main")
        git(app, "add", "-A")
        git(app, "commit", "-qm", "adopt")
        self.config["canon_root"] = canon
        return canon, app

    def test_sync_keeps_a_profile_key_detected_but_not_declared(self):
        canon, app = self.format_two(profile=[])
        line = '# canon effective profile: [rust]'
        self.assertIn(line, self.read(app, "docs/standards/check.sh").splitlines())
        self.write(canon, "README.md", "# A later commit\n")
        git(canon, "commit", "-qam", "a later commit")
        out = self.ok(app, "sync")
        self.assertTrue(out["check"]["ok"], out["check"])
        self.assertIn("docs/standards/canon.lock", out["changed"])
        self.assertIn(line, self.read(app, "docs/standards/check.sh").splitlines())
        self.assertTrue(any(warning.startswith(app + ": ") for warning in out["warnings"]),
                        out["warnings"])
        self.assertNotIn("stage-", "\n".join(out["warnings"]))
        # A native sync at the same commit finds nothing left to change, and no name leaked.
        git(app, "add", "-A")
        git(app, "commit", "-qm", "sync")
        self.canon("sync", "--dir=" + app, "--canon=" + canon, "--to=agent-main")
        self.assertEqual(git(app, "status", "--porcelain", "--untracked-files=all"), "")
        self.assertEqual(self.read(app, "src/main.rs"), "fn main() {}\n")
        self.assertEqual(os.listdir(os.path.join(self.state, "sync")), [])

    def test_sync_refuses_format_two_retirement_without_writing_the_workspace(self):
        canon, app = self.format_two(profile=["rust"])
        self.canon("amend", canon, "--input=-", stdin=json.dumps({
            "op": "retire-standard", "standard": "STD-02", "expect_version": 2,
            "successors": {"R1": ["STD-01 §R3"], "R2": [], "R3": ["CP-4"]},
            "relocated": {"R2": "docs/runbook.md, leaving a TODO"},
            "changelog": "took over a rule of the retired STD-02.",
        }))
        git(canon, "add", "-A")
        git(canon, "commit", "-qm", "retire STD-02")
        self.assertEqual(self.refused(app, "sync")["code"], "declaration_not_granted")
        self.assertEqual(git(app, "status", "--porcelain", "--untracked-files=all"), "")
        self.assertIn('standards = ["STD-02"]', self.read(app, "canon.toml"))
        self.assertEqual(os.listdir(os.path.join(self.state, "sync")), [])
        self.canon("sync", "--dir=" + app, "--canon=" + canon, "--to=agent-main")
        self.assertNotIn('"STD-02"', self.read(app, "canon.toml"))
        self.assertNotEqual(git(app, "status", "--porcelain"), "")

    # Runs one sync as the backend does, but is killed after `count` bytes of AGENTS.md.
    KILLED = """
import json, os, signal, sys
sys.path.insert(0, sys.argv[1])
from canon_orbit import cli, instruction
whole = instruction.write_all
def write_all(handle, text):
    whole(handle, text[:int(sys.argv[2])])
    os.kill(os.getpid(), signal.SIGKILL)
instruction.write_all = write_all
cli.respond("sync", {}, json.loads(sys.argv[3]), {"workspace_root": sys.argv[4]})
"""

    def test_a_sync_killed_in_the_instruction_file_is_finished_by_the_next_one(self):
        """With the real canon, whose block grows and shrinks with a standard's title; the result is
        compared with an undisturbed sync of the same workspace."""
        owner = "".join("Owner line %03d.\n" % line for line in range(40))
        self.write(self.app, "AGENTS.md", self.read(self.app, "AGENTS.md") + "\n" + owner)
        before = self.read(self.app, "AGENTS.md").encode()
        standard = "standards/STD-01-todo-comments/STD-01.md"
        text = self.read(self.canon_dir, standard)
        title = re.search(r"(?m)^title: (.+)$", text).group(1)
        kept = self.mkdir("kept")
        shutil.copytree(self.app, os.path.join(kept, "app"))
        for name, other in (("grows", title + ", and what it says"), ("shrinks", "TODO")):
            self.write(self.canon_dir, standard, text.replace(title, other))
            git(self.canon_dir, "commit", "-qam", name)
            self.assertEqual(self.ok(self.app, "sync")["check"]["ok"], True)
            wanted = self.tree()
            after = wanted["AGENTS.md"]
            self.assertNotEqual(len(after), len(before))
            differs = next(at for at, (one, two) in enumerate(zip(before, after)) if one != two)
            # Inside the block, in the owner's text, and before the cut to length.
            for count in (differs + 3, len(after) - 100, len(after)):
                with self.subTest(name, count=count):
                    shutil.rmtree(self.app)
                    shutil.copytree(os.path.join(kept, "app"), self.app)
                    done = self.run_hosted(
                        [sys.executable, "-B", "-c", self.KILLED,
                         os.path.join(support.PLUGIN, "lib"), str(count), json.dumps(self.config),
                         self.app], cwd=self.app)
                    self.assertEqual(done.returncode, -signal.SIGKILL, done.stderr)
                    size = max(len(before), len(after)) + 1
                    self.assertEqual(self.tree()["AGENTS.md"],
                                     after[:count] + before.ljust(size, b"\0")[count:])
                    out = self.ok(self.app, "sync")
                    self.assertEqual(self.tree(), wanted)
                    self.assertTrue(any("git diff" in line for line in out["warnings"]), out)

    def tree(self):
        """The adopter's files and their bytes, without git's own."""
        found = {}
        for directory, dirs, names in os.walk(self.app):
            dirs[:] = [name for name in dirs if name != ".git"]
            for name in names:
                path = os.path.join(directory, name)
                with open(path, "rb") as handle:
                    found[os.path.relpath(path, self.app)] = handle.read()
        return found

    def test_sync_refuses_a_workspace_that_has_not_adopted(self):
        bare = self.mkdir("bare")
        self.assertEqual(self.refused(bare, "sync")["code"], "not_synced")

    def test_the_canon_commit_a_user_is_told_to_build_has_every_flag_drift_passes(self):
        """Compares with that commit's own help, so the checkout has to hold it."""
        commit = canon_cli.CANON_COMMIT
        known = subprocess.run(["git", "cat-file", "-e", commit + "^{commit}"], cwd=support.REPO,
                               capture_output=True, check=False, timeout=support.CHILD_TIMEOUT)
        if known.returncode != 0:
            missing = "this checkout lacks commit %s (canon_cli.CANON_COMMIT)" % commit
            if os.environ.get("CI"):
                self.fail(missing + "; CI needs the full history")
            self.skipTest(missing + "; fetch the full history to run this test")
        log, program = os.path.join(self.tmp, "argv"), os.path.join(self.bin_dir, "canon")
        os.remove(program)
        with open(program, "w", encoding="utf-8") as handle:
            handle.write("#!/bin/sh\nprintf '%%s\\n' \"$*\" >> '%s'\nexec '%s' \"$@\"\n"
                         % (log, CANON))
        os.chmod(program, 0o755)
        self.bump_canon()
        self.assertEqual(self.ok(self.app, "drift")["action"], "filed")
        passed = set()
        for line in self.read(self.tmp, "argv").splitlines():
            command, *rest = line.split(" --json ", 1)[1].split()
            passed.update((command, word.split("=")[0]) for word in rest if word.startswith("--"))
        self.assertLessEqual({("status", "--adopter"), ("sync", "--to")}, passed)
        for command, flag in sorted(passed):
            with self.subTest(command=command, flag=flag):
                helped = git(support.REPO, "show",
                             "%s:crates/canon/tests/goldens/help/%s.txt" % (commit, command))
                self.assertRegex(helped, r"(?<![\w-])%s(?![\w-])" % flag)

    def test_drift_files_one_task_then_holds_it(self):
        out = self.ok(self.app, "drift")
        self.assertEqual((out["action"], out["behind"]), ("none", []))
        v2 = self.bump_canon()
        out = self.ok(self.app, "drift")
        self.assertEqual(out["action"], "filed")
        self.assertEqual(out["canon_commit"], v2)
        task = self.task(out["task_id"])
        self.assertIn("Target: STD-01@2", task["description"])
        self.assertIn("canon-target:std-01@2", task["tags"])
        self.assertEqual(task["required_tools"], ["canon.sync"])
        self.assertEqual(self.ok(self.app, "drift")["action"], "none")
        self.task(out["task_id"])
        self.load_db()["tasks"][0]["status"] = "in-progress"
        self.save_db()
        self.assertEqual(self.ok(self.app, "drift")["action"], "in_flight")
        self.assertEqual(len(self.load_db()["tasks"]), 1)

    def test_drift_rewrites_an_unstarted_task_only_for_a_newer_read(self):
        """A standard the read does not have was removed, or is not there yet: the commit the task
        was written for tells which."""
        older = self.bump_canon()
        git(self.canon_dir, "commit", "-q", "--allow-empty", "-m", "later")
        newer = git(self.canon_dir, "rev-parse", "HEAD")
        unrelated = git(self.canon_dir, "commit-tree", "-m", "other", newer + "^{tree}")
        one, two = ["canon-target:std-01@2"], ["canon-target:std-01@2", "canon-target:std-09@1"]

        def proof(commit):
            return "canon-proof:%s:%s" % (commit, "0" * 12)

        def drifted(read, task_id):
            self.config["canon_ref"] = read
            out = self.ok(self.app, "drift")
            self.assertEqual(schema.validate(schema.load("drift.response"), out), [])
            self.assertEqual((out["canon_commit"], out["task_id"]), (read, task_id))
            return out["action"], self.task(task_id)

        for name, read, record, expected in (
                ("older, standard absent", older, [*two, proof(newer)], "none"),
                ("older, same target", older, [*one, proof(newer)], "none"),
                ("newer, target ahead", newer, ["canon-target:std-01@3", proof(older)], "none"),
                ("newer, standard removed", newer, [*two, proof(older)], "refreshed"),
                ("unrelated, same target", newer, [*one, proof(unrelated)], "unordered"),
                ("unrelated, standard absent", newer, [*two, proof(unrelated)], "unordered"),
                # Last, since it stays: plain git would now say the two are unrelated.
                ("older, history replaced", older, [*two, proof(newer)], "none")):
            with self.subTest(name):
                if name == "older, history replaced":
                    # A branch of its own keeps the older commit published.
                    git(self.canon_dir, "branch", "older", older)
                    git(self.canon_dir, "replace", "--graft", newer)
                self.load_db()["tasks"] = []
                self.save_db()
                task_id = self.add_task(title="before", description="before",
                                        tags=["standards-sync", *record])
                before = self.task(task_id)
                action, task = drifted(read, task_id)
                self.assertEqual(action, expected)
                if expected == "refreshed":
                    self.assertIn("canon_commit: %s\n" % read, task["description"])
                    self.assertEqual([tag for tag in task["tags"] if "std-" in tag], one)
                    continue
                if expected == "unordered":
                    self.assertEqual(task["tags"].pop(), "canon-order-unknown")
                    [comment] = task.pop("comments")
                    self.assertIn("remove its `canon-proof:` tag", comment["message"])
                    before.pop("comments")
                self.assertEqual(task, before)
                if name != "unrelated, standard absent":
                    continue
                # The next call writes nothing. The way out the comment names rewrites the task.
                marked = self.task(task_id)
                self.assertEqual(drifted(read, task_id), ("unordered", marked))
                self.load_db()["tasks"][0]["tags"].remove(proof(unrelated))
                self.save_db()
                action, task = drifted(read, task_id)
                self.assertEqual(action, "refreshed")
                self.assertIn("canon_commit: %s\n" % read, task["description"])
                self.assertNotIn("canon-order-unknown", task["tags"])
                self.assertEqual(drifted(read, task_id)[0], "none")

    # A private canon: the declared source is served over HTTP with basic credentials only.

    def private_canon(self, credentials):
        """Serve the canon as a private host at the adopter's declared URL; with `credentials`,
        HOME's git configuration answers them through a credential helper, as a host account
        set up by its owner does. Returns the served directory and the server."""
        askpass = os.path.join(self.tmp, "system-askpass")
        self.system_askpass_marker = os.path.join(self.tmp, "system-askpass-called")
        self.write(self.tmp, "system-askpass",
                   '#!/bin/sh\nprintf x >> "%s"\n'
                   'case "$1" in *Username*) printf "canon-reader";; '
                   '*Password*) printf "%s";; esac\n' %
                   (self.system_askpass_marker, PRIVATE_SECRET))
        # If the test subprocess reads system Git config, this helper can authenticate the
        # fixture. The marker also makes an accidental invocation visible in either branch.
        os.chmod(askpass, 0o700)
        self.write(self.tmp, ".gitconfig-system", "[core]\n\taskPass = %s\n" % askpass)
        served = self.mkdir("served")
        git(self.tmp, "clone", "-q", "--bare", self.canon_dir, os.path.join(served, "canon.git"))
        server = support.AuthGitServer(served, "canon-reader", PRIVATE_SECRET)
        server.__enter__()
        self.addCleanup(server.__exit__)
        config = '[url "%s"]\n\tinsteadOf = https://example.invalid/canon\n' % server.url(
            "canon.git")
        # Git accumulates helpers across config scopes. Clear the host list so
        # requests in both cases can use only the credentials the fixture sets.
        config += "[credential]\n\thelper =\n"
        if credentials:
            helper = os.path.join(self.tmp, "credential-helper")
            self.write(self.tmp, "credential-helper",
                       '#!/bin/sh\n[ "$1" = get ] || exit 0\n'
                       'printf "username=canon-reader\\npassword=%s\\n"\n' % PRIVATE_SECRET)
            os.chmod(helper, 0o700)
            config += "\thelper = %s\n" % helper
        self.write(self.tmp, ".gitconfig", config)
        return served, server

    def publish(self, served):
        git(self.canon_dir, "push", "-q", os.path.join(served, "canon.git"), "agent-main")

    def test_drift_without_source_credentials_holds_and_files_nothing(self):
        served, server = self.private_canon(credentials=False)
        self.publish(served)
        v2 = self.bump_canon()
        self.publish(served)
        out = self.ok(self.app, "drift")
        self.assertGreater(server.refused, 0)
        self.assertEqual((out["action"], out["task_id"], out["canon_commit"]), ("held", None, v2))
        hold = out["preflight"]["hold"]
        self.assertFalse(out["preflight"]["ready"])
        self.assertEqual(hold["code"], "canon_source_unreadable")
        self.assertIn("as the account Orbit runs this plugin as", hold["route"])
        self.assertIn("canon.drift again", hold["route"])
        self.assertEqual(self.load_db()["tasks"], [])
        self.assertNotIn("orbit.task.add", [call["tool"] for call in self.calls()])
        self.assertNotIn(PRIVATE_SECRET, json.dumps(out))
        self.assertFalse(os.path.exists(self.system_askpass_marker), "system askpass was invoked")
        self.assertTrue(hold["reason"].startswith(self.app + ": "), hold["reason"])
        self.assertEqual(git(self.app, "status", "--porcelain", "--untracked-files=all"), "")
        self.assertEqual(os.listdir(os.path.join(self.state, "sync")), [])
        preflight = self.ok(self.app, "sync", {"preflight": True, "canon_commit": v2})
        self.assertEqual(preflight["preflight"]["hold"]["code"], "canon_source_unreadable")
        self.assertEqual(schema.validate(schema.load("sync.response"), preflight), [])

    def test_a_credentialed_source_proves_the_exact_commit_then_vendors_it(self):
        served, server = self.private_canon(credentials=True)
        self.publish(served)
        v2 = self.bump_canon()
        self.publish(served)
        preflight = self.ok(self.app, "sync", {"preflight": True, "canon_commit": v2})
        self.assertGreater(server.refused, 0)
        self.assertEqual(schema.validate(schema.load("sync.response"), preflight), [])
        record = preflight["preflight"]
        self.assertEqual((record["ready"], record["commit"], record["hold"]), (True, v2, None))
        self.assertEqual(record["url"], "https://example.invalid/canon")
        self.assertFalse(os.path.exists(self.system_askpass_marker), "system askpass was invoked")
        self.assertIn("docs/standards/canon.lock", record["changed"])
        self.assertEqual(git(self.app, "status", "--porcelain", "--untracked-files=all"), "")
        drifted = self.ok(self.app, "drift")
        self.assertEqual(schema.validate(schema.load("drift.response"), drifted), [])
        self.assertEqual((drifted["action"], drifted["preflight"]["commit"]), ("filed", v2))
        task = self.task(drifted["task_id"])
        self.assertIn("Source proof: canon.sync preflight read %s from "
                      "https://example.invalid/canon" % v2, task["description"])
        self.assertEqual(self.ok(self.app, "drift")["action"], "none")
        synced = self.ok(self.app, "sync", {"canon_commit": v2})
        self.assertEqual(synced["sync"]["commit"], v2)
        self.assertTrue(synced["check"]["ok"], synced["check"])
        self.assertIn('commit = "%s"' % v2, self.read(self.app, "docs/standards/canon.lock"))
        self.assertIn("`STD-01@2`", self.read(self.app, "AGENTS.md"))

    def test_with_mirrors_the_last_fetch_confirms_the_commit_and_no_source_is_asked(self):
        served, server = self.private_canon(credentials=True)
        self.publish(served)
        self.config["canon_mirrors"] = self.mkdir("canon-data", "canons")

        def held(commit, code):
            record = self.ok(self.app, "sync", {"preflight": True, "canon_commit": commit})
            self.assertEqual(schema.validate(schema.load("sync.response"), record), [])
            hold = record["preflight"]["hold"]
            self.assertEqual(hold["code"], code, hold)
            self.assertIn("canon fetch", hold["route"])
            self.assertEqual(self.refused(self.app, "sync", {"canon_commit": commit})["code"], code)
            self.assertEqual(git(self.app, "status", "--porcelain", "--untracked-files=all"), "")

        first = git(self.canon_dir, "rev-parse", "HEAD")
        held(first, "canon_not_fetched")
        v2 = self.bump_canon()
        self.publish(served)
        self.canon("fetch", "--dir", self.app)
        # Only the host's own fetch asked the source; from here on it cannot be reached.
        refused = server.refused
        os.rename(served, served + "-away")
        ready = self.ok(self.app, "sync", {"preflight": True, "canon_commit": v2})["preflight"]
        self.assertEqual((ready["ready"], ready["commit"], ready["hold"]), (True, v2, None))
        self.assertRegex(ready["fetched"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
        drifted = self.ok(self.app, "drift")
        self.assertEqual(drifted["action"], "filed")
        self.assertIn("as of the canon fetch of %s" % ready["fetched"],
                      self.task(drifted["task_id"])["description"])
        self.write(self.canon_dir, "NOTES.md", "local\n")
        git(self.canon_dir, "add", "-A")
        git(self.canon_dir, "commit", "-qm", "local")
        local = git(self.canon_dir, "rev-parse", "HEAD")
        git(self.canon_dir, "update-ref", "refs/remotes/origin/agent-main", local)
        held(local, "canon_commit_not_fetched")
        synced = self.ok(self.app, "sync", {"canon_commit": v2})
        self.assertEqual((synced["sync"]["commit"], synced["sync"]["fetched"]),
                         (v2, ready["fetched"]))
        self.assertTrue(synced["check"]["ok"], synced["check"])
        self.assertEqual(server.refused, refused)

    def test_a_commit_not_on_the_private_source_is_held_before_any_write(self):
        served, _ = self.private_canon(credentials=True)
        self.publish(served)
        local = self.bump_canon()
        out = self.ok(self.app, "drift")
        self.assertEqual(out["action"], "held")
        self.assertEqual(out["preflight"]["hold"]["code"], "canon_commit_unpublished")
        self.assertIn(local, out["preflight"]["hold"]["route"])
        self.assertEqual(self.load_db()["tasks"], [])
        self.publish(served)
        self.assertEqual(self.ok(self.app, "drift")["action"], "filed")

    def test_a_held_preflight_holds_the_unstarted_task_and_a_ready_one_releases_it(self):
        served, _ = self.private_canon(credentials=True)
        self.publish(served)
        self.bump_canon()
        self.publish(served)
        task_id = self.ok(self.app, "drift")["task_id"]
        before = self.task(task_id)["description"]
        git(self.canon_dir, "commit", "-q", "--allow-empty", "-m", "local only")
        local = git(self.canon_dir, "rev-parse", "HEAD")
        held = self.ok(self.app, "drift")
        self.assertEqual(schema.validate(schema.load("drift.response"), held), [])
        self.assertEqual((held["action"], held["task_id"]), ("held", task_id))
        self.assertEqual(held["preflight"]["hold"]["code"], "canon_commit_unpublished")
        task = self.task(task_id)
        self.assertIn("(canon_commit_unpublished)", task["hold"]["reason"])
        self.assertIn("no-drain", task["tags"])
        self.assertIn("canon-preflight-hold", task["tags"])
        self.assertEqual(task["description"], before)
        self.publish(served)
        released = self.ok(self.app, "drift")
        self.assertEqual((released["action"], released["canon_commit"], released["task_id"]),
                         ("refreshed", local, task_id))
        task = self.task(task_id)
        self.assertIsNone(task.get("hold"))
        self.assertNotIn("no-drain", task["tags"])
        self.assertNotIn("canon-preflight-hold", task["tags"])
        self.assertIn("canon_commit: %s\n" % local, task["description"])
        self.assertIn("Source proof: canon.sync preflight read %s" % local, task["description"])
        self.assertEqual(self.ok(self.app, "drift")["action"], "none")

    def test_drift_refuses_a_workspace_that_is_not_an_adopter(self):
        other = self.mkdir("other")
        self.assertEqual(self.refused(other, "drift")["code"], "workspace_not_an_adopter")

    def test_drift_filters_status_to_the_calling_adopter_only(self):
        # Declare a sibling adopter with an unsupported format so a full scan
        # would read and warn on it; also declare a symlinked adopter.
        with open(os.path.join(self.canon_dir, "canon.toml"), "a", encoding="utf-8") as handle:
            handle.write('\n[[canon.adopter]]\nname = "sibling"\n'
                         'url = "https://example.invalid/sibling"\nbranch = "agent-main"\n'
                         '\n[[canon.adopter]]\nname = "linked"\n'
                         'url = "https://example.invalid/linked"\nbranch = "agent-main"\n')
        git(self.canon_dir, "add", "canon.toml")
        git(self.canon_dir, "commit", "-qm", "add sibling and linked adopters")
        sibling = self.mkdir("clones", "sibling")
        git(sibling, "init", "-q")
        self.write(sibling, "canon.toml", '[adopt]\nformat = 3\ncanon = "u"\nstandards = []\n')
        git(sibling, "add", "-A")
        git(sibling, "commit", "-qm", "unsupported sibling")
        git(sibling, "update-ref", "refs/remotes/origin/agent-main", "HEAD")

        linked_target = self.mkdir("elsewhere-repo")
        git(linked_target, "init", "-q")
        self.write(linked_target, "canon.toml", ADOPT)
        self.write(linked_target, "AGENTS.md", "# Agents\n")
        self.canon("sync", "--dir=" + linked_target, "--canon=" + self.canon_dir,
                   "--to=" + self.v1)
        git(linked_target, "add", "-A")
        git(linked_target, "commit", "-qm", "adopt linked")
        git(linked_target, "update-ref", "refs/remotes/origin/agent-main", "HEAD")
        os.symlink(linked_target, os.path.join(self.clones, "linked"))

        # Record the exact argv of each `canon status` invocation.
        log = os.path.join(self.tmp, "status-calls.jsonl")
        wrapper = os.path.join(self.bin_dir, "canon")
        os.remove(wrapper)
        self.write(self.bin_dir, "canon", """#!/bin/sh
python3 -I -c 'import json, sys; print(json.dumps(sys.argv[1:]))' "$@" >> '%s'
exec '%s' "$@"
""" % (log, CANON))
        os.chmod(wrapper, 0o755)

        out = self.ok(self.app, "drift")
        self.assertEqual((out["adopter"], out["action"]), ("app", "none"))
        linked_out = self.ok(linked_target, "drift")
        self.assertEqual((linked_out["adopter"], linked_out["action"]), ("linked", "none"))
        undeclared = self.mkdir("clones", "undeclared")
        undeclared_err = self.refused(undeclared, "drift")
        self.assertEqual(undeclared_err["code"], "workspace_not_an_adopter")
        self.assertIn("(adopters: app, sibling, linked)", undeclared_err["message"])
        self.assertNotIn("adopters: none", undeclared_err["message"])
        outside = self.mkdir("outside")
        outside_err = self.refused(outside, "drift")
        self.assertEqual(outside_err["code"], "workspace_not_an_adopter")
        self.assertIn("(adopters: app, sibling, linked)", outside_err["message"])

        with open(log, encoding="utf-8") as handle:
            calls = [json.loads(line) for line in handle if line.strip()]
        status_calls = [argv for argv in calls if "status" in argv]
        self.assertEqual(len(status_calls), 5, status_calls)
        self.assertIn("--adopter=app", status_calls[0])
        self.assertIn("--clones=" + self.clones, status_calls[0])
        self.assertNotIn("--adopter=sibling", status_calls[0])
        self.assertIn("--adopter=linked", status_calls[1])
        self.assertIn("--clones=" + self.clones, status_calls[1])
        self.assertIn("--adopter=undeclared", status_calls[2])
        self.assertIn("--clones=" + self.clones, status_calls[2])
        self.assertFalse(any(arg.startswith(("--clones", "--adopter"))
                             for arg in status_calls[3]),
                         status_calls[3])
        self.assertFalse(any(arg.startswith(("--clones", "--adopter"))
                             for arg in status_calls[4]),
                         status_calls[4])

    # gap, misses

    def test_a_gap_is_kept_as_a_friction_canon_reads_back(self):
        out = self.ok(self.app, "gap", {"rule": "new", "text": "Nothing covers FIXME."})
        [friction] = self.load_db()["frictions"]
        self.assertEqual(out["item"]["id"], friction["canonical_id"])
        self.assertIn("canoninbox v1", friction["body"])
        listed = self.canon_inbox("list")
        self.assertEqual([item["id"] for item in listed["items"]], [friction["canonical_id"]])
        shown = self.canon_inbox("show", friction["canonical_id"])
        self.assertEqual((shown["id"], shown["text"]),
                         (friction["canonical_id"], "Nothing covers FIXME."))
        resolved = self.canon_inbox("resolve", friction["canonical_id"], "--rejected",
                                    "covered by the test")
        self.assertEqual((resolved["id"], resolved["state"]),
                         (friction["canonical_id"], "rejected"))
        self.assertEqual(self.load_db()["frictions"][0]["status"], "resolved")

    def test_a_long_first_sentence_files_a_bounded_title_and_the_whole_text(self):
        text = ("Orbit's friction title has a clear cutoff before " + "unbroken" * 12
                + ". A second sentence follows it.")
        self.ok(self.app, "gap", {"rule": "new", "text": text})
        [friction] = self.load_db()["frictions"]
        self.assertEqual(friction["title"],
                         "[canon] gap new: Orbit's friction title has a clear cutoff before…")
        self.assertLessEqual(len(friction["title"]), 120)
        self.assertIn(text, friction["body"])
        self.assertEqual(self.canon_inbox("show", friction["canonical_id"])["text"], text)

    def test_without_a_host_route_every_callback_still_works_and_nothing_takes_its_number(self):
        # An Orbit before 0.62.0. The adapter calls orbit itself for a miss, and canon's inbox
        # backend calls it to file the item; the fake refuses either if descriptor 4 is open.
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        self.db["host_route"] = False
        self.save_db()
        out = self.ok(self.app, "gap", {"rule": "STD-01@1 §R2", "text": "left a bare TODO",
                                        "miss": {"task_id": task_id}})
        self.assertTrue(out["item"]["id"])
        self.assertEqual({call["tool"] for call in self.calls()} & {"orbit.friction",
                                                                    "orbit.task.update"},
                         {"orbit.friction", "orbit.task.update"})

    def test_only_canon_commands_that_reach_the_inbox_get_the_host_descriptors(self):
        # A wrapper in canon's place notes each call and which of 3 and 4 it holds.
        log = os.path.join(self.tmp, "canon-calls")
        wrapper = os.path.join(self.bin_dir, "canon")
        os.remove(wrapper)
        self.write(self.bin_dir, "canon", """#!/bin/sh
held=
for fd in 3 4; do if [ -e /dev/fd/$fd ]; then held=$held$fd; fi; done
item=
for arg in "$@"; do case $arg in --item=*) item=" --item" ;; esac; done
echo "$4$item:$held" >> '%s'
exec '%s' "$@"
""" % (log, CANON))
        os.chmod(wrapper, 0o755)
        self.bump_canon()
        self.ok(self.app, "sync")
        self.ok(self.app, "gap", {"rule": "new", "text": "No rule covers this."})
        self.ok(self.canon_dir, "intake")
        self.ok(self.canon_dir, "status")
        self.refused(self.canon_dir, "amend", {"change": R2_CHANGE})
        self.refused(self.canon_dir, "amend", {"item": "FR-9999"})
        with open(log, encoding="utf-8") as handle:
            calls = set(handle.read().split("\n")) - {""}
        self.assertEqual(calls, {"sync:", "check:", "amend:", "amend --item:34",
                                 "gap:34", "inbox:34", "status:34"})

    def file_gap(self, text):
        """`canon gap` through the adapter's data directory; the finished process."""
        data = os.path.join(self.state, "data")
        canon_cli.prepare_data_root(data)
        return self.run_hosted([CANON, "--root", data, "--json", "gap", self.app,
                                "--rule=new", "--text=" + text], cwd=self.app)

    def test_a_retried_add_after_a_lost_reply_returns_the_first_friction(self):
        # Orbit stores the friction, then the first reply is lost: canon cannot tell, and files
        # the same gap again with the same add key.
        self.load_db()["lose_friction_replies"] = 1
        self.save_db()
        first = self.file_gap("Nothing covers FIXME.")
        self.assertNotEqual(first.returncode, 0, first.stdout)
        [stored] = self.load_db()["frictions"]
        retry = self.file_gap("Nothing covers FIXME.")
        self.assertEqual(retry.returncode, 0, retry.stderr)
        self.assertEqual(json.loads(retry.stdout)["id"], stored["canonical_id"])
        self.assertEqual(self.load_db()["frictions"], [stored])
        self.assertEqual([item["id"] for item in self.canon_inbox("list")["items"]],
                         [stored["canonical_id"]])
        # A different gap is a different key and is filed beside it.
        other = self.file_gap("Nothing covers TODO.")
        self.assertEqual(other.returncode, 0, other.stderr)
        self.assertEqual(len(self.load_db()["frictions"]), 2)

    def lose_first_reply(self, text):
        """Orbit stores the friction and drops the reply: canon cannot tell, and exits non-zero."""
        self.load_db()["lose_friction_replies"] = 1
        self.save_db()
        first = self.file_gap(text)
        self.assertNotEqual(first.returncode, 0, first.stdout)
        [stored] = self.load_db()["frictions"]
        return stored

    def assert_retry_returns(self, text, stored):
        retry = self.file_gap(text)
        self.assertEqual(retry.returncode, 0, retry.stderr)
        self.assertEqual(json.loads(retry.stdout)["id"], stored["canonical_id"])
        self.assertEqual(len(self.load_db()["frictions"]), 1)

    def test_a_retried_add_after_the_friction_was_drafted_returns_its_id(self):
        text = "Nothing covers FIXME."
        stored = self.lose_first_reply(text)
        draft = os.path.join(self.tmp, "draft.json")
        with open(draft, "w", encoding="utf-8") as handle:
            json.dump(R2_CHANGE, handle)
        drafted = self.canon_inbox("draft", stored["canonical_id"], "--input", draft)
        self.assertEqual(drafted["state"], "drafted")
        self.assertIn("Add key:", self.load_db()["frictions"][0]["body"])
        self.assert_retry_returns(text, stored)
        self.assertEqual(self.canon_inbox("show", stored["canonical_id"])["state"], "drafted")

    def test_a_retried_add_after_the_friction_was_resolved_returns_its_id(self):
        text = "Nothing covers FIXME."
        stored = self.lose_first_reply(text)
        resolved = self.canon_inbox("resolve", stored["canonical_id"], "--rejected",
                                    "already covered")
        self.assertEqual(resolved["state"], "rejected")
        self.assertIn("Add key:", self.load_db()["frictions"][0]["body"])
        self.assert_retry_returns(text, stored)
        self.assertEqual(self.canon_inbox("show", stored["canonical_id"])["state"], "rejected")

    def test_a_request_without_a_key_files_each_time_and_an_unkeyed_friction_reads(self):
        item = {"canon": "example", "kind": "gap", "rule": "new", "repo": "app", "at": "T-1",
                "text": "Unkeyed.", "state": "open", "updated": "t1", "filed": "t0"}
        for _ in range(2):
            self.assertIn("item", self.backend_call({"protocol": 1, "op": "add", "item": item}))
        listed = self.backend_call({"protocol": 1, "op": "list"})
        self.assertEqual([entry["id"] for entry in listed["items"]], ["FR-0001", "FR-0002"])
        self.assertNotIn("Add key:", self.load_db()["frictions"][0]["body"])

    def backend_call(self, request):
        done = self.run_hosted([support.BACKEND, "inbox-backend"], input=json.dumps(request),
                               cwd=self.app)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_a_quoted_block_in_the_text_round_trips_through_list_and_show(self):
        text = ("A quoted example of an inbox record:\n\n"
                "canoninbox v1\n```json\n{\"id\": \"FR-9999\", \"kind\": \"gap\"}\n```\n\n"
                "The text ends here.")
        self.ok(self.app, "gap", {"rule": "new", "text": text})
        [friction] = self.load_db()["frictions"]
        listed = self.canon_inbox("list")
        self.assertEqual([item["id"] for item in listed["items"]], [friction["canonical_id"]])
        self.assertEqual(listed["bad"], [])
        shown = self.canon_inbox("show", friction["canonical_id"])
        self.assertEqual((shown["id"], shown["text"]), (friction["canonical_id"], text))

    def test_a_friction_whose_final_block_does_not_read_is_a_bad_item(self):
        # The text quotes a whole readable item; the block at the end, the authoritative one, does
        # not read. The quoted item is complete, so canon would take it if the parser picked it.
        quoted = inbox_backend.body({
            "canon": "example", "kind": "gap", "rule": "new", "repo": "app", "at": "T-1",
            "text": "Quoted.", "state": "open", "updated": "2026-12-08T10:00:00Z",
            "filed": "2026-12-08T10:00:00Z"})
        body = ("Filed by hand, quoting an item:\n\n" + quoted
                + "\ncanoninbox v1\n```json\n{\"kind\": \n```\n")
        self.load_db()["frictions"].append({
            "id": "fr-1", "canonical_id": "FR-0001", "title": "[canon] gap new: Filed by hand.",
            "body": body, "tags": ["standards"], "status": "open"})
        self.save_db()
        # No gap has run here, so the data directory must name the adapter's inbox backend first.
        canon_cli.prepare_data_root(os.path.join(self.state, "data"))
        listed = self.canon_inbox("list")
        self.assertEqual(listed["items"], [])
        self.assertEqual([entry["id"] for entry in listed["bad"]], ["FR-0001"])

    def test_an_oversized_rule_reference_files_a_bounded_title_and_the_whole_rule(self):
        # The tool schema caps `rule` at 64 characters; native canon takes the id as it is, so
        # this calls `canon gap` the way the adapter does, with the adapter's data directory.
        rule = "STD-%s@1 §R2" % ("1" * 120)
        data = os.path.join(self.state, "data")
        canon_cli.prepare_data_root(data)
        # The child runs under the fixture's timeout, so a stalled canon fails this test instead of
        # holding the suite until the job timeout. A timeout stops canon with SIGTERM first, so
        # its supervisor sweeps the inbox backend it started in a group of its own.
        with support.as_host([CANON, "--root", data, "--json", "gap", self.app,
                              "--rule=" + rule, "--text=Nothing covers this rule."]
                             ) as (argv, fds):
            done = support.run_native(argv, env=self.env(), cwd=self.app, pass_fds=fds)
        self.assertEqual(done.returncode, 0, done.stderr)
        [friction] = self.load_db()["frictions"]
        self.assertEqual(friction["title"], "[canon] gap…")
        self.assertIn(rule, friction["body"])
        self.assertIn("Nothing covers this rule.", friction["body"])
        shown = self.canon_inbox("show", friction["canonical_id"])
        self.assertEqual(shown["rule"], rule)
        # The item reads back whole: the adapter stores and echoes the times canon sent.
        for field in ("filed", "updated"):
            self.assertRegex(shown[field], r"^\d{4}-\d\d-\d\dT")
        listed = self.canon_inbox("list", "--all")
        self.assertEqual([item["id"] for item in listed["items"]], [friction["canonical_id"]])
        self.assertEqual(listed["bad"], [])

    def test_the_fake_orbit_refuses_a_friction_title_past_the_limit(self):
        # The parent carries a Python startup override that would break the fake's interpreter if a
        # child inherited it, so both calls run with the fixture environment and a finite deadline.
        startup = {"PYTHONHOME": os.path.join(self.tmp, "no-python-home")}
        request = os.path.join(self.tmp, "friction.json")
        with open(request, "w", encoding="utf-8") as handle:
            json.dump({"action": "add", "title": "t" * 120, "body": "b", "tags": []}, handle)
        with mock.patch.dict(os.environ, startup):
            accepted = self.run_hosted([self.orbit_bin, "tool", "run", "orbit.friction",
                                        "--input-file", request])
        self.assertEqual(accepted.returncode, 0, accepted.stderr)
        [friction] = self.load_db()["frictions"]
        self.assertEqual(len(friction["title"]), 120)

        with open(request, "w", encoding="utf-8") as handle:
            json.dump({"action": "add", "title": "t" * 121, "body": "b", "tags": []}, handle)
        with mock.patch.dict(os.environ, startup):
            done = self.run_hosted([self.orbit_bin, "tool", "run", "orbit.friction",
                                    "--input-file", request])
        self.assertEqual(done.returncode, 1, done.stderr)
        self.assertIn("must be at most 120 characters, got 121", done.stderr)
        self.assertEqual(self.load_db()["frictions"], [friction])

    def canon_inbox(self, *args):
        """canon's own view of the adapter's inbox, through the adapter's data directory."""
        done = self.run_hosted([CANON, "--root", os.path.join(self.state, "data"), "--json",
                                "inbox", *args], cwd=self.app)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_a_miss_is_filed_and_bound_once(self):
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        request = {"rule": "STD-01@1 §R2", "text": "left a bare TODO",
                   "miss": {"task_id": task_id}}
        out = self.ok(self.app, "gap", request)
        self.assertEqual(out["item"]["kind"], "miss")
        self.assertIn("§R2 (review)", self.task(task_id)["comments"][-1]["message"])
        self.assertEqual(self.refused(self.app, "gap", request)["code"], "already_recorded")
        self.assertEqual(len(self.load_db()["frictions"]), 1)

    @unittest.skipIf(os.geteuid() == 0, "root writes through permissions")
    def test_a_lock_file_that_cannot_be_opened_is_a_typed_refusal_in_every_tool(self):
        """Guards the shared lock's answer (STD-04 §R25): the state path can hold a credential."""
        token = "ghp_" + "A" * 20
        self.state = self.mkdir("state-" + token)
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        miss = {"rule": "STD-01@1 §R2", "text": "x", "miss": {"task_id": task_id}}
        locks = self.mkdir("state-" + token, "locks")
        os.chmod(locks, 0o500)
        self.addCleanup(os.chmod, locks, 0o700)
        for tool, name, workspace, request in (
                ("sync", "sync", self.app, {}), ("drift", "drift", self.app, {}),
                ("misses", "misses", self.app, {}), ("gap", "bind", self.app, miss),
                ("intake", "intake", self.canon_dir, {})):
            with self.subTest(tool):
                error = self.refused(workspace, tool, request)
                self.assertEqual((error["code"], error["retryable"]), ("io_failed", False))
                self.assertEqual((error["detail"]["errno"], error["detail"]["code"]),
                                 (errno.EACCES, "EACCES"))
                self.assertIn("state-***/locks/%s-" % name, error["message"])
                self.assertNotIn(token, json.dumps(error))
        record = self.ok(self.app, "sync", {"preflight": True})["preflight"]
        self.assertEqual((record["ready"], record["hold"]["code"]), (False, "io_failed"))
        self.assertIn("check ownership and permissions", record["hold"]["route"])
        self.assertNotIn(token, json.dumps(record))
        self.assertEqual(self.load_db()["frictions"], [])

    def test_misses_files_each_not_cited_finding(self):
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        self.db["artifacts"]["%s/review-report.json" % task_id] = json.dumps({
            "attempt_id": "a1", "findings": [
                {"id": "f1", "summary": "STD-01 §R1 (not cited): a TODO names nothing",
                 "paths": ["src/main.rs"]},
                {"id": "f2", "summary": "unrelated"}]})
        self.save_db()
        out = self.ok(self.app, "misses", {})
        self.assertEqual(len(out["filed"]), 1, out)
        again = self.ok(self.app, "misses", {"task_id": task_id})
        self.assertEqual(again["filed"], [])
        self.assertEqual(len(self.load_db()["frictions"]), 1)

    def test_misses_ignores_missing_report_in_single_and_sweep(self):
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        self.save_db()
        for request in ({"task_id": task_id}, {}):
            out = self.ok(self.app, "misses", request)
            self.assertEqual((out["reports"], out["filed"], out["failed"]), (0, [], []))

    def test_misses_refuses_only_a_report_that_is_not_one(self):
        """Orbit reads a report whose `findings` is missing or null as one with no findings."""
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        for report, valid in (
                ({}, True), ({"findings": None}, True), ({"findings": []}, True),
                ([], False), (None, False), ("report", False),
                ({"findings": 7}, False), ({"findings": "STD-01 §R1 (not cited)"}, False),
                ({"findings": {}}, False), ({"findings": False}, False)):
            self.load_db()["artifacts"][task_id + "/review-report.json"] = json.dumps(report)
            self.save_db()
            with self.subTest(report=report, mode="single"):
                if valid:
                    out = self.ok(self.app, "misses", {"task_id": task_id})
                    self.assertEqual((out["reports"], out["filed"]), (1, []))
                else:
                    error = self.refused(self.app, "misses", {"task_id": task_id})
                    self.assertEqual(error["code"], "review_report_invalid")
            with self.subTest(report=report, mode="sweep"):
                if valid:
                    out = self.ok(self.app, "misses", {})
                    self.assertEqual((out["reports"], out["failed"]), (1, []))
                else:
                    error = self.refused(self.app, "misses", {})
                    self.assertEqual(error["code"], "misses_incomplete")
                    self.assertEqual([(row["task_id"], row["code"])
                                      for row in error["detail"]["failed"]],
                                     [(task_id, "review_report_invalid")])

    def test_misses_isolates_malformed_reports_and_processes_later_sweep_tasks(self):
        """The malformed reports alone are as many as the limit, which counts filings only."""
        malformed_object, malformed_findings, valid, absent = (
            self.add_task(status="review", context_files=["file:src/main.rs"]) for _ in range(4))
        self.db["artifacts"].update({
            malformed_object + "/review-report.json": json.dumps([]),
            malformed_findings + "/review-report.json": json.dumps({"findings": 7}),
            valid + "/review-report.json": json.dumps({"findings": [
                {"id": "f1", "summary": "STD-01 §%s (not cited)" % rule}
                for rule in ("R1", "R2", "R3")]}),
        })
        self.save_db()

        error = self.refused(self.app, "misses", {"limit": 2})
        self.assertEqual(error["code"], "misses_incomplete")
        detail = error["detail"]
        self.assertEqual(detail["reports"], 1)
        self.assertEqual([(row["task_id"], row["code"]) for row in detail["failed"]],
                         [(malformed_object, "review_report_invalid"),
                          (malformed_findings, "review_report_invalid")])
        self.assertEqual([(row["task_id"], row["rule"]) for row in detail["filed"]],
                         [(valid, "R1"), (valid, "R2")])
        self.assertEqual([(row["task_id"], row["rule"]) for row in detail["waiting"]],
                         [(valid, "R3")])
        self.assertEqual(len(self.load_db()["frictions"]), 2)
        self.assertNotIn(absent, json.dumps(detail))

    def test_misses_files_a_finding_whose_other_fields_are_odd(self):
        """Each of these stopped the sweep before the tasks after it, or named its path wrongly."""
        rows = (({"paths": 7}, "finding f1): STD-01"),
                ({"paths": {"src/main.rs": 1}}, "finding f1): STD-01"),
                ({"paths": "src/main.rs"}, "finding f1: src/main.rs): STD-01"),
                ({"paths": ["src/main.rs", 7]}, "finding f1: src/main.rs): STD-01"),
                ({"id": "f\0x"}, "finding f?x): STD-01"),
                ({"summary": "STD-01 §R1 (not cited) \ud800"}, "(not cited) ?"))
        for fields, _ in rows:
            task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
            self.db["artifacts"][task_id + "/review-report.json"] = json.dumps({"findings": [
                dict({"id": "f1", "summary": "STD-01 §R1 (not cited)"}, **fields)]})
            self.save_db()
        out = self.ok(self.app, "misses", {})
        self.assertEqual(len(out["filed"]), len(rows))
        for (fields, text), friction in zip(rows, self.load_db()["frictions"]):
            with self.subTest(fields=fields):
                self.assertIn(text, friction["body"])

    def long_artifact_warning(self):
        """A tracing line longer than the stderr excerpt `Orbit.call` keeps."""
        return ("2026-12-09T04:18:03.163449Z  WARN orbit.core.actor: "
                + ("x" * STDERR_LIMIT) + "\n")

    def test_misses_skips_an_absent_report_behind_a_long_warning(self):
        # The excerpt is the warning's head, so absence has to come from the message.
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        warning = self.long_artifact_warning()
        legacy = "not_found: artifact review-report.json of %s" % task_id
        for preamble, message, indent in (
            (warning, None, None),
            (warning, legacy, None),
            (warning + "error: " + legacy + "\n", False, None),
            ("", None, 2),
            (warning, None, 2),
        ):
            self.load_db()
            self.db.update(artifact_preamble=preamble, artifact_message=message,
                           artifact_indent=indent)
            self.save_db()
            for request in ({"task_id": task_id}, {}):
                out = self.ok(self.app, "misses", request)
                self.assertEqual((out["reports"], out["filed"], out["failed"]), (0, [], []),
                                 (message, indent))

    def test_misses_fails_when_the_refusal_is_not_the_absent_report(self):
        # Only the final refusal decides. A warning that names the missing report, or another
        # refusal that quotes it or names another artifact, must not skip the task.
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        current = "task artifact not found: %s/review-report.json"
        legacy = "not_found: artifact review-report.json of %s"
        log = "2026-12-09T04:18:03.163449Z  WARN orbit.core.task: retrying: "
        warnings = [log + text % task_id + "\n" for text in (current, legacy)]
        denied = "permission denied: artifact get"
        long_warning = self.long_artifact_warning()
        for name, preamble, message, indent in (
            ("current warning", warnings[0], denied, None),
            ("legacy warning", warnings[1], denied, None),
            ("plain refusal", warnings[0] + "error: " + denied + "\n", False, None),
            ("no refusal", warnings[0], False, None),
            ("current quoted", "", "gave up after: " + current % task_id, None),
            ("legacy quoted", "", "gave up after: " + legacy % task_id, None),
            ("current, longer path", "", current % task_id + ".old", None),
            ("legacy, longer task id", "", legacy % (task_id + "0"), None),
            ("compact paren artifact", "", current % task_id + " (archived).json; absent", None),
            ("compact paren end", "", current % task_id + " (archived)", None),
            ("multiline paren artifact", "", current % task_id + " (archived).json; absent", 2),
            ("multiline paren end", "", current % task_id + " (archived)", 2),
            ("multiline paren long warning", long_warning,
             current % task_id + " (archived).json; absent", 2),
            ("plain paren artifact",
             "error: " + current % task_id + " (archived).json\n", False, None),
            ("plain paren end",
             "error: " + current % task_id + " (archived)\n", False, None),
        ):
            self.load_db()
            self.db.update(artifact_preamble=preamble, artifact_message=message,
                           artifact_indent=indent)
            self.save_db()
            with self.subTest(name, mode="single"):
                error = self.refused(self.app, "misses", {"task_id": task_id})
                self.assertEqual(error["code"], "orbit_callback_failed")
            with self.subTest(name, mode="sweep"):
                sweep = self.refused(self.app, "misses", {})
                self.assertEqual(sweep["code"], "misses_incomplete")
                [failed] = sweep["detail"]["failed"]
                self.assertEqual((failed["task_id"], failed["code"]),
                                 (task_id, "orbit_callback_failed"))

    def test_an_unrelated_callback_failure_stays_bounded_and_fails(self):
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        self.load_db()
        self.db["artifact_preamble"] = self.long_artifact_warning()
        self.db["artifact_message"] = "permission denied: artifact get"
        self.save_db()
        error = self.refused(self.app, "misses", {"task_id": task_id})
        self.assertEqual(error["code"], "orbit_callback_failed")
        self.assertIn("permission denied: artifact get", error["message"])
        diagnostic = error["detail"]["stderr"]
        self.assertEqual(len(diagnostic), STDERR_LIMIT)
        self.assertNotIn("permission denied", diagnostic)
        sweep = self.refused(self.app, "misses", {})
        self.assertEqual(sweep["code"], "misses_incomplete")
        [failed] = sweep["detail"]["failed"]
        self.assertEqual((failed["task_id"], failed["code"]), (task_id, "orbit_callback_failed"))

    # intake, amend

    def relay(self, name="spool"):
        spool = self.mkdir(name)
        self.config.update(scribe_source="relay", scribe_root=spool,
                           scribe_program=os.path.join(self.bin_dir, "absent-scribe"))
        self.write(spool, "relay.json", json.dumps({
            "format": 1, "ssh_host": "scribe-host", "program": "scribe", "remote_root": "",
        }))
        return spool

    def relay_list(self, spool, entries, *, truncated=False, age=0):
        pulled = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(seconds=age)
        self.write(spool, "lists/standard.json", json.dumps({
            "format": 1, "tag": "standard", "pulled_at": pulled.isoformat(), "with_window": True,
            "answer": {"entries": entries, "truncated": truncated},
        }))

    def test_intake_reads_relay_and_queues_only_new_pickups(self):
        spool = self.relay()
        entries = [relay_entry(number, author="user", picked_up=True) for number in range(39, 44)]
        entries += [relay_entry(44), relay_entry(45, quote="Require a reason."),
                    relay_entry(46, author="user"), relay_entry(47, author="user"),
                    relay_entry(48, name="assistant", quote="An assistant claim."),
                    relay_entry(49, author="user", status="retired")]
        self.relay_list(spool, entries)
        for folder, number in (("outbox", 46), ("sent", 47)):
            self.write(spool, folder + "/existing.json", json.dumps({
                "format": 1, "entry": "standard-%s" % number, "author": "another-consumer",
                "result": None, "rejected": False,
            }))

        result = self.ok(self.canon_dir, "intake")
        [filed] = result["imported"]["filed"]
        self.assertEqual(filed["entry"], "standard-45")
        self.assertIsNone(filed["unnoted"])
        self.assertEqual(filed["item"]["quote"], "Require a reason.")
        skipped = {row["entry"]: row["reason"] for row in result["imported"]["skipped"]}
        self.assertEqual(set(skipped), {"standard-44", "standard-48"})
        self.assertIn("no quote", skipped["standard-44"])
        self.assertIn("approved assistant claim", skipped["standard-48"])
        self.assertEqual(len(result["filed"]), 1)
        self.assertEqual(len(self.load_db()["frictions"]), 1)
        outbox = os.path.join(spool, "outbox")
        [note] = set(os.listdir(outbox)) - {"existing.json"}
        self.assertFalse(note.startswith("."))
        self.assertTrue(note.endswith(".json"))
        self.assertEqual(json.loads(self.read(outbox, note)), {
            "format": 1, "entry": "standard-45", "author": "canon", "result": None, "rejected": False,
        })
        os.replace(os.path.join(outbox, note), os.path.join(spool, "sent", note))
        again = self.ok(self.canon_dir, "intake")
        self.assertEqual(again["imported"]["filed"], [])
        self.assertEqual(again["imported"]["already"], [])
        self.assertEqual(os.listdir(outbox), ["existing.json"])
        self.assertEqual(len(self.load_db()["tasks"]), 2)

    def test_intake_queues_a_pickup_for_a_source_already_filed(self):
        self.ok(self.canon_dir, "gap", {"rule": "STD-01@1 §R1", "text": "Existing correction.",
                                        "correction": {"quote": "Use a reason.",
                                                       "source": "scribe:standard-45"}})
        spool = self.relay()
        self.relay_list(spool, [relay_entry(45, quote="Use a reason.")])
        result = self.ok(self.canon_dir, "intake")["imported"]
        self.assertEqual(result["filed"], [])
        [linked] = result["already"]
        self.assertEqual(linked["entry"], "standard-45")
        self.assertIsNone(linked["unnoted"])
        outbox = os.path.join(spool, "outbox")
        [note] = os.listdir(outbox)
        self.assertEqual(json.loads(self.read(outbox, note))["entry"], "standard-45")
        self.assertEqual(len(self.load_db()["frictions"]), 1)

    # What a curator appended when closing a gap's friction in Orbit instead of through canon.
    NOTES = "\n\nVerified at 09ce4ca.\n\n---\n\nResolved by task T-9; commit bfa56cf; PR #530.\n"

    def annotate(self, friction_id, notes=NOTES, status="resolved"):
        """Append notes to a friction's body and set its status, past canon; the new record."""
        [friction] = [record for record in self.load_db()["frictions"]
                      if record["canonical_id"] == friction_id]
        friction.update(body=friction["body"].rstrip("\n") + notes, status=status)
        self.save_db()
        return dict(friction)

    def test_intake_passes_over_a_gap_resolved_in_orbit_with_notes_and_reports_it(self):
        gap = self.ok(self.canon_dir, "gap", {"rule": "new", "text": "Nothing covers FIXME."})
        gap_id = gap["item"]["id"]
        known = self.ok(self.canon_dir, "gap", {
            "rule": "STD-01@1 §R1", "text": "Existing correction.",
            "correction": {"quote": "Use a reason.", "source": "scribe:standard-45"}})
        closed = self.annotate(gap_id)
        spool = self.relay()
        self.relay_list(spool, [relay_entry(45, quote="Use a reason."),
                                relay_entry(46, quote="Name the owner.")])

        first = self.ok(self.canon_dir, "intake")
        imported = first["imported"]
        [filed] = imported["filed"]
        self.assertEqual(filed["entry"], "standard-46")
        self.assertEqual([(row["entry"], row["id"]) for row in imported["already"]],
                         [("standard-45", known["item"]["id"])])
        [bad] = imported["bad"]
        self.assertEqual(bad["id"], gap_id)
        self.assertIn("resolved in Orbit", bad["reason"])
        self.assertIn("says open", bad["reason"])
        self.assertEqual({pair["item"] for pair in first["filed"]},
                         {known["item"]["id"], filed["item"]["id"]})

        listed = self.canon_inbox("list", "--all")
        self.assertNotIn(gap_id, [item["id"] for item in listed["items"]])
        self.assertEqual(listed["bad"], [bad])

        # A replay, then one whose pickup notes were lost: neither files anything again.
        outbox = os.path.join(spool, "outbox")
        self.assertEqual(len(os.listdir(outbox)), 2)
        for already in ([], ["standard-45", "standard-46"]):
            again = self.ok(self.canon_dir, "intake")
            self.assertEqual((again["filed"], again["imported"]["filed"]), ([], []))
            self.assertEqual([row["entry"] for row in again["imported"]["already"]], already)
            self.assertEqual(again["imported"]["bad"], [bad])
            self.assertEqual(len(os.listdir(outbox)), 2)
            self.assertEqual(len(self.load_db()["frictions"]), 3)
            self.assertEqual(len(self.load_db()["tasks"]), 4)
            if not already:
                shutil.rmtree(outbox)
        self.assertEqual(self.load_db()["frictions"][0], closed)

    def test_intake_stays_blocked_while_a_friction_could_hide_a_source(self):
        item = {"canon": "example", "kind": "gap", "rule": "new", "repo": "app", "at": "T-1",
                "text": "Nothing covers FIXME.", "quote": None, "source": None, "state": "open",
                "outcome": None, "draft": None, "filed": "2026-12-08T10:00:00Z",
                "updated": "2026-12-08T10:00:00Z"}
        hidden = dict(item, kind="correction", text="Name the owner.", quote="Name the owner.",
                      source="scribe:standard-46")
        gap, correction = inbox_backend.body(item), inbox_backend.body(hidden)
        quoting = dict(hidden, text="It quotes a record:\n\n" + gap)
        # The correction's own block is cut off, so the gap it quotes is the only one left.
        cut = inbox_backend.body(quoting).split("\nKept by the canon Orbit adapter")
        self.assertEqual(len(cut), 3)
        variants = {
            "open gap with notes": (gap + self.NOTES, "open"),
            "triaged gap with notes": (gap + self.NOTES, "triaged"),
            "resolved correction": (correction + self.NOTES, "resolved"),
            "unreadable block": (gap.replace('"kind"', '"kind') + self.NOTES, "resolved"),
            "source hidden by a repeated key": (
                gap.replace('"source": null',
                            '"source": "scribe:standard-46", "source": null') + self.NOTES,
                "resolved"),
            "account and block disagree": (gap.replace("(gap, new)", "(correction, new)", 1)
                                           + self.NOTES, "resolved"),
            "competing block in the notes": (gap + self.NOTES + correction + self.NOTES,
                                             "resolved"),
            "competing marker in the notes": (gap + self.NOTES + "canoninbox v1\n", "resolved"),
            "source named in the notes": (gap + "\nFrom Scribe:standard-46.\n", "resolved"),
            "marker quoted in the text": (
                inbox_backend.body(dict(item, text="It quotes:\n\n" + gap)) + self.NOTES,
                "resolved"),
            "quoted block after the item's own is cut": (
                "\nKept by the canon Orbit adapter".join(cut[:2]) + self.NOTES, "resolved"),
        }
        spool = self.relay()
        self.relay_list(spool, [relay_entry(46, quote="Name the owner.")])
        for name, (text, status) in variants.items():
            with self.subTest(variant=name):
                stored = {"id": "fr-1", "canonical_id": "FR-0001", "title": "[canon] item",
                          "body": text, "tags": ["standards"], "status": status}
                self.load_db()["frictions"] = [dict(stored)]
                self.save_db()
                self.assertEqual(self.refused(self.canon_dir, "intake")["code"],
                                 "inbox_import_blocked")
                listed = self.canon_inbox("list", "--all")
                self.assertEqual(listed["items"], [])
                self.assertEqual([entry["id"] for entry in listed["bad"]], ["FR-0001"])
                self.assertEqual(self.load_db()["frictions"], [stored])
                self.assertEqual(self.load_db()["tasks"], [])
                self.assertFalse(os.path.exists(os.path.join(spool, "outbox")))

    def test_a_gap_resolved_in_orbit_with_notes_is_neither_filed_again_nor_written(self):
        self.assertEqual(self.file_gap("Nothing covers FIXME.").returncode, 0)
        closed = self.annotate("FR-0001")
        self.assertIn("Add key:", closed["body"])
        retry = self.file_gap("Nothing covers FIXME.")
        self.assertNotEqual(retry.returncode, 0, retry.stdout)
        self.assertIn("item_closed", retry.stderr)
        self.assertIn("FR-0001", retry.stderr)
        for verb in (["show"], ["resolve", "--rejected=covered"]):
            done = self.run_hosted([CANON, "--root", os.path.join(self.state, "data"), "--json",
                                    "inbox", *verb, "FR-0001"], cwd=self.app)
            self.assertNotEqual(done.returncode, 0, done.stdout)
            self.assertIn("resolved in Orbit", done.stderr)
        self.assertEqual(self.load_db()["frictions"], [closed])
        # The operator's recovery: take the notes off, then record the outcome through canon.
        self.load_db()["frictions"][0]["body"] = closed["body"][:-len(self.NOTES)] + "\n"
        self.save_db()
        self.canon_inbox("resolve", "FR-0001", "--rejected", "covered elsewhere")
        self.assertEqual(self.canon_inbox("show", "FR-0001")["state"], "rejected")
        self.assertEqual(self.canon_inbox("list", "--all")["bad"], [])

    def test_intake_refuses_an_unavailable_or_incomplete_source(self):
        self.config.update(scribe_root=self.mkdir("store"),
                           scribe_program=os.path.join(self.bin_dir, "absent-scribe"))
        self.assertEqual(self.refused(self.canon_dir, "intake")["code"], "scribe_failed")
        self.config["scribe_source"] = "unknown"
        self.assertEqual(self.refused(self.canon_dir, "intake")["code"], "not_configured")
        self.config.update(scribe_source="relay", scribe_root="")
        self.assertEqual(self.refused(self.canon_dir, "intake")["code"], "not_configured")
        self.config["scribe_root"] = os.path.join(self.tmp, "missing-spool")
        self.assertEqual(self.refused(self.canon_dir, "intake")["code"], "scribe_relay_unavailable")
        for failure in ("missing-list", "unreadable", "malformed", "truncated",
                        "missing-status-stale"):
            with self.subTest(failure=failure):
                spool = self.relay(failure)
                if failure == "unreadable":
                    self.mkdir(failure, "lists", "standard.json")
                elif failure == "malformed":
                    self.write(spool, "lists/standard.json", "{")
                elif failure == "truncated":
                    self.relay_list(spool, [relay_entry(45, author="user")], truncated=True)
                elif failure == "missing-status-stale":
                    entry = relay_entry(45, author="user")
                    entry.pop("status")
                    self.relay_list(spool, [entry], age=601)
                self.assertEqual(self.refused(self.canon_dir, "intake")["code"],
                                 "scribe_relay_unavailable")
                self.assertFalse(os.path.exists(os.path.join(spool, "outbox")))
        self.assertEqual(self.load_db()["tasks"], [])
        self.assertEqual(self.load_db()["frictions"], [])

    def test_intake_skips_a_stale_relay_list_and_files_nothing(self):
        spool = self.relay()
        self.relay_list(spool, [relay_entry(45, author="user")], age=3 * 3600 + 120)
        result = self.ok(self.canon_dir, "intake")
        self.assertEqual((result["filed"], result["already"], result["waiting"]), ([], [], []))
        self.assertIsNone(result["imported"])
        self.assertNotIn("\n", result["skipped"])
        self.assertIn("intake skipped", result["skipped"])
        self.assertIn("the snapshot is 3h 2m old, past the 10m limit", result["skipped"])
        self.assertFalse(os.path.exists(os.path.join(spool, "outbox")))
        self.assertEqual(self.load_db()["tasks"], [])
        # A list just inside the limit still imports.
        self.relay_list(spool, [], age=500)
        self.assertNotIn("skipped", self.ok(self.canon_dir, "intake"))

    def test_intake_files_one_task_pair_per_correction(self):
        self.ok(self.app, "gap", {"rule": "STD-01@1 §R1", "text": "Ids may be URLs.",
                                  "correction": {"quote": "a URL is fine", "source": "chat"}})
        out = self.ok(self.canon_dir, "intake")
        [pair] = out["filed"]
        decision = self.task(pair["decision_task"])
        amend = self.task(pair["amend_task"])
        self.assertEqual(decision["crew"], "owner")
        # Orbit refuses a mutating plugin tool as a required tool for agent work, so the amend
        # task runs the `canon amend` command and requires none (the fake refuses one too).
        self.assertEqual(amend.get("required_tools") or [], [])
        self.assertIn("canon amend --item=" + pair["item"], amend["description"])
        self.assertEqual(amend["relations"], [{"type": "blocked_by",
                                               "target": pair["decision_task"]}])
        again = self.ok(self.canon_dir, "intake")
        self.assertEqual((again["filed"], again["already"]), ([], [pair["item"]]))

    def test_intake_finds_its_tasks_without_its_record_or_their_titles(self):
        self.ok(self.app, "gap", {"rule": "STD-01@1 §R1", "text": "Ids may be URLs.",
                                  "correction": {"quote": "a URL is fine", "source": "chat"}})
        [pair] = self.ok(self.canon_dir, "intake")["filed"]

        db = self.load_db()
        for task in db["tasks"]:
            task["title"] = "renamed by a person"
        self.save_db()
        shutil.rmtree(os.path.join(self.state, "intake"))
        self.assertEqual(self.ok(self.canon_dir, "intake")["filed"], [pair])
        self.assertEqual(len(self.load_db()["tasks"]), 2)

    def test_intake_recovers_from_long_history_and_terminal_tasks(self):
        self.ok(self.app, "gap", {"rule": "STD-01@1 §R1", "text": "Ids may be URLs.",
                                  "correction": {"quote": "a URL is fine", "source": "chat"}})
        db = self.load_db()
        db["tasks"] = [{"id": "old-%d" % i, "status": "done", "tags": ["canon-intake"]}
                       for i in range(501)]
        self.save_db()
        pair = self.ok(self.canon_dir, "intake")["filed"][0]
        self.assertEqual(len(self.load_db()["tasks"]), 503)
        db = self.load_db()
        for task in db["tasks"][-2:]:
            task["status"] = "done"
        self.save_db()
        shutil.rmtree(os.path.join(self.state, "intake"))
        self.assertEqual(self.ok(self.canon_dir, "intake")["filed"], [pair])
        self.assertEqual(len(self.load_db()["tasks"]), 503)
        db = self.load_db()
        db["tasks"].pop()
        self.save_db()
        shutil.rmtree(os.path.join(self.state, "intake"))
        recovered = self.ok(self.canon_dir, "intake")["filed"][0]
        self.assertEqual(recovered["decision_task"], pair["decision_task"])
        self.assertEqual(len(self.load_db()["tasks"]), 503)
        self.assertEqual(self.task(recovered["amend_task"])["relations"],
                         [{"type": "blocked_by", "target": pair["decision_task"]}])

    def test_intake_refuses_ambiguous_or_truncated_item_lookup(self):
        items = [self.ok(self.app, "gap", {
            "rule": "STD-01@1 §R1", "text": text,
            "correction": {"quote": "a URL is fine", "source": "chat"},
        })["item"]["id"] for text in ("Ids may be URLs.", "Ids may be paths.")]
        pairs = self.ok(self.canon_dir, "intake")["filed"]
        self.assertEqual(sorted(pair["item"] for pair in pairs), sorted(items))
        # Only the item canon lists second gets duplicates; the first has no task yet.
        second = pairs[1]
        original = self.task(second["decision_task"])
        [tag] = [tag for tag in original["tags"] if tag.startswith("canon-item:")]
        for count, code in ((2, "ambiguous_intake_tasks"), (3, "too_many_intake_tasks")):
            with self.subTest(count=count):
                db = self.load_db()
                db["tasks"] = [dict(original, id="duplicate-%d" % i, status="archived")
                               for i in range(count)]
                self.save_db()
                shutil.rmtree(os.path.join(self.state, "intake"), ignore_errors=True)
                refusal = self.refused(self.canon_dir, "intake")
                self.assertEqual(refusal["code"], code)
                self.assertEqual(refusal["detail"], {
                    "item": second["item"], "part": "decide", "tag": tag,
                    "task_ids": ["duplicate-0", "duplicate-1"]})
                self.assertIn("decide tag", refusal["message"])
                self.assertIn("orbit.task.update", refusal["message"])
                self.assertEqual(len(self.load_db()["tasks"]), count)
        with self.subTest("one task for both parts"):
            amend_tag = tag.replace(":decide:", ":amend:")
            db = self.load_db()
            listed = db["tasks"]
            db["tasks"] = [dict(original, id="both", tags=original["tags"] + [amend_tag])]
            self.save_db()
            refusal = self.refused(self.canon_dir, "intake")
            self.assertEqual(refusal["code"], "ambiguous_intake_tasks")
            self.assertEqual(refusal["detail"], {
                "item": second["item"], "part": "both", "tags": [tag, amend_tag],
                "task_ids": ["both"]})
            self.assertEqual(len(self.load_db()["tasks"]), 1)
            db = self.load_db()
            db["tasks"] = listed
            self.save_db()
        # The step the refusal names clears it: one task keeps the tag.
        db = self.load_db()
        for task in db["tasks"][1:]:
            task["tags"].remove(tag)
        self.save_db()
        filed = self.ok(self.canon_dir, "intake")["filed"]
        self.assertEqual([pair["item"] for pair in filed], [pair["item"] for pair in pairs])
        self.assertEqual(filed[1]["decision_task"], "duplicate-0")

    def test_intake_holds_the_amend_task_when_the_owner_approves_the_text(self):
        correction = {"rule": "STD-01@1 §R1", "correction": {"quote": "a URL is fine",
                                                             "source": "chat"}}
        self.ok(self.app, "gap", dict(correction, text="Ids may be URLs."))
        [free] = self.ok(self.canon_dir, "intake")["filed"]
        free = self.task(free["amend_task"])
        self.assertEqual(free["tags"][:2], ["standards", "canon-intake"])
        self.assertFalse({"no-auto-approve", "no-drain"} & set(free["tags"]))
        self.assertNotIn("hold", free)
        self.assertNotIn("on hold", free["description"])

        self.config["amend_approval"] = "text"
        self.ok(self.app, "gap", dict(correction, text="Ids may be paths."))
        [pair] = self.ok(self.canon_dir, "intake")["filed"]
        held = self.task(pair["amend_task"])
        self.assertEqual(held["tags"][-2:], ["no-auto-approve", "no-drain"])
        self.assertIn("approve the exact text", held["hold"]["reason"])
        self.assertEqual(set(held["hold"]), {"reason", "until"})
        self.assertIn("show the owner the complete diff, and stop", held["description"])
        self.assertIn("canon amend --item=" + pair["item"], held["description"])
        self.assertIn("The owner approved the exact text", held["acceptance_criteria"][-1])
        decision = self.task(pair["decision_task"])
        self.assertNotIn("hold", decision)
        self.assertNotIn("no-drain", decision["tags"])

    def test_intake_in_the_canon_files_a_pair_whose_amend_succeeds_there(self):
        self.ok(self.app, "gap", {"rule": "STD-01@1 §R1", "text": "Ids may be URLs.",
                                  "correction": {"quote": "a URL is fine", "source": "chat"}})
        filed = self.ok(self.canon_dir, "intake")["filed"]
        self.assertEqual(len(filed), 1)
        out = self.ok(self.canon_dir, "amend", {"change": R2_CHANGE})
        self.assertEqual(out["standard"], "STD-01")

    def test_intake_refuses_an_adopter_before_filing_or_recording(self):
        self.ok(self.app, "gap", {"rule": "STD-01@1 §R1", "text": "Ids may be URLs.",
                                  "correction": {"quote": "a URL is fine", "source": "chat"}})
        refusal = self.refused(self.app, "intake")
        self.assertEqual(refusal["code"], "workspace_not_canon")
        self.assertIn(self.canon_dir, refusal["message"])
        self.assertEqual(self.load_db()["tasks"], [])
        self.assertFalse(os.path.exists(os.path.join(self.state, "intake")))

    def test_amend_writes_one_change_in_a_canon_checkout(self):
        out = self.ok(self.canon_dir, "amend", {"change": R2_CHANGE})
        self.assertEqual(out["standard"], "STD-01")
        self.assertIn("R2 becomes a MUST.", self.read(
            self.canon_dir, "standards/STD-01-todo-comments/CHANGELOG.md"))

    def test_inbox_backend_receives_orbit_root_across_inbox_tools(self):
        custom_root = os.path.join(self.tmp, "custom-orbit-root")
        review_task = self.add_task(status="review", context_files=["file:src/main.rs"])
        self.db["artifacts"]["%s/review-report.json" % review_task] = json.dumps({
            "attempt_id": "a1", "findings": [
                {"id": "f1", "summary": "STD-01 §R1 (not cited): missing reason",
                 "paths": ["src/main.rs"]}]})
        self.save_db()

        base_env = self.env()
        with mock.patch.object(self, "env", lambda: dict(base_env, ORBIT_ROOT=custom_root)):
            gap_out = self.ok(self.app, "gap", {
                "rule": "STD-01@1 §R1",
                "text": "Ids may be URLs.",
                "correction": {"quote": "a URL is fine", "source": "chat"},
            })
            self.assertTrue(gap_out["item"]["id"])
            status_out = self.ok(self.app, "status")
            self.assertIsNone(status_out["canon"]["inbox"]["error"])
            self.assertEqual(status_out["canon"]["inbox"]["correction"], 1)
            misses_out = self.ok(self.app, "misses", {"task_id": review_task})
            self.assertEqual(len(misses_out["filed"]), 1)
            intake_out = self.ok(self.canon_dir, "intake")
            self.assertEqual(len(intake_out["filed"]), 1)

        inbox_calls = [call for call in self.calls()
                       if call["tool"] in ("orbit.friction", "orbit.search")]
        self.assertTrue(any(call["tool"] == "orbit.friction" for call in inbox_calls))
        self.assertTrue(any(call["tool"] == "orbit.search" for call in inbox_calls))
        self.assertTrue(all(call["orbit_root"] == custom_root for call in inbox_calls),
                        inbox_calls)


if __name__ == "__main__":
    unittest.main()
