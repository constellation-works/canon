"""The adapter's pure parts, with no canon program: schemas, config, scope checks, the note,
the inbox item's friction form, the envelope's refusals and the export script."""

import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest
from unittest import mock

import support
from canon_orbit import cli, context, inbox_backend, orbit_cli, process, schema
from canon_orbit.errors import ToolError
from canon_orbit.tools import bind, drift, misses, resolve, sync


class Schemas(unittest.TestCase):

    def test_every_request_schema_refuses_an_unknown_key(self):
        for verb in cli.TOOLS:
            problems = schema.validate(schema.load(verb + ".request"), {"surprise": 1})
            self.assertTrue(any("surprise" in problem for problem in problems), verb)

    def test_every_tool_in_the_manifest_has_its_schemas_and_a_handler(self):
        with open(os.path.join(support.PLUGIN, "plugin.yaml"), encoding="utf-8") as handle:
            names = [line.split(":", 1)[1].strip() for line in handle
                     if line.startswith("    - name:")]
        self.assertEqual(sorted(names), sorted(cli.TOOLS))
        for name in names:
            for kind in ("request", "response"):
                self.assertTrue(os.path.isfile(os.path.join(
                    support.PLUGIN, "schemas", "%s.%s.json" % (name, kind))), name)

    def test_the_manifest_carries_the_workspace_version(self):
        with open(os.path.join(support.REPO, "Cargo.toml"), encoding="utf-8") as handle:
            cargo = re.search(r'^version = "([^"]+)"$', handle.read(), re.MULTILINE).group(1)
        with open(os.path.join(support.PLUGIN, "plugin.yaml"), encoding="utf-8") as handle:
            manifest = re.search(r"^  version: (\S+)$", handle.read(), re.MULTILINE).group(1)
        self.assertEqual(manifest, cargo)

    def test_patterns_and_bounds(self):
        bind_schema = schema.load("bind.request")
        self.assertEqual(schema.validate(bind_schema, {"task_id": "APP-12", "limit": 5}), [])
        self.assertTrue(schema.validate(bind_schema, {"task_id": "../x"}))
        self.assertTrue(schema.validate(bind_schema, {"limit": 0}))
        self.assertTrue(schema.validate(bind_schema, {"limit": True}))
        sync_schema = schema.load("sync.request")
        self.assertTrue(schema.validate(sync_schema, {"canon_commit": "abc1234"}))
        self.assertEqual(schema.validate(sync_schema, {"canon_commit": "a" * 40}), [])


class Config(unittest.TestCase):

    def test_defaults_and_the_unset_sentinel(self):
        config = context.resolve_config({"canon_root": "", "clones": "/var/tmp"})
        self.assertEqual((config["canon_root"], config["clones"]), ("", ""))
        self.assertEqual(config["canon_ref"], "origin/agent-main")
        self.assertEqual(config["inbox_scope"], "shared")

    def test_a_relative_root_or_a_bad_ref_is_not_configured(self):
        for raw in ({"canon_root": "canon"}, {"canon_ref": "a b"}, {"inbox_scope": "all"},
                    {"clones": 3}):
            with self.assertRaises(ToolError) as caught:
                context.resolve_config(raw)
            self.assertEqual(caught.exception.code, "not_configured", raw)


class Scope(unittest.TestCase):

    def test_paths_must_stay_in_the_workspace(self):
        root = "/work/app"
        self.assertEqual(resolve.check_path(root, "src/a.rs"), "src/a.rs")
        self.assertEqual(resolve.check_path(root, "/work/app/src/a.rs"), "src/a.rs")
        self.assertEqual(resolve.check_path(root, "dir:/work/app/src"), "dir:src")
        self.assertEqual(resolve.check_path(root, "symbol:/work/app/a.rs#f"), "symbol:a.rs#f")
        for selector in ("/work/other/a", "../a", "dir:src/../../a", "file:/etc/hosts",
                         "/work/app/../other"):
            with self.assertRaises(ToolError) as caught:
                resolve.check_path(root, selector)
            self.assertEqual(caught.exception.code, "path_outside_workspace", selector)


