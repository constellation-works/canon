#!/usr/bin/env python3
"""Run the macOS CI portable-diff detector against fixture repositories.

The detector is the Python heredoc of the `detect` step in
`.github/workflows/ci-macos.yml`. This test extracts it verbatim, so the
workflow and the test cannot drift, and runs it in throwaway Git repositories.
"""

import os
import subprocess
import sys
import tempfile
import textwrap
from pathlib import Path

WORKFLOW = Path(__file__).resolve().parent.parent / ".github/workflows/ci-macos.yml"
MARKER = "python3 -I - <<'PY'\n"

TEXT = b"# Title\n\nPlain text.\n"
BINARY = b"# Title\n\0binary\n"
RUST = b"#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n"
RUST_BINARY = b"#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n\0"
RUST_PATH = "crates/x-core/src/app/sum.rs"


def detector():
    lines = WORKFLOW.read_text().split(MARKER, 1)[1].split("\n")
    body = []
    for line in lines:
        if line.strip() == "PY":
            break
        body.append(line)
    return textwrap.dedent("\n".join(body) + "\n")


def run(args, cwd, **kw):
    return subprocess.run(args, cwd=cwd, check=True, capture_output=True, **kw)


def commit(repo, message):
    run(["git", "add", "-A"], repo)
    run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid",
         "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", message], repo)
    return run(["git", "rev-parse", "HEAD"], repo).stdout.decode().strip()


def portable(script, before, after):
    """Return the detector's verdict for a diff from `before` to `after` files."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        run(["git", "init", "-q"], repo)
        for name, data in before.items():
            (repo / name).parent.mkdir(parents=True, exist_ok=True)
            (repo / name).write_bytes(data)
        base = commit(repo, "base")
        for name in before:
            (repo / name).unlink()
        for name, data in after.items():
            (repo / name).parent.mkdir(parents=True, exist_ok=True)
            (repo / name).write_bytes(data)
        commit(repo, "head")
        out = Path(tmp) / "output"
        env = {**os.environ, "BASE": base, "GITHUB_OUTPUT": str(out)}
        subprocess.run([sys.executable, "-I", "-c", script], cwd=repo, env=env,
                       check=True, capture_output=True)
        return out.read_text().strip() == "portable=true"


CASES = [
    # (name, before, after, expected)
    ("markdown add", {}, {"docs/a.md": TEXT}, True),
    ("markdown modify", {"README.md": TEXT}, {"README.md": TEXT + b"more\n"}, True),
    ("markdown delete", {"npm/a.md": TEXT}, {}, True),
    ("binary markdown add", {}, {"docs/a.md": BINARY}, False),
    ("binary markdown delete", {"README.md": BINARY}, {}, False),
    ("binary markdown modify to binary", {"README.md": TEXT}, {"README.md": BINARY}, False),
    ("binary markdown modify from binary", {"README.md": BINARY}, {"README.md": TEXT}, False),
    ("binary markdown modify both sides", {"docs/a.md": BINARY}, {"docs/a.md": BINARY + b"x"}, False),
    ("rust add", {}, {RUST_PATH: RUST}, True),
    ("binary rust add", {}, {RUST_PATH: RUST_BINARY}, False),
    ("other path", {}, {"src/a.txt": TEXT}, False),
    ("empty diff", {}, {}, False),
    ("mixed text and binary markdown", {}, {"README.md": TEXT, "docs/b.md": BINARY}, False),
]


def main():
    script = detector()
    failed = 0
    for name, before, after, expected in CASES:
        actual = portable(script, before, after)
        if actual != expected:
            failed += 1
            print(f"FAIL {name}: portable={actual}, expected {expected}")
        else:
            print(f"ok   {name}")
    if failed:
        sys.exit(f"{failed} of {len(CASES)} cases failed")


if __name__ == "__main__":
    main()
