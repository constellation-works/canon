#!/usr/bin/env python3
"""Detect unbounded test child calls; compare sites with a shrinking baseline.

Rust is scanned conservatively: any zero-argument output/status/spawn method
is a possible Command call. Rust test files are the integration tests under
crates/*/tests and the unit tests under crates/*/src/**/tests. Comments and
literals are ignored. Python uses its AST, including multiline calls, module
aliases and names imported from subprocess, each resolved in its lexical scope
by `scripts/python_scope/`; a missing or None timeout is unbounded. This is not
a process lifecycle verifier.
"""
import ast
from collections import Counter
import hashlib
from pathlib import Path
import re
import sys

# `python3 -I` leaves the script's directory off sys.path, so add it for the package,
# and write no bytecode cache into the repository.
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from python_scope import Bindings  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts/test-children.baseline"
RUST_TOKEN = re.compile(
    r'//[^\n]*|/\*|'
    r'(?:br|r)(?P<hash>\#*)".*?"(?P=hash)|'
    r'(?:b|c)?"(?:\\.|[^"\\])*"|'
    r"(?:b)?'(?:\\.|[^'\\\n])'",
    re.DOTALL,
)
RUST_CALL = re.compile(r'\.\s*(output|status|spawn)\s*\(\s*\)')
PYTHON_CALLS = {"run", "Popen", "check_output", "check_call", "call"}


def rust_tokens(source):
    """Yield comment and literal spans, including nested block comments."""
    position = 0
    while match := RUST_TOKEN.search(source, position):
        start, end = match.span()
        if match.group() == '/*':
            depth = 1
            while depth and end < len(source):
                pair = source[end:end + 2]
                if pair == '/*':
                    depth += 1
                    end += 2
                elif pair == '*/':
                    depth -= 1
                    end += 2
                else:
                    end += 1
        yield start, end
        position = end


def mask_rust(source):
    masked = list(source)
    for start, end in rust_tokens(source):
        for position in range(start, end):
            if masked[position] != '\n':
                masked[position] = ' '
    return ''.join(masked)


RUST_TEST_GLOBS = ("*/tests/**/*.rs", "*/src/**/tests/**/*.rs")


class Calls(Bindings):
    """Also collect each call, with its scope."""

    def __init__(self):
        super().__init__(("subprocess",))
        self.calls = []

    def visit_Call(self, node):
        self.calls.append((self.scope, node))
        self.generic_visit(node)


def subprocess_call(func, scope):
    """Name the `PYTHON_CALLS` function that `func` may be when read in `scope`, or None."""
    if isinstance(func, ast.Attribute) and isinstance(func.value, ast.Name):
        if func.attr in PYTHON_CALLS and ("subprocess", None) in scope.bindings(func.value.id):
            return func.attr
    if isinstance(func, ast.Name):
        members = [member for _, member in scope.bindings(func.id) if member in PYTHON_CALLS]
        if members:
            return members[-1]
    return None


def has_effective_timeout(call):
    """A timeout keyword counts unless it is the literal None; **kwargs cannot be proven."""
    return any(keyword.arg == "timeout"
               and not (isinstance(keyword.value, ast.Constant) and keyword.value.value is None)
               for keyword in call.keywords)


def canonical_dump(node):
    """Render an AST like Python 3.13+ ast.dump(), identically on every version.

    ast.dump() shows empty list fields as `[]` through 3.12 and omits them from
    3.13, which changes the digest of an identical call. Empty lists and unset
    optional fields are left out here; every other value keeps its field name.
    Leaf values use ascii(), not repr(): repr() escapes a code point only when
    the interpreter's Unicode database classes it as unprintable, which differs
    between versions, while ascii() escapes every non-ASCII code point by value.
    """
    if isinstance(node, ast.AST):
        fields = []
        for name in node._fields:
            value = getattr(node, name, None)
            if value == [] or (value is None and getattr(type(node), name, ...) is None):
                continue
            fields.append(f"{name}={canonical_dump(value)}")
        return f"{type(node).__name__}({', '.join(fields)})"
    if isinstance(node, list):
        return f"[{', '.join(canonical_dump(item) for item in node)}]"
    return ascii(node)


