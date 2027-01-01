#!/usr/bin/env python3
"""Mirror the canon skill into the plugin, and check the plugin agrees with itself.

skills/canon/ is the skill's one source (STD-11 R2). Run without arguments,
this copies it to plugin/skills/canon/ byte for byte and removes any file the
source no longer has. Both copies must be plain trees: a link or special file
in either, or a link or plain file where a directory belongs, is reported and
nothing is mirrored.
Each directory is opened once, without following a link, and stays open to the
last write. Before each change, every name from the repository root down must
still lead to the directory or file that was checked, or the sync stops there
(STD-05 R6, R7). Another process may rename entries at any time; only a rename between
that test and the one system call after it goes unseen, because unlink, rmdir,
mkdir and open take a name. With --check it writes nothing and fails on:

- a mirrored file that differs, is missing or is extra, or a copy that is not a
  plain tree;
- a manifest or marketplace entry whose name is not `canon`, or whose version
  is not the workspace version in Cargo.toml ([workspace.package] version);
- an MCP entry, in plugin/.mcp.json (Claude Code), the Codex manifest's
  mcpServers or plugin/mcp.json (Antigravity), other than `canon mcp`, the
  binary found on PATH;
- a JSON file that is unreadable, or holds another shape than the object, list
  or entry expected at the place the failure names.

Each failure is one line on stderr, and any failure exits 1.
"""

import argparse
import json
import os
import pathlib
import stat
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
# Both trees, relative to ROOT.
SOURCE = pathlib.PurePosixPath("skills/canon")
MIRROR = pathlib.PurePosixPath("plugin/skills/canon")
NAME = "canon"
SERVER = {"command": "canon", "args": ["mcp"]}
# Each manifest that carries the plugin's name and version.
MANIFESTS = (
    "plugin/.claude-plugin/plugin.json",
    "plugin/.codex-plugin/plugin.json",
    "plugin/plugin.json",
)
# Each file holding an MCP entry, and the key that holds its servers.
SERVERS = (
    ("plugin/.mcp.json", "mcpServers"),
    ("plugin/.codex-plugin/plugin.json", "mcpServers"),
    ("plugin/mcp.json", "mcpServers"),
)
MARKETPLACES = (".claude-plugin/marketplace.json", ".agents/plugins/marketplace.json")


def identity(status):
    """What tells one entry from another that takes its name."""
    return status.st_dev, status.st_ino, stat.S_IFMT(status.st_mode)


