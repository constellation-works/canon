#!/usr/bin/env python3
"""Reject process creation in gate scripts outside `scripts/bounded_run/`.

A script that manages its own child has to get the deadline, the process-group
sweep, sweep-before-reap and cancellation right again (STD-03 R11 to R15, R22).
`scripts/bounded_run/` does that once, so every other `scripts/**/*.py` starts a
process through it. Refused: `subprocess.run`, `call`, `check_call`,
`check_output`, `Popen`, `getoutput` and `getstatusoutput`; `os.system`,
`popen`, `fork`, `forkpty`, `spawn*`, `posix_spawn*` and `exec*`; through an
aliased module or name too, and a star import of either module. A reference
counts as well as a call. Not checked: the runner package, the template's
`check-source-style.py`, and the `scripts/test-*.py` tests.

This reads import statements and attribute access. Each name is resolved in its
lexical scope by `scripts/python_scope/`, which states what it does not follow.

Prints one line per breach and exits 1 when there is one.
"""
import ast
from pathlib import Path
import sys

# `python3 -I` leaves the script's directory off sys.path, so add it for the package,
# and write no bytecode cache into the repository.
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from python_scope import Bindings  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
RUNNER = "bounded_run"
# Its `git ls-files` listing is rust-cli-template's, so canon keeps it as shipped.
ALLOWED = {"check-source-style.py"}
SUBPROCESS_CALLS = {
    "run", "call", "check_call", "check_output", "Popen", "getoutput", "getstatusoutput",
}
OS_CALLS = {"system", "popen", "fork", "forkpty"}
OS_PREFIXES = ("spawn", "posix_spawn", "exec")
MODULES = ("os", "subprocess")


def creates_process(module, name):
    if module == "subprocess":
        return name in SUBPROCESS_CALLS
    return name in OS_CALLS or name.startswith(OS_PREFIXES)


class Attributes(Bindings):
    """Also collect each attribute read from a plain name, with its scope."""

    def __init__(self):
        super().__init__(MODULES)
        self.attributes = []

    def visit_Attribute(self, node):
        if isinstance(node.value, ast.Name):
            self.attributes.append((self.scope, node))
        self.generic_visit(node)


def process_references(tree):
    """Yield `(line, text)` for each way `tree` reaches a process-creating function."""
    for node in ast.walk(tree):
        if isinstance(node, ast.ImportFrom) and not node.level and node.module in MODULES:
            for alias in node.names:
                if alias.name == "*" or creates_process(node.module, alias.name):
                    yield node.lineno, f"from {node.module} import {alias.name}"
    references = Attributes()
    references.read(tree)
    for scope, node in references.attributes:
        modules = {module for module, member in scope.bindings(node.value.id) if member is None}
        for module in sorted(modules):
            if creates_process(module, node.attr):
                yield node.lineno, f"{module}.{node.attr}"


def checked(path):
    parts = path.relative_to(SCRIPTS).parts
    if parts[0] == RUNNER:
        return False
    return len(parts) > 1 or not (parts[0] in ALLOWED or parts[0].startswith("test-"))


def main():
    breaches = []
    for path in sorted(SCRIPTS.rglob("*.py")):
        if not checked(path):
            continue
        name = path.relative_to(ROOT).as_posix()
        try:
            tree = ast.parse(path.read_bytes(), filename=name)
        except (OSError, SyntaxError, ValueError) as error:
            breaches.append(f"{name}: cannot be checked: {error}")
            continue
        breaches += [
            f"{name}:{line}: {text} creates a process outside scripts/{RUNNER}/"
            for line, text in sorted(process_references(tree))
        ]
    for breach in breaches:
        print(f"script-spawns: {breach}", file=sys.stderr)
    return int(bool(breaches))


if __name__ == "__main__":
    sys.exit(main())