class Note(unittest.TestCase):

    def test_a_note_reads_back_as_written(self):
        entries = [{"id": "STD-01", "version": 3, "why": ["glob src/**"],
                    "citations": {"filer": ["R1"], "review": ["R4"]}}]
        digest = bind.inputs_digest(["cli"], ["file:src/a.rs"], entries, [])
        text = bind.format_note(entries, digest)
        self.assertEqual(text.splitlines()[0],
                         "standards: STD-01@3 [glob src/**] §R1 (filer) §R4 (review)")
        parsed = bind.parse_note(text)
        self.assertEqual(parsed["digest"], digest)
        self.assertEqual(parsed["entries"], entries)
        self.assertEqual(bind.latest_note([{"message": "hi"}, {"message": text}]), parsed)
        self.assertIsNone(bind.parse_note("standards: x\nnope"))

    def test_the_digest_ignores_the_standards_tag_and_order(self):
        one = bind.inputs_digest(["b", "a", "standards"], ["x", "y"], [], [])
        self.assertEqual(one, bind.inputs_digest(["a", "b"], ["y", "x"], [], []))


class Misses(unittest.TestCase):

    def test_not_cited_findings(self):
        report = {"findings": [{"summary": "STD-02 §R6 (not cited); also std-3 § R1 (Not Cited)"},
                               {"summary": "STD-04 §R1 cited"}, "junk"]}
        self.assertEqual(misses.not_cited(report),
                         [(0, "STD-02", "R6"), (0, "STD-3", "R1")])


class Drift(unittest.TestCase):

    def test_the_target_line_reads_back(self):
        behind = [{"id": "STD-01", "pinned": 1, "canon": 3},
                  {"id": "STD-04", "pinned": None, "canon": 2}]
        title, description = drift.render("c" * 40, behind)
        self.assertIn("STD-04@? → @2", title)
        self.assertEqual(drift.target_of({"description": description}),
                         {"STD-01": 3, "STD-04": 2})


class Inbox(unittest.TestCase):
    ITEM = {"canon": "example", "kind": "gap", "rule": "STD-01@1 §R2", "repo": "app",
            "at": "T-1", "text": "two\nlines ```", "state": "open", "updated": "t1",
            "filed": "t0"}

    def test_the_friction_body_round_trips(self):
        text = inbox_backend.body(self.ITEM)
        self.assertEqual(inbox_backend.parse(text), self.ITEM)
        self.assertTrue(inbox_backend.title(dict(self.ITEM, text="x" * 500)).endswith("…"))

    def test_a_long_title_is_cut_on_a_word_and_marked(self):
        head = "[canon] gap STD-01@1 §R2: "
        title = inbox_backend.title(dict(self.ITEM, text=" ".join(["word"] * 60)))
        self.assertEqual(title, head + " ".join(["word"] * 18) + "…")
        self.assertLessEqual(len(title), inbox_backend.TITLE_LIMIT)
        self.assertEqual(inbox_backend.title(dict(self.ITEM, text="short text")),
                         head + "short text")
        cut = inbox_backend.title(dict(self.ITEM, text="x" * 500))
        self.assertEqual(cut, head + "…")
        self.assertLessEqual(len(cut), inbox_backend.TITLE_LIMIT)

    def test_a_header_one_character_past_the_limit_is_cut_at_its_last_word_that_fits(self):
        # The header is 121 characters. The last space inside the limit is the one before `§R2`,
        # so the title keeps the rule up to its version and drops the rest of the rule and text.
        rule = "STD-%s@1 §R2" % ("1" * 97)
        item = dict(self.ITEM, rule=rule, text="The text the title leaves out.")
        title = inbox_backend.title(item)
        self.assertEqual(title, "[canon] gap STD-%s@1…" % ("1" * 97))
        self.assertLessEqual(len(title), inbox_backend.TITLE_LIMIT)
        self.assertIn(rule, inbox_backend.body(item))

    def backend(self, frictions):
        class Fake:
            def __init__(self):
                self.updates = []

            def call(self, tool, payload):
                if tool == "orbit.search":
                    return {"results": [
                        {"kind": "friction", "canonical_id": record["canonical_id"],
                         "snippet": record["body"]} for record in frictions]}
                self.updates.append(payload)
                return {}
        return inbox_backend.Backend(Fake(), "workspace")

    def test_flat_hits_and_nested_records_both_list(self):
        body = inbox_backend.body(self.ITEM)
        flat = {"kind": "friction", "id": "F1", "canonical_id": "FR-0001", "snippet": body,
                "status": "open", "title": "t", "source": "lexical", "workspace": None}
        nested = {"kind": "friction", "record": {"canonical_id": "FR-0002", "body": body}}

        class Fake:
            def call(self, tool, payload):
                return {"results": [flat, nested, {"kind": "friction", "snippet": "other"}]}
        items, bad = inbox_backend.Backend(Fake(), "workspace").list()
        self.assertEqual(([item["id"] for item in items], bad), (["FR-0001", "FR-0002"], []))

    def test_a_draft_is_compared_before_it_is_written(self):
        record = {"canonical_id": "FR-0001", "body": inbox_backend.body(self.ITEM)}
        backend = self.backend([record])
        item = dict(self.ITEM, id="FR-0001", state="drafted", updated="t2")
        with self.assertRaises(ToolError) as caught:
            backend.replace({"item": item, "expect_state": "open", "expect_updated": "t0"},
                            "draft")
        self.assertEqual(caught.exception.code, "item_changed")
        self.assertEqual(backend.orbit.updates, [])
        backend.replace({"item": item, "expect_state": "open", "expect_updated": "t1"}, "draft")
        [update] = backend.orbit.updates
        self.assertEqual((update["id"], update["status"]), ("FR-0001", "triaged"))

    def test_a_closed_item_and_a_bad_block(self):
        closed = dict(self.ITEM, state="applied")
        backend = self.backend([{"canonical_id": "FR-1", "body": inbox_backend.body(closed)},
                                {"canonical_id": "FR-2", "body": "canoninbox v1\n```json\n{"}])
        with self.assertRaises(ToolError) as caught:
            backend.replace({"item": dict(closed, id="FR-1"), "expect_state": "applied",
                             "expect_updated": "t1"}, "resolve")
        self.assertEqual(caught.exception.code, "item_closed")
        items, bad = backend.list()
        self.assertEqual(([item["id"] for item in items], [entry["id"] for entry in bad]),
                         (["FR-1"], ["FR-2"]))

