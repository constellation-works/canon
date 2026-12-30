#!/usr/bin/env python3
"""scripts/check-release-version.py [root] — the release version gate (RELEASING.md).

Every shipped version must equal `[workspace.package].version` in Cargo.toml
exactly. The gate checks the three canon workspace packages in Cargo.lock,
matched by name among the entries with no `source` (so a registry crate that
shares the version never stands in for one), and the manifest fields in SHIPPED.
A missing, unequal or prefix-matching value fails, and its diagnostic names the
file or package. A file that cannot be read or parsed fails too, so the gate
prints `ok` only when every field matches (STD-04 R10).

For a version above 0.2.0 the gate also fails while either install doc still
carries the pre-manifest notice that no published release carries
`canon-release.txt`: releases through 0.2.0 lack the manifest, so the next
release is the first to carry it and the notice stops being true there.
Retire that notice before the bump (RELEASING.md step 6); the npm package
ships `npm/README.md` immutably.
"""

import json
import pathlib
import re
import sys

CANON_PACKAGES = ("canon", "canon-core", "canon-store")
MARKETPLACE_PLUGIN = "canon"

# (path, parser) for each shipped manifest version field. This mirrors the
# RELEASING.md version table; change both together.
SHIPPED = (
    ("npm/package.json", "json"),
    ("plugin/plugin.json", "json"),
    ("plugin/.claude-plugin/plugin.json", "json"),
    ("plugin/.codex-plugin/plugin.json", "json"),
    (".claude-plugin/marketplace.json", "marketplace"),
    ("plugin/.orbit-plugin/plugin.yaml", "yaml"),
)

# The pre-manifest install notice and the docs that carried it. Releases
# through 0.2.0 lack `canon-release.txt`; above that version the notice is
# stale and must be retired before release (RELEASING.md step 6).
MANIFEST_NOTICE = "No published release carries `canon-release.txt` yet"
NOTICE_FILES = ("docs/reference/install.md", "npm/README.md")
FIRST_MANIFEST_VERSION = (0, 2, 0)


def read(root, rel):
    return (root / rel).read_text(encoding="utf-8")


def workspace_versions(text):
    """The `version` values in the [workspace.package] table of Cargo.toml."""
    values, in_table = [], False
    for line in text.splitlines():
        if line.startswith("["):
            in_table = line.strip() == "[workspace.package]"
            continue
        match = re.fullmatch(r'version\s*=\s*"([^"]*)"\s*(#.*)?', line)
        if in_table and match:
            values.append(match.group(1))
    return values


def workspace_version(text):
    values = workspace_versions(text)
    if len(values) != 1:
        raise ValueError(f"[workspace.package] must hold one version, found {len(values)}")
    return values[0]


def lock_entries(text):
    """Each `[[package]]` entry as {key: [values]} for its name, version and source keys."""
    entries, current = [], None
    for line in text.splitlines():
        if line == "[[package]]":
            current = {}
            entries.append(current)
            continue
        if line.startswith("["):
            current = None
            continue
        match = re.fullmatch(r'(name|version|source) = "([^"]*)"', line)
        if current is not None and match:
            current.setdefault(match.group(1), []).append(match.group(2))
    return entries


def json_version(text):
    data = json.loads(text)
    return [data["version"]] if "version" in data else []


def marketplace_version(text):
    data = json.loads(text)
    entries = [
        plugin for plugin in data.get("plugins", []) if plugin.get("name") == MARKETPLACE_PLUGIN
    ]
    if len(entries) != 1:
        raise ValueError(
            f"expected one plugins entry named {MARKETPLACE_PLUGIN!r}, found {len(entries)}"
        )
    return [entries[0]["version"]] if "version" in entries[0] else []


