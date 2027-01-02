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

The install pins are the version and source commit that the skill, the plugin
README and the wiki tell a user to install. They cannot be the version being
released: its commit ID and npm package do not exist yet. So all of them must
name one version and one commit, and the version is the workspace's or the
release before it in CHANGELOG.md, past any section that DO_NOT_INSTALL opens: a
version that was never published, or published broken. That passes between the
version bump and RELEASING.md's "Move the install pins", and fails at the next
bump when that step was forgotten. The commit must be the tag's when the tag is
in this checkout; the gate says when it is not. The Orbit adapter has a pin of
its own, `CANON_COMMIT`, which both plugin READMEs must name. Each way to install
is found by its fixed text, so one that lost its pin fails. No network is used.
"""

import json
import pathlib
import re
import sys
from collections import Counter

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import bounded_run  # noqa: E402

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

# The ways to install canon: the fixed text that finds one, the full pin that must
# follow, and what it pins. The Orbit adapter's commit is a pin of its own.
SEMVER = r"(\d+\.\d+\.\d+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?)"
VERSION = SEMVER + r"(?!\.?[\w+-])"
COMMIT = r"([0-9a-f]{40})(?![\w-])"
CARGO = "cargo install --git https://github.com/constellation-works/canon"
ROUTES = {
    "npm": ("@orbit-tools/canon", "@" + VERSION, "version"),
    "release": ("/canon/releases/", "tag/v" + VERSION, "version"),
    "docs": ("/canon/blob/", "v" + VERSION + "/", "version"),
    "guide": ("/canon/blob/", COMMIT + "/", "commit"),
    "tag": ("version=", "v" + VERSION, "version"),
    "build": (CARGO, " --rev " + COMMIT, "commit"),
    "adapter": (CARGO, " --rev " + COMMIT, "adapter"),
}
ROUTE_START = re.compile("|".join(sorted({re.escape(start) for start, _, _ in ROUTES.values()})))
# Each file with routes, and its routes in file order. This mirrors the
# RELEASING.md version table.
INSTALL_ROUTES = {
    "skills/canon/SKILL.md": ("npm", "guide", "tag", "build"),
    "plugin/skills/canon/SKILL.md": ("npm", "guide", "tag", "build"),
    "plugin/README.md": ("npm", "guide", "tag", "build", "adapter"),
    "wiki/Home.md": ("release", "npm", *["docs"] * 6),
    "plugin/.orbit-plugin/README.md": ("adapter",),
}
# A command with a place for the commit, which nobody can run: no route.
TEMPLATE = CARGO + " --rev <commit> --locked canon"
PROSE_VERSION = re.compile(r"\b(?:[Cc]anon v?|from the )" + SEMVER)
ADAPTER_PIN = "plugin/.orbit-plugin/lib/canon_orbit/canon_cli.py"
DO_NOT_INSTALL = "**Do not install this version:**"
GIT_TIMEOUT = 10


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


def installable(changelog, expected):
    """The versions a pin may name: `expected` and the newest release below it, each unless the
    first line of its CHANGELOG.md section is DO_NOT_INSTALL."""
    sections = re.split(rf"(?m)^## {SEMVER} - .*$", changelog)
    marked = {
        version
        for version, body in zip(sections[1::2], sections[2::2])
        if body.lstrip().startswith(DO_NOT_INSTALL)
    }
    below = [
        version
        for version in sections[1::2]
        if version not in marked and version_tuple(version) < version_tuple(expected)
    ]
    newest = sorted(below, key=version_tuple)[-1:]
    return [version for version in [expected, *newest] if version not in marked]


def odd_ones(kind, pins):
    """`(the value most places name, problems for the places that name another)`."""
    if not pins:
        return None, []
    common = Counter(value for _, value in pins).most_common(1)[0][0]
    return common, [
        f"{rel}: installs {kind} {value}, but the other places install {common}"
        for rel, value in dict.fromkeys(pins)
        if value != common
    ]


def route_pins(rel, text, names):
    """`(pins, problems)` for the routes `names` in a file, each pin as `(what it pins, value)`."""
    text = text.replace(TEMPLATE, "")
    found = list(ROUTE_START.finditer(text))
    have, want = [match.group() for match in found], [ROUTES[name][0] for name in names]
    if have != want:
        return [], [
            f"{rel}: has {have.count(start)} of `{start}`, expected {want.count(start)}"
            for start in dict.fromkeys(want + have)
            if have.count(start) != want.count(start)
        ] or [f"{rel}: its install routes are not in the order of INSTALL_ROUTES"]
    pins, problems = [], []
    for match, name in zip(found, names):
        start, pin, kind = ROUTES[name]
        value = re.compile(pin).match(text, match.end())
        if value:
            pins.append((kind, value.group(1)))
        else:
            needs = "version" if kind == "version" else "commit ID"
            line = text.count("\n", 0, match.start()) + 1
            problems.append(f"{rel}: no full {needs} follows `{start}` in line {line}")
    return pins, problems


def _has_git_metadata(root):
    """Whether `root` or an ancestor carries a Git metadata marker."""
    directory = root.resolve()
    return any(
        (candidate / ".git").exists() or (candidate / ".git").is_symlink()
        for candidate in (directory, *directory.parents)
    )


def _local_tag_commit(root, tag):
    """Return a tag's commit, or `None` only when its checkout or ref is absent."""
    listed = bounded_run.git_run(
        "for-each-ref", "--format=%(refname)", tag, root=root, timeout=GIT_TIMEOUT
    )
    if listed.returncode != 0:
        detail = listed.stderr.decode("utf-8", "replace").strip() or "no error output"
        if "not a git repository" in detail and not _has_git_metadata(root):
            return None
        raise bounded_run.GitError(
            f"`git for-each-ref {tag}` exited {listed.returncode}: {detail}"
        )

    if tag not in listed.stdout.decode("utf-8", "replace").splitlines():
        symbolic = bounded_run.git_run(
            "symbolic-ref", "--quiet", "--no-recurse", tag, root=root, timeout=GIT_TIMEOUT
        )
        if symbolic.returncode == 1:
            probe = bounded_run.git_run(
                "show-ref", "--verify", "--quiet", tag, root=root, timeout=GIT_TIMEOUT
            )
            if probe.returncode == 1:
                return None
            detail = probe.stderr.decode("utf-8", "replace").strip() or "no error output"
            raise bounded_run.GitError(
                f"`git show-ref --verify {tag}` exited {probe.returncode}: {detail}"
            )
        if symbolic.returncode != 0:
            detail = symbolic.stderr.decode("utf-8", "replace").strip() or "no error output"
            raise bounded_run.GitError(
                f"`git symbolic-ref {tag}` exited {symbolic.returncode}: {detail}"
            )

    done = bounded_run.git_run(
        "rev-parse", "--verify", "--quiet", tag + "^{commit}", root=root, timeout=GIT_TIMEOUT
    )
    if done.returncode != 0:
        detail = done.stderr.decode("utf-8", "replace").strip() or "the ref does not resolve to a commit"
        raise bounded_run.GitError(
            f"`git rev-parse --verify {tag}^{{commit}}` exited {done.returncode}: {detail}"
        )
    return done.stdout.decode("ascii", "replace").strip()


