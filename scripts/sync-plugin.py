#!/usr/bin/env python3
"""Mirror the canon skill into the plugin, and check the plugin agrees with itself.

skills/canon/ is the skill's one source (STD-11 R2). Run without arguments,
this copies it to plugin/skills/canon/ byte for byte and removes any file the
source no longer has. With --check it writes nothing and fails on:

- a mirrored file that differs, is missing or is extra, or a link in either copy;
- a manifest or marketplace entry whose name is not `canon`, or whose version
  is not the workspace version in Cargo.toml ([workspace.package] version);
- an MCP entry, in plugin/.mcp.json (Claude Code), the Codex manifest's
  mcpServers or plugin/mcp.json (Antigravity), other than `canon mcp`, the
  binary found on PATH.

Each failure is one line on stderr, and any failure exits 1.
"""

import argparse
import json
import pathlib
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE = ROOT / "skills/canon"
MIRROR = ROOT / "plugin/skills/canon"
NAME = "canon"
SERVER = {"command": "canon", "args": ["mcp"]}
# Each manifest that carries the plugin's name and version.
MANIFESTS = (
    "plugin/.claude-plugin/plugin.json",
    "plugin/.codex-plugin/plugin.json",
    "plugin/plugin.json",
)
# Each file holding an MCP entry, and the keys that lead to its servers.
SERVERS = (
    ("plugin/.mcp.json", ("mcpServers",)),
    ("plugin/.codex-plugin/plugin.json", ("mcpServers",)),
    ("plugin/mcp.json", ("mcpServers",)),
)
MARKETPLACES = (".claude-plugin/marketplace.json", ".agents/plugins/marketplace.json")


def files(directory):
    """Every file and link under directory, relative to it."""
    if not directory.is_dir():
        return set()
    return {
        path.relative_to(directory)
        for path in directory.rglob("*")
        if path.is_file() or path.is_symlink()
    }


def links(directory):
    """Every link under directory, files and directories alike."""
    if not directory.is_dir():
        return []
    return sorted(path for path in directory.rglob("*") if path.is_symlink())


def workspace_version():
    with open(ROOT / "Cargo.toml", "rb") as handle:
        return tomllib.load(handle)["workspace"]["package"]["version"]


def read_json(relative, report):
    try:
        return json.loads((ROOT / relative).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        report(f"{relative}: unreadable: {error}")
        return None


def check_mirror(report):
    source = files(SOURCE)
    mirror = files(MIRROR)
    for link in links(SOURCE) + links(MIRROR):
        report(f"{link.relative_to(ROOT)}: a link; the skill holds plain files only")
    for relative in sorted(mirror - source):
        report(f"{(MIRROR / relative).relative_to(ROOT)}: extra; run python3 scripts/sync-plugin.py")
    for relative in sorted(source):
        target = MIRROR / relative
        if relative not in mirror or target.read_bytes() != (SOURCE / relative).read_bytes():
            report(f"{target.relative_to(ROOT)}: differs; run python3 scripts/sync-plugin.py")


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
        entries = [entry for entry in marketplace.get("plugins", []) if entry.get("name") == NAME]
        if len(entries) != 1:
            report(f"{relative}: {len(entries)} entries named {NAME!r}, expected 1")
        for entry in entries:
            if "version" in entry and entry["version"] != version:
                report(f"{relative}: version {entry['version']!r}, Cargo.toml has {version!r}")


def check_servers(report):
    for relative, keys in SERVERS:
        document = read_json(relative, report)
        if document is None:
            continue
        for key in keys:
            document = document.get(key, {}) if isinstance(document, dict) else {}
        if set(document) != {NAME}:
            report(f"{relative}: servers {sorted(document)}, expected [{NAME!r}]")
            continue
        entry = dict(document[NAME])
        if entry.pop("type", "stdio") != "stdio" or entry != SERVER:
            report(f"{relative}: the {NAME!r} server is not `canon mcp` over stdio")


def sync():
    source = files(SOURCE)
    for relative in sorted(files(MIRROR) - source):
        (MIRROR / relative).unlink()
    for relative in sorted(source):
        target = MIRROR / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes((SOURCE / relative).read_bytes())
    for directory in sorted(MIRROR.rglob("*"), reverse=True):
        if directory.is_dir() and not any(directory.iterdir()):
            directory.rmdir()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing; fail on any drift")
    args = parser.parse_args()
    if not (SOURCE / "SKILL.md").is_file():
        print("skills/canon/SKILL.md: missing; it is the skill's source", file=sys.stderr)
        return 1
    failures = []
    if not args.check:
        sync()
    check_mirror(failures.append)
    check_manifests(failures.append)
    check_servers(failures.append)
    if failures:
        print("\n".join(failures), file=sys.stderr)
        print(f"plugin: {len(failures)} problem(s)", file=sys.stderr)
        return 1
    print("plugin: ok (skill mirrored, versions and MCP entries agree)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
