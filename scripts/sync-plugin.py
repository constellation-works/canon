#!/usr/bin/env python3
"""Mirror the canon skill into the plugin, and check the plugin agrees with itself.

skills/canon/ is the skill's one source (STD-11 R2). Run without arguments,
this copies it to plugin/skills/canon/ byte for byte and removes any file the
source no longer has. Both copies must be plain trees: a link or special file
in either, or a link on the way to one, is reported and nothing is mirrored.
Every read and write opens each directory below the repository root without
following a link (STD-05 R6, R7). With --check it writes nothing and fails on:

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
import contextlib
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


@contextlib.contextmanager
def directory(path, create=False):
    """A descriptor for the directory `path` below ROOT, reached without following a link."""
    handle = os.open(ROOT, os.O_RDONLY | os.O_DIRECTORY)
    try:
        for part in path.parts:
            if create:
                with contextlib.suppress(FileExistsError):
                    os.mkdir(part, dir_fd=handle)
            inner = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=handle)
            os.close(handle)
            handle = inner
        yield handle
    finally:
        os.close(handle)


def mode_of(name, handle):
    """The mode of the entry `name` itself, never of what it links to."""
    return os.stat(name, dir_fd=handle, follow_symlinks=False).st_mode


def read_tree(top, report):
    """The bytes of each file under `top`, by relative path; empty when `top` is missing.

    Each entry that is neither a directory nor a plain file is reported, and so
    is a component of `top` that is not a directory.
    """
    found = {}

    def reject(path, mode):
        kind = "a link" if stat.S_ISLNK(mode) else "not a plain file or directory"
        report(f"{path}: {kind}; the skill holds plain files only")

    def visit(path):
        with directory(path) as handle:
            for name in sorted(os.listdir(handle)):
                mode = mode_of(name, handle)
                if stat.S_ISDIR(mode):
                    visit(path / name)
                elif stat.S_ISREG(mode):
                    entry = os.open(name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=handle)
                    with open(entry, "rb") as file:
                        found[(path / name).relative_to(top)] = file.read()
                else:
                    reject(path / name, mode)

    for path in (*reversed(top.parents[:-1]), top):
        try:
            with directory(path.parent) as handle:
                mode = mode_of(path.name, handle)
        except FileNotFoundError:
            return found
        if not stat.S_ISDIR(mode):
            reject(path, mode)
            return found
    visit(top)
    return found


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


def prune(relative, kept):
    """Remove each directory of the mirror, below `relative`, that is not in `kept`."""
    with directory(MIRROR / relative) as handle:
        for name in os.listdir(handle):
            if stat.S_ISDIR(mode_of(name, handle)):
                prune(relative / name, kept)
                if relative / name not in kept:
                    os.rmdir(name, dir_fd=handle)


def sync(source, mirror):
    """Make the mirror on disk, read as `mirror`, hold exactly the files of `source`."""
    for relative in sorted(mirror.keys() - source.keys()):
        with directory(MIRROR / relative.parent) as handle:
            os.unlink(relative.name, dir_fd=handle)
    with directory(MIRROR, create=True):
        pass
    prune(pathlib.PurePosixPath(), {parent for relative in source for parent in relative.parents})
    for relative in sorted(source):
        if mirror.get(relative) == source[relative]:
            continue
        with directory(MIRROR / relative.parent, create=True) as handle:
            # A new file, never a write through the old one: its inode may have another name.
            if relative in mirror:
                os.unlink(relative.name, dir_fd=handle)
            flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
            with open(os.open(relative.name, flags, 0o666, dir_fd=handle), "wb") as file:
                file.write(source[relative])


def mirror_skill(check, report):
    """Mirror the skill unless `check`, then compare the copies; act only on two plain trees."""
    unsafe = []
    source = read_tree(SOURCE, unsafe.append)
    mirror = read_tree(MIRROR, unsafe.append)
    if not unsafe and pathlib.PurePosixPath("SKILL.md") not in source:
        unsafe.append(f"{SOURCE}/SKILL.md: missing; it is the skill's source")
    if not unsafe and not check:
        sync(source, mirror)
        mirror = read_tree(MIRROR, unsafe.append)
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
