#!/usr/bin/env python3
"""Refuse new source line-number citations in the docs.

A line number is wrong as soon as the source above it moves, so a document
cites `path#symbol` instead. In every `docs/**/*.md` outside
`docs/standards/`, a citation is a source path followed by `:<line>` or a line
range, or a backticked `:<line>` follow-on to an earlier path.

Citations that predate the rule are listed in `doc-line-citations.baseline`,
one `<document><tab><citation>` line per occurrence. A citation not listed
there fails, so changing a number is a new citation; a listed one that is gone
fails too, so the baseline only shrinks. Whether a cited line still holds the
described code is not checked.

Prints one line per finding and exits 1 when there is one.
"""

from collections import Counter
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts/doc-line-citations.baseline"
LINES = r":\d+(?:[-–—]\d+)?"
CITATION = re.compile(
    rf"[A-Za-z0-9_./-]+\.(?:rs|py|sh|js|toml|yml|yaml){LINES}|(?<=`){LINES}"
)


def citations():
    """Yield `(document, line, citation)` for every citation in the docs."""
    for path in sorted((ROOT / "docs").glob("**/*.md")):
        relative = path.relative_to(ROOT)
        if relative.parts[:2] == ("docs", "standards"):
            continue
        text = path.read_text(encoding="utf-8")
        for number, line in enumerate(text.split("\n"), 1):
            for match in CITATION.finditer(line):
                yield relative.as_posix(), number, match.group()


def main():
    listed = Counter(
        tuple(line.split("\t", 1))
        for line in BASELINE.read_text(encoding="utf-8").splitlines()
        if line and not line.startswith("#")
    )
    found = 0
    new = []
    for document, number, citation in citations():
        found += 1
        if listed[(document, citation)]:
            listed[(document, citation)] -= 1
        else:
            new.append(f"{document}:{number}: new line citation {citation}")
    stale = [
        f"stale baseline entry, remove it: {' '.join(entry)}"
        for entry in sorted(listed.elements())
    ]
    for finding in new + stale:
        print(f"doc-line-citations: {finding}", file=sys.stderr)
    if new:
        print(
            "doc-line-citations: cite code as path#symbol, not by line number",
            file=sys.stderr,
        )
    if new or stale:
        return 1
    print(f"doc-line-citations: ok ({found} baselined citation(s))")
    return 0


if __name__ == "__main__":
    sys.exit(main())