def yaml_version(text):
    """The `version:` keys directly under the top-level `metadata:` mapping.

    A value is plain, single-quoted or double-quoted without an escape, and may
    have a comment after whitespace. scripts/export-orbit-plugin.py and the
    adapter's unit tests read the manifest through this function, so all three
    accept the same spellings.
    """
    values, in_metadata = [], False
    for line in text.splitlines():
        if line and not line[0].isspace() and not line.startswith("#"):
            in_metadata = re.fullmatch(r"metadata:[ \t]*(?:(?<=[ \t])#.*)?", line) is not None
            continue
        match = re.fullmatch(
            r"""  version:[ \t]+(?:"([^"\\]*)"|'([^']*)'|([^\s"'#]\S*))[ \t]*(?:(?<=[ \t])#.*)?""", line
        )
        if in_metadata and match:
            values.append(next(value for value in match.groups() if value is not None))
    return values


PARSERS = {"json": json_version, "marketplace": marketplace_version, "yaml": yaml_version}


def check_field(label, values, expected):
    if not values:
        return [f"{label}: version is missing"]
    if len(values) > 1:
        return [f"{label}: version appears {len(values)} times"]
    if values[0] != expected:
        return [f"{label}: version is {values[0]!r}, expected {expected!r}"]
    return []


def lock_problems(text, expected):
    entries = lock_entries(text)
    problems = []
    for name in CANON_PACKAGES:
        label = f"Cargo.lock package {name}"
        found = [
            entry for entry in entries if entry.get("name") == [name] and "source" not in entry
        ]
        if len(found) != 1:
            problems.append(f"{label}: expected one workspace entry, found {len(found)}")
            continue
        problems += check_field(label, found[0].get("version", []), expected)
    return problems


def version_tuple(text):
    """The leading `MAJOR.MINOR.PATCH` numbers of a version, or None."""
    match = re.match(r"(\d+)\.(\d+)\.(\d+)", text)
    return tuple(int(part) for part in match.groups()) if match else None


def notice_problems(root, expected):
    """Stale pre-manifest notices in the install docs, for versions above 0.2.0."""
    version = version_tuple(expected)
    if version is None or version <= FIRST_MANIFEST_VERSION:
        return []
    problems = []
    for rel in NOTICE_FILES:
        try:
            text = read(root, rel)
        except OSError as err:
            problems.append(f"{rel}: cannot read: {err}")
            continue
        if MANIFEST_NOTICE in text:
            problems.append(
                f"{rel}: still carries the pre-manifest notice {MANIFEST_NOTICE!r}; "
                f"remove or rewrite it before release {expected}"
            )
    return problems


def report(problems, ok_message):
    if problems:
        for problem in problems:
            print(f"release-versions: {problem}", file=sys.stderr)
        return 1
    print(f"release-versions: ok: {ok_message}")
    return 0


def main(argv):
    root = (
        pathlib.Path(argv[1]) if len(argv) > 1 else pathlib.Path(__file__).resolve().parent.parent
    )
    if not root.is_dir():
        print(
            f"release-versions: cannot check: root {str(root)!r} is not a directory",
            file=sys.stderr,
        )
        return 1
    try:
        expected = workspace_version(read(root, "Cargo.toml"))
    except (OSError, ValueError) as err:
        return report([f"Cargo.toml: cannot read the workspace version: {err}"], "")
    problems = []
    try:
        problems += lock_problems(read(root, "Cargo.lock"), expected)
    except (OSError, ValueError) as err:
        problems.append(f"Cargo.lock: cannot read: {err}")
    for rel, parser in SHIPPED:
        try:
            values = PARSERS[parser](read(root, rel))
        except (OSError, ValueError, TypeError, AttributeError, KeyError) as err:
            problems.append(f"{rel}: cannot read the version: {err}")
            continue
        problems += check_field(rel, values, expected)
    problems += notice_problems(root, expected)
    return report(
        problems,
        f"{expected} in Cargo.toml matches {len(CANON_PACKAGES)} canon lockfile packages "
        f"and {len(SHIPPED)} shipped manifest fields",
    )


if __name__ == "__main__":
    sys.exit(main(sys.argv))