class Tree:
    """One copy of the skill, read whole, with each of its directories held open.

    `handles` maps each directory from ROOT down, by path below ROOT, to its
    descriptor. `files` maps each file, by path below `top`, to its identity and
    bytes. A missing `top` is an empty tree. Each entry that is neither a
    directory nor a plain file is reported, as is a component of `top` that is
    not a directory.
    """

    def __init__(self, top, report):
        self.top = top
        self.report = report
        self.handles = {}
        self.files = {}

    def __enter__(self):
        try:
            self.handles[pathlib.PurePosixPath()] = os.open(ROOT, os.O_RDONLY | os.O_DIRECTORY)
            if all(self.enter(path) for path in (*reversed(self.top.parents[:-1]), self.top)):
                self.visit(self.top)
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        while self.handles:
            os.close(self.handles.popitem()[1])

    def status(self, path):
        """The entry at `path` itself, never what it links to, in its held directory."""
        return os.stat(path.name, dir_fd=self.handles[path.parent], follow_symlinks=False)

    def open(self, path, flags, expected):
        """Open `path` in its held directory, and refuse any entry but the `expected` one."""
        handle = os.open(path.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | flags,
                         dir_fd=self.handles[path.parent])
        if identity(os.fstat(handle)) != expected:
            os.close(handle)
            raise OSError(f"{path} changed while it was read")
        return handle

    def enter(self, path):
        """Hold the directory `path`; False if it is missing, or after reporting a non-directory."""
        try:
            status = self.status(path)
        except FileNotFoundError:
            return False
        if not stat.S_ISDIR(status.st_mode):
            if stat.S_ISREG(status.st_mode):
                self.report(f"{path}: a plain file; a directory is needed here")
            else:
                self.reject(path, status)
            return False
        self.handles[path] = self.open(path, os.O_DIRECTORY, identity(status))
        return True

    def visit(self, directory):
        for name in sorted(os.listdir(self.handles[directory])):
            path = directory / name
            status = self.status(path)
            if stat.S_ISDIR(status.st_mode):
                if self.enter(path):
                    self.visit(path)
            elif stat.S_ISREG(status.st_mode):
                with open(self.open(path, 0, identity(status)), "rb") as file:
                    self.files[path.relative_to(self.top)] = identity(status), file.read()
            else:
                self.reject(path, status)

    def reject(self, path, status):
        link = stat.S_ISLNK(status.st_mode)
        kind = "a link" if link else "not a plain file or directory"
        self.report(f"{path}: {kind}; the skill holds plain files only")

    def contents(self):
        return {relative: data for relative, (_, data) in self.files.items()}

    def require(self, path, expected):
        """Refuse unless the name `path` still leads to the `expected` entry."""
        if identity(self.status(path)) != expected:
            raise OSError(f"{path} changed after it was checked")

    def unchanged(self):
        """Refuse unless every name from ROOT down still leads to what this tree holds."""
        for path, handle in self.handles.items():
            held = identity(os.fstat(handle))
            if path.name:
                self.require(path, held)
            elif identity(os.lstat(ROOT)) != held:
                raise OSError(f"{ROOT} changed after it was checked")
        for relative, (held, _) in self.files.items():
            self.require(self.top / relative, held)

    def remove(self, relative):
        """Remove a file this tree read."""
        path = self.top / relative
        self.unchanged()
        os.unlink(path.name, dir_fd=self.handles[path.parent])
        del self.files[relative]

    def remove_directory(self, path):
        """Remove a directory this tree holds, which must be empty by now."""
        self.unchanged()
        os.rmdir(path.name, dir_fd=self.handles[path.parent])
        os.close(self.handles.pop(path))

    def make_directory(self, path):
        """Create and hold `path`, and each missing directory above it.

        The directory opened must be this user's and empty, as the one just created is, so
        nothing that was there before can change through it.
        """
        if path in self.handles:
            return
        self.make_directory(path.parent)
        self.unchanged()
        os.mkdir(path.name, dir_fd=self.handles[path.parent])
        if (not self.enter(path) or os.listdir(self.handles[path])
                or os.fstat(self.handles[path]).st_uid != os.geteuid()):
            raise OSError(f"{path} changed after it was created")

    def write(self, relative, data):
        """Write a new file, never through an old one: its inode may have another name."""
        path = self.top / relative
        if relative in self.files:
            self.remove(relative)
        self.make_directory(path.parent)
        self.unchanged()
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
        handle = os.open(path.name, flags, 0o666, dir_fd=self.handles[path.parent])
        with open(handle, "wb") as file:
            file.write(data)
            self.files[relative] = identity(os.fstat(handle)), data


def workspace_version():
    with open(ROOT / "Cargo.toml", "rb") as handle:
        return tomllib.load(handle)["workspace"]["package"]["version"]


JSON_TYPES = {
    dict: "an object", list: "a list", str: "a string", bool: "a boolean",
    int: "a number", float: "a number", type(None): "null",
}


def has_type(value, wanted, where, report):
    """Whether `value` is a `wanted`; report the type found at `where` when it is not."""
    if isinstance(value, wanted):
        return True
    report(f"{where}: {JSON_TYPES[type(value)]}, expected {JSON_TYPES[wanted]}")
    return False


