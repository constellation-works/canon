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

Refuses with exit 1 when the commit has no adapter, when an exported file names a private
task id, or when Git fails. Git runs through `scripts/bounded_run/`, which stops its whole
process group after `GIT_TIMEOUT` seconds per command; SIGTERM, SIGHUP or SIGINT while Git
runs exits 128 plus the signal number.
"""

import argparse
import hashlib
import json
import os
import re
import sys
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


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--rev", required=True, help="the commit to export")
    parser.add_argument("--out", required=True, help="an existing directory to write into")
    args = parser.parse_args()
    os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir))
    commit = git("rev-parse", "--verify", args.rev + "^{commit}")
    files = exported_files(commit)
    if not any(item["path"] == "plugin/.orbit-plugin/plugin.yaml" for item in files):
        sys.exit("export-orbit-plugin: %s has no plugin/.orbit-plugin/plugin.yaml" % commit)
    for item in files:
        if PRIVATE_ID.search(git("cat-file", "blob", item["blob"], raw=True)):
            sys.exit("export-orbit-plugin: %s names a private task id" % item["path"])
    archive = git("archive", "--format=tar.gz", "--prefix=canon-adapter/", commit, "--",
                  *[item["path"] for item in files], raw=True)
    archive_path = os.path.join(args.out, ARCHIVE)
    with open(archive_path, "wb") as handle:
        handle.write(archive)
    version = re.search(r"^  version: (\S+)$",
                        git("show", commit + ":plugin/.orbit-plugin/plugin.yaml"),
                        re.MULTILINE).group(1)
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
    with open(os.path.join(args.out, MANIFEST), "w", encoding="utf-8") as handle:
        json.dump(manifest, handle, indent=2)
        handle.write("\n")
    print("%s %s" % (manifest["archive"]["sha256"], archive_path))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except bounded_run.Cancelled as cancelled:
        print("export-orbit-plugin: cancelled by signal %d" % cancelled.signum, file=sys.stderr)
        sys.exit(128 + cancelled.signum)
