"""The tools end to end: the backend as Orbit runs it, the real canon and a fake orbit.

Fixtures: a canon (the repository's own two-rule example, plus an adopter entry) committed in a
git repository, and an adopter clone `app` vendored from it at version 1 and pushed to a bare
remote, so `canon status --clones` reads it at origin/agent-main.
"""

import json
import os
import shutil
import subprocess
import unittest

import support
from support import git

CANON = support.canon_program()
ADOPTER = """
[[canon.adopter]]
name = "app"
url = "https://example.invalid/app"
branch = "agent-main"
"""
ADOPT = '[adopt]\ncanon = "https://example.invalid/canon"\nstandards = ["STD-01"]\n'
R2_CHANGE = {
    "op": "change", "standard": "STD-01", "expect_version": 1, "rule": "R2",
    "text": "A TODO MUST say what is left in one sentence.",
    "changelog": "R2 becomes a MUST.",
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

    # status, resolve

    def test_status_reads_the_canon_and_the_adopter_at_its_remote(self):
        out = self.ok(self.app, "status")
        self.assertEqual(out["canon"]["commit"], self.v1)
        [adopter] = out["canon"]["adopters"]
        self.assertEqual(adopter["name"], "app")
        self.assertEqual([(pin["id"], pin["pinned"], pin["current"]) for pin in adopter["pins"]],
                         [("STD-01", 1, 1)])
        self.assertEqual(out["bind_reports"], [])

    def test_resolve_binds_a_path_in_the_standards_globs(self):
        out = self.ok(self.app, "resolve", {"paths": ["src/main.rs"]})
        self.assertEqual([entry["id"] for entry in out["standards"]], ["STD-01"])
        out = self.ok(self.app, "resolve", {"paths": [os.path.join(self.app, "README.md")]})
        self.assertEqual(out["standards"], [])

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

    def test_sync_refuses_format_two_retirement_without_writing_the_workspace(self):
        source = os.path.join(support.REPO, "crates", "canon-core", "tests", "fixture",
                              "canon-two")
        canon = os.path.join(self.tmp, "canon-two")
        shutil.copytree(source, canon)
        git(canon, "init", "-q")
        git(canon, "add", "-A")
        git(canon, "commit", "-qm", "format two canon")
        app = self.mkdir("format-two-app")
        git(app, "init", "-q")
        self.write(app, "canon.toml", '[adopt]\nformat = 2\nprofile = ["rust"]\n'
                   'canon = "https://example.invalid/canon"\nstandards = ["STD-02"]\n')
        self.write(app, "AGENTS.md", "# Agents\n")
        self.canon("sync", "--dir=" + app, "--canon=" + canon, "--to=agent-main")
        git(app, "add", "-A")
        git(app, "commit", "-qm", "adopt")
        self.canon("amend", canon, "--input=-", stdin=json.dumps({
            "op": "retire-standard", "standard": "STD-02", "expect_version": 2,
            "successors": {"R1": ["STD-01 §R3"], "R2": [], "R3": ["CP-4"]},
            "relocated": {"R2": "docs/runbook.md, leaving a TODO"},
            "changelog": "took over a rule of the retired STD-02.",
        }))
        git(canon, "add", "-A")
        git(canon, "commit", "-qm", "retire STD-02")
        self.config["canon_root"] = canon
        self.assertEqual(self.refused(app, "sync")["code"], "declaration_not_granted")
        self.assertEqual(git(app, "status", "--porcelain", "--untracked-files=all"), "")
        self.assertIn('standards = ["STD-02"]', self.read(app, "canon.toml"))
        self.assertEqual(os.listdir(os.path.join(self.state, "sync")), [])
        self.canon("sync", "--dir=" + app, "--canon=" + canon, "--to=agent-main")
        self.assertNotIn('"STD-02"', self.read(app, "canon.toml"))
        self.assertNotEqual(git(app, "status", "--porcelain"), "")

    def test_sync_refuses_a_workspace_that_has_not_adopted(self):
        bare = self.mkdir("bare")
        self.assertEqual(self.refused(bare, "sync")["code"], "not_synced")

    def test_drift_files_one_task_then_holds_it(self):
        out = self.ok(self.app, "drift")
        self.assertEqual((out["action"], out["behind"]), ("none", []))
        v2 = self.bump_canon()
        out = self.ok(self.app, "drift")
        self.assertEqual(out["action"], "filed")
        self.assertEqual(out["canon_commit"], v2)
        task = self.task(out["task_id"])
        self.assertIn("Target: STD-01@2", task["description"])
        self.assertEqual(task["required_tools"], ["canon.sync"])
        self.assertEqual(self.ok(self.app, "drift")["action"], "none")
        self.task(out["task_id"])
        self.load_db()["tasks"][0]["status"] = "in-progress"
        self.save_db()
        self.assertEqual(self.ok(self.app, "drift")["action"], "in_flight")
        self.assertEqual(len(self.load_db()["tasks"]), 1)

    def test_drift_refuses_a_workspace_that_is_not_an_adopter(self):
        other = self.mkdir("other")
        self.assertEqual(self.refused(other, "drift")["code"], "workspace_not_an_adopter")

    # bind, gap, misses

    def test_bind_writes_the_note_once(self):
        task_id = self.add_task(context_files=["file:src/main.rs"])
        out = self.ok(self.app, "bind", {"task_id": task_id})
        self.assertEqual([entry["task_id"] for entry in out["written"]], [task_id])
        task = self.task(task_id)
        self.assertIn("standards", task["tags"])
        self.assertIn("STD-01@1", task["comments"][-1]["message"])
        again = self.ok(self.app, "bind", {"task_id": task_id})
        self.assertEqual(again["written"], [])
        self.assertEqual(len(self.task(task_id)["comments"]), 1)

    def test_a_bind_sweep_writes_the_report_status_reads(self):
        self.add_task(context_files=["file:src/main.rs"])
        self.ok(self.app, "bind", {})
        reports = self.ok(self.app, "status")["bind_reports"]
        self.assertEqual(len(reports), 1)
        self.assertEqual(reports[0]["state"], "running")

    def test_a_gap_is_kept_as_a_friction_canon_reads_back(self):
        out = self.ok(self.app, "gap", {"rule": "new", "text": "Nothing covers FIXME."})
        [friction] = self.load_db()["frictions"]
        self.assertEqual(out["item"]["id"], friction["canonical_id"])
        self.assertIn("canoninbox v1", friction["body"])
        listed = self.canon_inbox("list")
        self.assertEqual([item["id"] for item in listed["items"]], [friction["canonical_id"]])

    def canon_inbox(self, *args):
        """canon's own view of the adapter's inbox, through the adapter's data directory."""
        done = subprocess.run([CANON, "--root", os.path.join(self.state, "data"), "--json",
                               "inbox", *args], capture_output=True, text=True, check=False,
                              env=self.env(), cwd=self.app)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_a_miss_is_filed_and_bound_once(self):
        task_id = self.add_task(status="review", context_files=["file:src/main.rs"])
        self.ok(self.app, "bind", {"task_id": task_id})
        request = {"rule": "STD-01@1 §R2", "text": "left a bare TODO",
                   "miss": {"task_id": task_id}}
        out = self.ok(self.app, "gap", request)
        self.assertEqual(out["item"]["kind"], "miss")
        self.assertIn("§R2 (review)", self.task(task_id)["comments"][-1]["message"])
        self.assertEqual(self.refused(self.app, "gap", request)["code"], "already_recorded")
        self.assertEqual(len(self.load_db()["frictions"]), 1)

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

    # intake, amend

    def test_intake_files_one_task_pair_per_correction(self):
        self.ok(self.app, "gap", {"rule": "STD-01@1 §R1", "text": "Ids may be URLs.",
                                  "correction": {"quote": "a URL is fine", "source": "chat"}})
        out = self.ok(self.canon_dir, "intake")
        [pair] = out["filed"]
        decision = self.task(pair["decision_task"])
        amend = self.task(pair["amend_task"])
        self.assertEqual(decision["crew"], "owner")
        self.assertEqual(amend["required_tools"], ["canon.amend"])
        self.assertEqual(amend["relations"], [{"type": "blocked_by",
                                               "target": pair["decision_task"]}])
        again = self.ok(self.canon_dir, "intake")
        self.assertEqual((again["filed"], again["already"]), ([], [pair["item"]]))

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


if __name__ == "__main__":
    unittest.main()
