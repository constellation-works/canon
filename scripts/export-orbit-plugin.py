#!/usr/bin/env python3
"""Export the Orbit adapter at one commit as an archive and a manifest that describes it.

    python3 -I scripts/export-orbit-plugin.py --rev <commit> --out <directory>

Writes `<out>/canon-adapter-export.tar.gz` and `<out>/canon-adapter-export.json`. Both come
from git objects, never the working tree, so one commit always gives the same bytes.

The archive holds the runnable plugin as installed: `plugin/.orbit-plugin/` (the
manifest, backend, sources, schemas, job and routine definitions and README). It leaves out
all test and fixture data under `plugin/.orbit-plugin/tests/` (the conformance goldens and
the suite), and
everything else in the repository; a parity runner brings its own goldens. The manifest names
the commit, the adapter's git tree id, the binary revision (the same commit) and how to build
it, the archive's SHA-256, what was left out, and every exported file with its blob id.

Refuses with exit 1 when the commit has no adapter, when its plugin.yaml does not hold exactly
one semantic version under `metadata` (read as scripts/check-release-version.py reads it), when
an exported file names a private task id, when Git fails, or when an output cannot be written.
Everything is read and checked before an output changes. Both files are then written beside
their targets and renamed into place, the manifest removed first and replaced last, and a
failure puts the previous pair back, so a manifest never sits beside an archive it does not
describe. Git runs through `scripts/bounded_run/`, which stops its whole
process group after `GIT_TIMEOUT` seconds per command; SIGTERM, SIGHUP or SIGINT while Git
runs exits 128 plus the signal number.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import sys
import tempfile
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path

# `python3 -I` leaves the script's directory off sys.path, so add it for the package,
# and write no bytecode cache into the repository.
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import bounded_run  # noqa: E402
from bounded_run import GitError  # noqa: E402

ARCHIVE = "canon-adapter-export.tar.gz"
MANIFEST = "canon-adapter-export.json"
PATHS = ["plugin/.orbit-plugin"]
# Test and fixture data: the plugin's conformance goldens and the adapter's own suite.
EXCLUDED = ["plugin/.orbit-plugin/tests/"]
# Where `orbit plugin test` looks for goldens, as plugin.yaml's spec.tests names them.
GOLDENS = "canon-adapter/plugin/.orbit-plugin/tests/conformance/*.yaml"
REPOSITORY = "https://github.com/constellation-works/canon"
PRIVATE_ID = re.compile(rb"ORB-[0-9]+")
PLUGIN_YAML = "plugin/.orbit-plugin/plugin.yaml"
VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?")
GIT_TIMEOUT = 60  # seconds for each Git command (STD-03 R22)


def git(*args, raw=False):
    try:
        done = bounded_run.git_run(*args, root=os.getcwd(), timeout=GIT_TIMEOUT)
    except GitError as error:
        sys.exit("export-orbit-plugin: %s" % error)
    if done.returncode != 0:
        sys.exit("export-orbit-plugin: git %s: %s"
                 % (" ".join(args), done.stderr.decode(errors="replace").strip()))
    return done.stdout if raw else done.stdout.decode().strip()


def exported_files(commit):
    listing = git("ls-tree", "-r", "-z", "--full-tree", commit, "--", *PATHS, raw=True)
    files = []
    for entry in filter(None, listing.split(b"\0")):
        meta, path = entry.split(b"\t", 1)
        mode, kind, blob = meta.decode().split()
        if kind != "blob" or path.decode().startswith(tuple(EXCLUDED)):
            continue
        files.append({"path": path.decode(), "mode": mode, "blob": blob})
    return files


def release_versions():
    """scripts/check-release-version.py as a module; its name is not an identifier."""
    path = Path(__file__).resolve().parent / "check-release-version.py"
    spec = spec_from_file_location("check_release_version", path)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def adapter_version(commit):
    """The one version the commit's plugin.yaml declares, or exit 1."""
    try:
        text = git("show", "%s:%s" % (commit, PLUGIN_YAML), raw=True).decode("utf-8")
    except UnicodeDecodeError as error:
        sys.exit("export-orbit-plugin: %s: not UTF-8 text: %s" % (PLUGIN_YAML, error))
    values = release_versions().yaml_version(text)
    if len(values) != 1:
        sys.exit("export-orbit-plugin: %s: expected one metadata version, found %d"
                 % (PLUGIN_YAML, len(values)))
    if not VERSION.fullmatch(values[0]):
        sys.exit("export-orbit-plugin: %s: metadata version %r is not a semantic version"
                 % (PLUGIN_YAML, values[0]))
    return values[0]