def install_pin_problems(root, expected):
    """`(problems, notes)` for the install pins; a note is not a failure."""
    values = re.findall(r'(?m)^CANON_COMMIT = "([^"]*)"$', read(root, ADAPTER_PIN))
    if len(values) != 1 or not re.fullmatch(COMMIT, values[0]):
        return [f"{ADAPTER_PIN}: expected one CANON_COMMIT with a full commit ID"], []
    problems, versions, commits = [], [], []
    for rel, names in INSTALL_ROUTES.items():
        text = read(root, rel)
        pins, wrong = route_pins(rel, text, names)
        problems += wrong
        versions += [(rel, value) for kind, value in pins if kind == "version"]
        commits += [(rel, value) for kind, value in pins if kind == "commit"]
        if names != ("adapter",):
            versions += [(rel, value) for value in PROSE_VERSION.findall(text)]
        if any(kind == "adapter" and value != values[0] for kind, value in pins):
            problems.append(f"{rel}: does not install the adapter's commit {values[0]}")
    version, odd = odd_ones("version", versions)
    problems += odd
    commit, odd = odd_ones("commit", commits)
    problems += odd
    if problems:
        return problems, []
    allowed = installable(read(root, "CHANGELOG.md"), expected)
    if version not in allowed:
        files = ", ".join(dict.fromkeys(rel for rel, _ in versions))
        return [
            f"{files}: install version {version}; for {expected}, CHANGELOG.md allows "
            f"{' or '.join(allowed) or 'no version'} (RELEASING.md, Move the install pins)"
        ], []
    notes = []
    if version != expected:
        notes.append(
            f"the install pins name {version}; move them once {expected} is on GitHub and npm "
            "(RELEASING.md, Move the install pins)"
        )
    tag = f"refs/tags/v{version}"
    tagged = _local_tag_commit(root, tag)
    if tagged is None:
        return [], [*notes, f"skipped comparing commit {commit} with {tag}: not in this checkout"]
    if tagged != commit:
        files = ", ".join(dict.fromkeys(rel for rel, _ in commits))
        return [f"{files}: install commit {commit}, but {tag} is {tagged}"], []
    return [], notes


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
    try:
        pin_problems, notes = install_pin_problems(root, expected)
    except (OSError, ValueError, TypeError, bounded_run.GitError) as err:
        pin_problems, notes = [f"install pins: cannot check: {err}"], []
    problems += pin_problems
    for note in notes:
        print(f"release-versions: note: {note}")
    return report(
        problems,
        f"{expected} in Cargo.toml matches {len(CANON_PACKAGES)} canon lockfile packages "
        f"and {len(SHIPPED)} shipped manifest fields; "
        f"{len(INSTALL_ROUTES)} files with install pins agree",
    )


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv))
    except bounded_run.Cancelled as cancelled:
        print(f"release-versions: cancelled by signal {cancelled.signum}", file=sys.stderr)
        sys.exit(128 + cancelled.signum)
