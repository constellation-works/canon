#!/usr/bin/env python3
"""Detect unbounded test child calls; compare sites with a shrinking baseline.

Rust is scanned conservatively: any zero-argument output/status/spawn method
is a possible Command call. Rust test files are the integration tests under
crates/*/tests and the unit tests under crates/*/src/**/tests. Comments and
literals are ignored. Python uses its AST, including multiline calls. This is
not a process lifecycle verifier.
"""
import ast
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts/test-children.baseline"
RUST_TOKEN = re.compile(
    r'//[^\n]*|/\*(?:[^*]|\*(?!/))*\*/|'
    r'(?:br|r)(?P<hash>\#*)".*?"(?P=hash)|'
    r'(?:b|c)?"(?:\\.|[^"\\])*"|'
    r"(?:b)?'(?:\\.|[^'\\\n])'",
    re.DOTALL,
)
RUST_CALL = re.compile(r'\.\s*(output|status|spawn)\s*\(\s*\)')
PYTHON_CALLS = {"run", "Popen", "check_output", "check_call", "call"}


def mask_rust(source):
    def mask(match):
        return ''.join('\n' if char == '\n' else ' ' for char in match.group())
    return RUST_TOKEN.sub(mask, source)


RUST_TEST_GLOBS = ("*/tests/**/*.rs", "*/src/**/tests/**/*.rs")


def sites():
    found = []
    rust_paths = {path for pattern in RUST_TEST_GLOBS
                  for path in (ROOT / "crates").glob(pattern)}
    for path in sorted(rust_paths):
        relative = path.relative_to(ROOT)
        if relative.parts[:4] == ("crates", "canon", "tests", "support"):
            continue
        source = mask_rust(path.read_text())
        for match in RUST_CALL.finditer(source):
            line = source.count('\n', 0, match.start()) + 1
            found.append(f"{relative}:{line}:{match.group(1)}")
    for path in sorted((ROOT / "plugin/.orbit-plugin/tests").glob("*.py")):
        relative = path.relative_to(ROOT)
        tree = ast.parse(path.read_text(), filename=str(relative))
        exempt = set()
        if path.name == "support.py":
            for node in tree.body:
                if (isinstance(node, ast.ClassDef) and node.name == "Child") or (
                    isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
                    and node.name == "run_native"
                ):
                    exempt.update(ast.walk(node))
        for node in ast.walk(tree):
            if (isinstance(node, ast.Call) and node not in exempt
                and isinstance(node.func, ast.Attribute)
                and isinstance(node.func.value, ast.Name)
                and node.func.value.id == "subprocess"
                and node.func.attr in PYTHON_CALLS
                and not any(keyword.arg == "timeout" for keyword in node.keywords)):
                found.append(f"{relative}:{node.lineno}:{node.func.attr}")
    return found


def main():
    found = sites()
    baseline = [line.strip() for line in BASELINE.read_text().splitlines()
                if line.strip() and not line.startswith('#')]
    if len(found) != len(set(found)) or len(baseline) != len(set(baseline)):
        print("duplicate test-child site or baseline entry", file=sys.stderr)
        return 1
    new = set(found) - set(baseline)
    stale = set(baseline) - set(found)
    for entry in sorted(new):
        print(f"{entry}: unbounded test child call (not in baseline)", file=sys.stderr)
    for entry in sorted(stale):
        print(f"{entry}: stale test-child baseline entry", file=sys.stderr)
    return int(bool(new or stale))


if __name__ == '__main__':
    sys.exit(main())