def sync_directory(path):
    """Make the renames in a directory durable (STD-03 R5)."""
    handle = os.open(path, os.O_RDONLY)
    try:
        os.fsync(handle)
    finally:
        os.close(handle)


def publish(out, contents):
    """Replace the outputs in `out` together; `contents` is (name, bytes), manifest last.

    The old manifest leaves before the archive changes and the new one arrives after it, so
    being stopped at any point leaves no manifest rather than a wrong one.
    """
    targets = [os.path.join(out, name) for name, _ in contents]
    for target in targets:
        if os.path.lexists(target) and not os.path.isfile(target):
            raise OSError("%s exists and is not a file" % target)
    stage = tempfile.mkdtemp(prefix=".canon-adapter-export-", dir=out)
    try:
        staged = [os.path.join(stage, name) for name, _ in contents]
        kept = [path + ".previous" for path in staged]
        for path, (_, data) in zip(staged, contents):
            with open(path, "wb") as handle:
                handle.write(data)
                handle.flush()
                os.fsync(handle.fileno())
        try:
            for target, previous in reversed(list(zip(targets, kept))):
                if os.path.lexists(target):
                    os.rename(target, previous)
            sync_directory(out)
            for path, target in zip(staged, targets):
                os.rename(path, target)
            sync_directory(out)
        except BaseException:
            # Manifest off, archive back, manifest back: the same order as above.
            for target, path in reversed(list(zip(targets, staged))):
                if not os.path.lexists(path) and os.path.lexists(target):
                    os.unlink(target)
            for target, previous in zip(targets, kept):
                if os.path.lexists(previous):
                    os.rename(previous, target)
            raise
    finally:
        shutil.rmtree(stage, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--rev", required=True, help="the commit to export")
    parser.add_argument("--out", required=True, help="an existing directory to write into")
    args = parser.parse_args()
    os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir))
    commit = git("rev-parse", "--verify", args.rev + "^{commit}")
    files = exported_files(commit)
    if not any(item["path"] == PLUGIN_YAML for item in files):
        sys.exit("export-orbit-plugin: %s has no %s" % (commit, PLUGIN_YAML))
    version = adapter_version(commit)
    for item in files:
        if PRIVATE_ID.search(git("cat-file", "blob", item["blob"], raw=True)):
            sys.exit("export-orbit-plugin: %s names a private task id" % item["path"])
    archive = git("archive", "--format=tar.gz", "--prefix=canon-adapter/", commit, "--",
                  *[item["path"] for item in files], raw=True)
    manifest = {
        "schema_version": 1,
        "plugin": "canon",
        "version": version,
        "canon_commit": commit,
        "adapter_tree": git("rev-parse", commit + ":plugin/.orbit-plugin"),
        "binary": {
            "revision": commit,
            "package": "canon",
            "obtain": "cargo install --git %s --rev %s --locked canon" % (REPOSITORY, commit),
        },
        "archive": {"name": ARCHIVE, "sha256": hashlib.sha256(archive).hexdigest(),
                    "bytes": len(archive), "prefix": "canon-adapter/"},
        "plugin_dir": "canon-adapter/plugin",
        "excluded": EXCLUDED,
        "check": [
            "orbit plugin validate canon-adapter/plugin",
            "orbit plugin test canon-adapter/plugin --grant fs,orbit_tools,agent_tools",
        ],
        "goldens": {
            "shipped": False,
            "path": GOLDENS,
            "note": "orbit plugin test needs goldens at this path; the runner supplies its own",
        },
        "files": files,
    }
    described = (json.dumps(manifest, indent=2) + "\n").encode("utf-8")
    try:
        publish(args.out, [(ARCHIVE, archive), (MANIFEST, described)])
    except OSError as error:
        sys.exit("export-orbit-plugin: cannot write the export: %s" % error)
    print("%s %s" % (manifest["archive"]["sha256"], os.path.join(args.out, ARCHIVE)))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except bounded_run.Cancelled as cancelled:
        print("export-orbit-plugin: cancelled by signal %d" % cancelled.signum, file=sys.stderr)
        sys.exit(128 + cancelled.signum)