class SyncWriteBack(unittest.TestCase):

    def test_only_changed_files_are_replaced_and_stale_ones_removed(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = os.path.realpath(tmp)
            stage, root = os.path.join(tmp, "stage"), os.path.join(tmp, "root")
            for top in (stage, root):
                os.makedirs(os.path.join(top, "docs", "standards", "STD-01"))
                with open(os.path.join(top, "AGENTS.md"), "w") as handle:
                    handle.write("# A\n")
                with open(os.path.join(top, "docs", "standards", "same.md"), "w") as handle:
                    handle.write("same\n")
            with open(os.path.join(stage, "docs", "standards", "STD-01", "new.md"), "w") as h:
                h.write("new\n")
            with open(os.path.join(root, "docs", "standards", "old.md"), "w") as handle:
                handle.write("old\n")
            changed, removed = sync.write_back(stage, root)
            self.assertEqual((changed, removed),
                             (["docs/standards/STD-01/new.md"], ["docs/standards/old.md"]))


class Export(unittest.TestCase):
    """scripts/export-orbit-plugin.py, run on a commit of a scratch repository that holds the
    script, the plugin and a stray file, so the test needs no commit of the canon repository."""

    def commit_plugin(self, tmp):
        repo = os.path.join(tmp, "repo")
        os.makedirs(os.path.join(repo, "scripts"))
        shutil.copy(os.path.join(support.REPO, "scripts", "export-orbit-plugin.py"),
                    os.path.join(repo, "scripts"))
        shutil.copytree(support.SOURCE, os.path.join(repo, "orbit-plugin"),
                        ignore=shutil.ignore_patterns("__pycache__"))
        with open(os.path.join(repo, "other.txt"), "w") as handle:
            handle.write("not exported\n")
        support.git(repo, "init", "-q")
        support.git(repo, "add", "-A")
        support.git(repo, "commit", "-q", "-m", "plugin")
        return repo, support.git(repo, "rev-parse", "HEAD")

    def export(self, repo, rev, out):
        os.makedirs(out)
        done = subprocess.run(["python3", "-I", os.path.join(repo, "scripts",
                                                              "export-orbit-plugin.py"),
                               "--rev", rev, "--out", out],
                              capture_output=True, text=True, timeout=60, check=False)
        self.assertEqual(done.returncode, 0, done.stderr)
        with open(os.path.join(out, "canon-adapter-export.json"), encoding="utf-8") as handle:
            manifest = json.load(handle)
        with open(os.path.join(out, "canon-adapter-export.tar.gz"), "rb") as handle:
            archive = handle.read()
        return manifest, archive

    def test_the_archive_holds_the_runnable_plugin_and_no_test_data(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo, commit = self.commit_plugin(tmp)
            manifest, archive = self.export(repo, commit, os.path.join(tmp, "a"))
            again, archive_again = self.export(repo, commit, os.path.join(tmp, "b"))
            self.assertEqual((manifest, archive), (again, archive_again))
            self.assertEqual(manifest["canon_commit"], commit)
            self.assertEqual(manifest["binary"]["revision"], commit)
            self.assertIn("--rev %s --locked canon" % commit, manifest["binary"]["obtain"])
            self.assertEqual(manifest["archive"]["sha256"], hashlib.sha256(archive).hexdigest())
            with tarfile.open(os.path.join(tmp, "a", "canon-adapter-export.tar.gz")) as tar:
                members = sorted(member.name[len("canon-adapter/"):]
                                 for member in tar.getmembers() if member.isfile())
            self.assertEqual(members, sorted(item["path"] for item in manifest["files"]))
            self.assertIn("orbit-plugin/.orbit-plugin/plugin.yaml", members)
            self.assertIn("orbit-plugin/.orbit-plugin/bin/canon-orbit", members)
            self.assertIn("orbit-plugin/README.md", members)
            self.assertFalse([name for name in members
                              if "/tests/" in name or not name.startswith("orbit-plugin/")])
            self.assertFalse(manifest["goldens"]["shipped"])

    def test_a_private_task_id_refuses_the_export(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo, _ = self.commit_plugin(tmp)
            with open(os.path.join(repo, "orbit-plugin", "README.md"), "a") as handle:
                handle.write("See " + "ORB" + "-1.\n")
            support.git(repo, "commit", "-q", "-am", "leak")
            out = os.path.join(tmp, "out")
            os.makedirs(out)
            done = subprocess.run(["python3", "-I", os.path.join(repo, "scripts",
                                                              "export-orbit-plugin.py"),
                                   "--rev", "HEAD", "--out", out],
                                  capture_output=True, text=True, timeout=60, check=False)
            self.assertEqual((done.returncode, os.listdir(out)), (1, []))


class CallbackRefusal(unittest.TestCase):
    """An `orbit tool run` refusal is reported by its JSON error, past any log line before it."""

    WARN = ('2026-12-09T04:18:03.163449Z  WARN orbit.core.actor: no actor identity resolved; '
            'recording last-resort unknown actor="unknown"')

    def call(self, stderr, stdout=""):
        with tempfile.TemporaryDirectory() as root:
            fake = os.path.join(root, "orbit")
            with open(fake, "w", encoding="utf-8") as handle:
                handle.write("#!%s\nimport sys\nsys.stdout.write(%r)\nsys.stderr.write(%r)\n"
                             "sys.exit(1)\n" % (sys.executable, stdout, stderr))
            os.chmod(fake, 0o700)
            orbit = orbit_cli.Orbit(root)
            orbit.program = fake
            with self.assertRaises(ToolError) as caught:
                orbit.call("orbit.friction", {"action": "add"})
        return caught.exception

    def test_the_json_error_after_a_warning_is_the_message(self):
        error = self.call(self.WARN + "\n" + self.WARN + "\n"
                          + '{"error":"capability denied: friction write","code":"denied"}\n')
        self.assertEqual(error.code, "orbit_callback_failed")
        self.assertEqual(error.message,
                         "orbit.friction failed: capability denied: friction write (denied)")
        self.assertIn("WARN", error.detail["stderr"])

    def test_a_plain_error_line_after_a_warning_is_the_message(self):
        error = self.call(self.WARN + "\nerror: the store is locked\n")
        self.assertEqual(error.message, "orbit.friction failed: error: the store is locked")

    def test_only_log_lines_name_the_exit_status(self):
        self.assertEqual(self.call(self.WARN + "\n").message, "orbit.friction failed: exit 1")


class Process(unittest.TestCase):
    """The child runner: within-limit output, a deadline and a cap enforced while draining."""

    def child(self, source, **options):
        return process.run([sys.executable, "-I", "-c", source], **options)

    def test_within_the_cap_both_streams_and_the_exit_code_come_back(self):
        code, out, err = self.child(
            "import sys; sys.stdout.write('héllo'); sys.stderr.write('warn'); sys.exit(3)",
            output_cap=64)
        self.assertEqual((code, out, err), (3, "héllo", "warn"))

    def test_output_of_exactly_the_cap_is_kept(self):
        _, out, _ = self.child("import sys; sys.stdout.write('a' * 8)", output_cap=8)
        self.assertEqual(out, "a" * 8)

    def test_stdin_reaches_the_child(self):
        _, out, _ = self.child("import sys; sys.stdout.write(sys.stdin.read().upper())",
                               stdin="abc", output_cap=64)
        self.assertEqual(out, "ABC")

    def test_stdout_past_the_cap_stops_the_child_while_it_is_still_writing(self):
        started = time.monotonic()
        with self.assertRaises(ToolError) as caught:
            self.child("import sys\nwhile True: sys.stdout.write('x' * 4096); sys.stdout.flush()",
                       output_cap=8, timeout=30)
        self.assertLess(time.monotonic() - started, 20)
        error = caught.exception
        self.assertEqual(error.code, "program_output_too_large")
        self.assertFalse(error.retryable)
        self.assertEqual(error.detail, {"stream": "stdout", "limit_bytes": 8})
        self.assertIn("8 bytes", error.message)

    def test_stderr_past_the_cap_is_refused_and_named(self):
        with self.assertRaises(ToolError) as caught:
            self.child("import sys; sys.stderr.write('e' * 100)", output_cap=8)
        self.assertEqual(caught.exception.code, "program_output_too_large")
        self.assertEqual(caught.exception.detail["stream"], "stderr")

    def test_a_large_stdin_and_large_stdout_do_not_deadlock(self):
        payload = "z" * (1024 * 1024)
        _, out, _ = self.child("import sys; sys.stdout.write(sys.stdin.read())",
                               stdin=payload, output_cap=2 * 1024 * 1024, timeout=30)
        self.assertEqual(len(out), len(payload))

    def test_a_grandchild_holding_stdin_does_not_hold_the_call(self):
        source = ("import subprocess, sys\n"
                  "grandchild = subprocess.Popen(['sleep', '30'], stdout=subprocess.DEVNULL,"
                  " stderr=subprocess.DEVNULL)\n"
                  "with open(sys.argv[1], 'w') as handle: handle.write(str(grandchild.pid))\n")
        with tempfile.TemporaryDirectory() as directory:
            pid_file = os.path.join(directory, "grandchild.pid")
            started = time.monotonic()
            try:
                code, _, _ = process.run([sys.executable, "-I", "-c", source, pid_file],
                                         stdin="x" * (1024 * 1024), timeout=30)
                elapsed = time.monotonic() - started
            finally:
                if os.path.exists(pid_file):
                    with open(pid_file) as handle:
                        grandchild = int(handle.read())
                    try:
                        os.kill(grandchild, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
        self.assertEqual(code, 0)
        self.assertLess(elapsed, 20)

    def test_a_stalled_child_is_a_retryable_timeout(self):
        with self.assertRaises(ToolError) as caught:
            self.child("import time; time.sleep(60)", timeout=1)
        self.assertEqual(caught.exception.code, "program_timeout")
        self.assertTrue(caught.exception.retryable)

    def test_a_missing_program_is_unavailable(self):
        with self.assertRaises(ToolError) as caught:
            process.run(["/nonexistent/canon-orbit-test"])
        self.assertEqual(caught.exception.code, "program_unavailable")


class NativeChild(unittest.TestCase):
    """The runner of a native canon call: a timeout ends it and the backend it started."""

    # A stand-in for canon: it starts a backend in a process group of its own, as the kit's runner
    # does, then waits. On SIGTERM it either sweeps that backend and exits (a supervisor) or
    # ignores the signal (a stalled one, which only SIGKILL ends).
    SUPERVISOR = (
        "import os, signal, subprocess, sys, time\n"
        "pid_file, mode = sys.argv[1], sys.argv[2]\n"
        "backend = subprocess.Popen([sys.executable, '-I', '-c', 'import time; time.sleep(600)'],\n"
        "                           preexec_fn=os.setpgrp)\n"
        "def stop(*_):\n"
        "    os.killpg(backend.pid, signal.SIGKILL)\n"
        "    backend.wait()\n"
        "    os._exit(143)\n"
        "signal.signal(signal.SIGTERM, stop if mode == 'sweep' else signal.SIG_IGN)\n"
        "with open(pid_file + '.tmp', 'w') as handle: handle.write(str(backend.pid))\n"
        "os.rename(pid_file + '.tmp', pid_file)\n"
        "while True: time.sleep(1)\n")

    def drive(self, mode):
        """Run the stand-in until its backend is up, time it out and return what was left."""
        directory = tempfile.mkdtemp(prefix="canon-native-")
        self.addCleanup(shutil.rmtree, directory, True)
        pid_file = os.path.join(directory, "backend.pid")
        backend = []
        self.addCleanup(lambda: [os.kill(pid, signal.SIGKILL) for pid in backend
                                 if support.alive(pid)])
        with support.Child([sys.executable, "-I", "-c", self.SUPERVISOR, pid_file, mode],
                           grace=2, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
            deadline = time.monotonic() + 30
            while not os.path.exists(pid_file):
                self.assertIsNone(child.process.poll(),
                                  "the stand-in exited before its backend started")
                self.assertLess(time.monotonic(), deadline, "the backend never started")
                time.sleep(0.02)
            with open(pid_file, encoding="utf-8") as handle:
                backend.append(int(handle.read()))
            self.assertTrue(support.alive(backend[0]))
            self.assertNotEqual(os.getpgid(backend[0]), child.process.pid)
            started = time.monotonic()
            with self.assertRaises(subprocess.TimeoutExpired):
                child.communicate(timeout=0.5)
            elapsed = time.monotonic() - started
        return child, backend[0], elapsed

    def test_a_timeout_stops_a_supervisor_that_sweeps_its_backend(self):
        child, backend, elapsed = self.drive("sweep")
        self.assertLess(elapsed, 5)
        self.assertEqual(child.process.returncode, 143)
        self.assertFalse(support.alive(backend))

    def test_a_timeout_kills_a_stalled_supervisor_and_the_backend_it_left(self):
        child, backend, elapsed = self.drive("ignore")
        self.assertLess(elapsed, 10)
        self.assertEqual(child.process.returncode, -signal.SIGKILL)
        self.assertFalse(support.alive(backend))
        self.assertEqual(support.descendants(os.getpid()), [])

    def test_a_call_within_its_deadline_returns_what_it_wrote(self):
        done = support.run_native([sys.executable, "-I", "-c", "print('ok')"], timeout=30)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "ok\n", ""))

    def test_run_native_raises_and_leaves_nothing_on_a_timeout(self):
        started = time.monotonic()
        with self.assertRaises(subprocess.TimeoutExpired):
            support.run_native([sys.executable, "-I", "-c", "import time; time.sleep(600)"],
                               timeout=0.5, grace=2)
        self.assertLess(time.monotonic() - started, 10)
        self.assertEqual(support.descendants(os.getpid()), [])

    def test_a_probe_that_cannot_answer_counts_as_survival(self):
        with mock.patch.object(support, "_process_table", side_effect=OSError("no ps")):
            self.assertTrue(support.alive(os.getpid()))


class Envelope(support.Sandbox):

    def run_backend(self, stdin, *args):
        return subprocess.run([support.BACKEND, *args], input=stdin, capture_output=True,
                              text=True, env=self.env(), timeout=60, check=False)

    def test_a_bad_envelope_unknown_tool_and_arguments(self):
        done = self.run_backend("not json")
        self.assertEqual(json.loads(done.stdout)["error"]["code"], "invalid_envelope")
        response = self.call(self.tmp, "nope")
        self.assertEqual(response["error"]["code"], "unknown_tool")
        self.assertEqual(self.run_backend("", "extra").returncode, 2)

    def test_without_canon_on_path_a_canon_call_is_refused(self):
        self.assertEqual(self.refused(self.tmp, "resolve", {"tags": ["x"]})["code"],
                         "canon_unavailable")

    def test_without_plugin_state_the_call_is_refused(self):
        env = self.env()
        del env["ORBIT_PLUGIN_STATE"]
        envelope = {"tool": "canon.resolve", "input": {}, "context": {"workspace_root": self.tmp}}
        done = subprocess.run([support.BACKEND], input=json.dumps(envelope), capture_output=True,
                              text=True, env=env, timeout=60, check=False)
        self.assertEqual(json.loads(done.stdout)["error"]["code"], "state_unavailable")


if __name__ == "__main__":
    unittest.main()