def identity(relative, name, content):
    digest = hashlib.sha256(content.encode()).hexdigest()
    return f"{relative}:{name}:{digest}"


def statement_start(masked, position):
    """Return where the statement containing position begins.

    Closed groups before position (call arguments and any blocks inside them)
    stay in the statement. A block followed by a method or field access is
    also part of the expression; other outer braces remain boundaries.
    """
    groups = []
    for index in range(position - 1, -1, -1):
        char = masked[index]
        block_receiver = (char == '}' and masked[index + 1:position + 1].lstrip().startswith('.'))
        if char in ')]' or (char == '}' and (groups or block_receiver)):
            groups.append(char)
        elif char in '([{' and groups:
            groups.pop()
        elif not groups and char in ';{}':
            return index + 1
    return 0


def rust_statement(source, masked, match):
    # Delimiters in comments and literals were masked, so they cannot split a
    # statement. Preserve literal bytes and token boundaries in the identity.
    start = statement_start(masked, match.start())
    end = masked.find(";", match.end())
    if end < 0:
        end = match.end()
    statement = source[start:end]
    tokens = []
    position = 0
    for start, end in rust_tokens(statement):
        tokens.extend(re.findall(r"\w+|[^\s]", statement[position:start]))
        token = statement[start:end]
        if not token.startswith(("//", "/*")):
            tokens.append(token)
        position = end
    tokens.extend(re.findall(r"\w+|[^\s]", statement[position:]))
    return repr(tokens)


def sites():
    found = []
    rust_paths = {path for pattern in RUST_TEST_GLOBS
                  for path in (ROOT / "crates").glob(pattern)}
    for path in sorted(rust_paths):
        relative = path.relative_to(ROOT)
        if relative.parts[:4] == ("crates", "canon", "tests", "support"):
            continue
        source = path.read_text()
        masked = mask_rust(source)
        for match in RUST_CALL.finditer(masked):
            line = masked.count('\n', 0, match.start()) + 1
            name = match.group(1)
            found.append((identity(relative, name, rust_statement(source, masked, match)),
                          f"{relative}:{line}:{name}"))
    for path in sorted((ROOT / "plugin/.orbit-plugin/tests").glob("*.py")):
        relative = path.relative_to(ROOT)
        source = path.read_text()
        tree = ast.parse(source, filename=str(relative))
        exempt = set()
        if path.name == "support.py":
            for node in tree.body:
                if (isinstance(node, ast.ClassDef) and node.name == "Child") or (
                    isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
                    and node.name == "run_native"
                ):
                    exempt.update(ast.walk(node))
        calls = Calls()
        calls.read(tree)
        for scope, node in calls.calls:
            if node in exempt:
                continue
            name = subprocess_call(node.func, scope)
            if name and not has_effective_timeout(node):
                found.append((identity(relative, name, canonical_dump(node)),
                              f"{relative}:{node.lineno}:{name}"))
    return found


def main():
    found = sites()
    baseline = [line.strip() for line in BASELINE.read_text().splitlines()
                if line.strip() and not line.startswith('#')]
    remaining = Counter(baseline)
    new = []
    for key, location in found:
        if remaining[key]:
            remaining[key] -= 1
        else:
            new.append((key, location))
    for key, location in sorted(new, key=lambda site: site[1]):
        print(f"{location}: unbounded test child call (not in baseline) [identity: {key}]",
              file=sys.stderr)
    stale = list(remaining.elements())
    for entry in sorted(stale):
        print(f"{entry}: stale test-child baseline entry", file=sys.stderr)
    return int(bool(new or stale))


if __name__ == '__main__':
    sys.exit(main())
