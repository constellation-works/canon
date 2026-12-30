#!/usr/bin/env python3
"""Check that no document runs a downloaded install.sh before verifying it.

Reads the shell blocks and inline code of user, wiki and release documents. A
`curl` of a URL must be HTTPS-only, redirects included, and must not feed a
shell. A block that runs `install.sh` for a release must first verify the
signature of the checksum list, check the manifest digest and release identity,
compare install.sh with that list, and stop at the first failure.
`crates/canon/tests/install_doc.rs` runs the blocks.
"""

from pathlib import Path
import re

ROOT = Path(__file__).resolve().parent.parent
PATTERNS = ("*.md", "docs/*.md", "docs/reference/**/*.md", "npm/*.md", "plugin/**/*.md", "wiki/*.md")
# Generated from released changes, so it describes commands and gives none.
SKIPPED = {"CHANGELOG.md"}
HTTPS_ONLY = ("--proto '=https'", "--proto-redir '=https'")
# A fence left open runs to the end, so its commands are still read.
FENCE = re.compile(r"^[ \t]*(```+|~~~+)[^\n]*\n(.*?)(?:^[ \t]*\1[ \t]*$|\Z)", re.M | re.S)
RUNS = re.compile(r"\b(?:sh|bash)\s+[^\s|;&]*install\.sh\"?\s+(?!--help\b)[^\s`]")

def digest_check(name):
    """Require the computed digest, literal filename, exact comparison and failure exit."""
    pattern = name.replace(".", r"\.")
    test = (
        f"""test "$(openssl dgst -sha256 -r {name} | cut -d ' ' -f 1)  {name}" = """
        f"""\"$(grep ' {pattern}$' canon-checksums.txt)" || """
    )
    return re.compile(r"^[ \t]*" + re.escape(test) + r"\{ echo '[^'\n]+' >&2; exit 1; \}$", re.M)


def reconstruction():
    """The bootstrap must reconstruct both files exactly as the standalone installer does."""
    installer = (ROOT / "install.sh").read_text(encoding="utf-8")
    start = installer.index('LC_ALL=C awk -v tag="$version"')
    end = installer.index("' checksums > expected-release &&", start)
    script = installer[start:end] + "' canon-checksums.txt > expected-release"
    lines = [re.escape(line.strip()) for line in script.splitlines()]
    return re.compile(r"^[ \t]*" + r"\n[ \t]*".join(lines) + "$", re.M)


STEPS = (
    ("set -e", re.compile(r"^\s*set -eu?\b", re.M)),
    ("verify the signature of canon-checksums.txt", re.compile(
        r"^\s*openssl dgst -sha256 -verify \S+ -signature canon-checksums\.txt\.sig "
        r"canon-checksums\.txt$", re.M)),
    ("compare canon-release.txt with canon-checksums.txt", digest_check("canon-release.txt")),
    ("reconstruct the release identity", reconstruction()),
    ("check the signed asset list", re.compile(r"^\s*cmp expected-list canon-checksums\.txt$", re.M)),
    ("check the release identity", re.compile(r"^\s*cmp expected-release canon-release\.txt$", re.M)),
    ("compare install.sh with canon-checksums.txt", digest_check("install.sh")),
)


def commands(text):
    """Each fenced block, then each inline code span, with continued lines joined."""
    blocks = [match[2] for match in FENCE.finditer(text)]
    spans = re.findall(r"`([^`\n]+)`", FENCE.sub("", text))
    for code in blocks + spans:
        code = re.sub(r"\\\n\s*", "", code)
        yield re.sub(r"\|\|\n\s*", "|| ", code)


def problems(code):
    for line in code.splitlines():
        # Any `curl` with an argument, a flag, URL or quoted variable first.
        if not re.search(r"\bcurl\s+\S", line):
            continue
        if any(flag not in line for flag in HTTPS_ONLY):
            yield "curl without " + " ".join(HTTPS_ONLY)
        if re.search(r"\|\s*(?:sudo\s+)?(?:sh|bash)\b", line):
            yield "curl piped into a shell"
    run = RUNS.search(code)
    if not run:
        return
    position = 0
    for name, step in STEPS:
        found = step.search(code, position, run.start())
        if not found:
            yield f"install.sh runs without first having: {name}"
            return
        position = found.end()


def main():
    errors = []
    documents = sorted({path for pattern in PATTERNS for path in ROOT.glob(pattern)})
    for path in documents:
        if path.name in SKIPPED:
            continue
        for code in commands(path.read_text(encoding="utf-8")):
            errors += [f"{path.relative_to(ROOT)}: {problem}" for problem in problems(code)]
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"install commands: {len(documents)} documents checked")


if __name__ == "__main__":
    main()