def read_json(relative, report):
    """The JSON object in a file, or None once its problem is reported."""
    try:
        document = json.loads((ROOT / relative).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        report(f"{relative}: unreadable: {error}")
        return None
    return document if has_type(document, dict, relative, report) else None


def check_mirror(source, mirror, report):
    for relative in sorted(mirror.keys() - source.keys()):
        report(f"{MIRROR / relative}: extra; run python3 scripts/sync-plugin.py")
    for relative in sorted(source):
        if mirror.get(relative) != source[relative]:
            report(f"{MIRROR / relative}: differs; run python3 scripts/sync-plugin.py")


def check_manifests(report):
    version = workspace_version()
    for relative in MANIFESTS:
        manifest = read_json(relative, report)
        if manifest is None:
            continue
        if manifest.get("name") != NAME:
            report(f"{relative}: name {manifest.get('name')!r}, expected {NAME!r}")
        if manifest.get("version") != version:
            report(f"{relative}: version {manifest.get('version')!r}, Cargo.toml has {version!r}")
    for relative in MARKETPLACES:
        marketplace = read_json(relative, report)
        if marketplace is None:
            continue
        plugins = marketplace.get("plugins", [])
        if not has_type(plugins, list, f"{relative}: plugins", report):
            continue
        objects = [
            entry for index, entry in enumerate(plugins)
            if has_type(entry, dict, f"{relative}: plugins[{index}]", report)
        ]
        entries = [entry for entry in objects if entry.get("name") == NAME]
        if len(entries) != 1:
            report(f"{relative}: {len(entries)} entries named {NAME!r}, expected 1")
        for entry in entries:
            if "version" in entry and entry["version"] != version:
                report(f"{relative}: version {entry['version']!r}, Cargo.toml has {version!r}")


def check_servers(report):
    for relative, key in SERVERS:
        document = read_json(relative, report)
        if document is None:
            continue
        servers = document.get(key, {})
        if not has_type(servers, dict, f"{relative}: {key}", report):
            continue
        if set(servers) != {NAME}:
            report(f"{relative}: servers {sorted(servers)}, expected [{NAME!r}]")
            continue
        if not has_type(servers[NAME], dict, f"{relative}: {key}.{NAME}", report):
            continue
        entry = dict(servers[NAME])
        if entry.pop("type", "stdio") != "stdio" or entry != SERVER:
            report(f"{relative}: the {NAME!r} server is not `canon mcp` over stdio")


def sync(source, mirror):
    """Make the `mirror` tree hold exactly the files of `source`."""
    for relative in sorted(mirror.files.keys() - source.keys()):
        mirror.remove(relative)
    kept = {MIRROR / parent for relative in source for parent in relative.parents}
    for path in sorted(mirror.handles, reverse=True):
        if path.is_relative_to(MIRROR) and path not in kept:
            mirror.remove_directory(path)
    held = mirror.contents()
    for relative in sorted(source):
        if held.get(relative) != source[relative]:
            mirror.write(relative, source[relative])
    mirror.unchanged()


def mirror_skill(check, report):
    """Mirror the skill unless `check`, then compare the copies; act only on two plain trees."""
    unsafe = []
    with Tree(SOURCE, unsafe.append) as tree:
        source = tree.contents()
    with Tree(MIRROR, unsafe.append) as tree:
        if not unsafe and pathlib.PurePosixPath("SKILL.md") not in source:
            unsafe.append(f"{SOURCE}/SKILL.md: missing; it is the skill's source")
        if not unsafe and not check:
            sync(source, tree)
    # Read again by name: the directories written to must still be the mirror.
    if not unsafe:
        with Tree(MIRROR, unsafe.append) as tree:
            mirror = tree.contents()
    for problem in unsafe:
        report(problem)
    if not unsafe:
        check_mirror(source, mirror, report)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing; fail on any drift")
    args = parser.parse_args()
    failures = []
    try:
        mirror_skill(args.check, failures.append)
    except OSError as error:
        failures.append(f"the skill could not be mirrored: {error}")
    check_manifests(failures.append)
    check_servers(failures.append)
    # The Codex manifest is read by both checks; name its problem once.
    failures = list(dict.fromkeys(failures))
    if failures:
        print("\n".join(failures), file=sys.stderr)
        print(f"plugin: {len(failures)} problem(s)", file=sys.stderr)
        return 1
    print("plugin: ok (skill mirrored, versions and MCP entries agree)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
