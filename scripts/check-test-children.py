#!/usr/bin/env python3
"""Detect unbounded test child calls; compare sites with a shrinking baseline.

Rust is scanned conservatively: any zero-argument output/status/spawn method
is a possible Command call. Rust test files are the integration tests under
crates/*/tests and the unit tests under crates/*/src/**/tests. Comments and
literals are ignored. Python uses its AST, including multiline calls, module
aliases and names imported from subprocess; a missing or None timeout is
unbounded. This is not a process lifecycle verifier.
"""
import ast
from collections import Counter
import hashlib
from pathlib import Path
import re
import sys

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


def python_subprocess_names(tree):
    """Local names bound to the subprocess module and to its call functions."""
    modules, functions = set(), {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            modules.update(alias.asname or alias.name for alias in node.names
                           if alias.name == "subprocess")
        elif isinstance(node, ast.ImportFrom) and node.module == "subprocess" and not node.level:
            functions.update({alias.asname or alias.name: alias.name
                              for alias in node.names if alias.name in PYTHON_CALLS})
    return modules, functions


def subprocess_call(func, modules, functions):
    if (isinstance(func, ast.Attribute) and isinstance(func.value, ast.Name)
            and func.value.id in modules and func.attr in PYTHON_CALLS):
        return func.attr
    if isinstance(func, ast.Name):
        return functions.get(func.id)
    return None


def has_effective_timeout(call):
    """A timeout keyword counts unless it is the literal None; **kwargs cannot be proven."""
    return any(keyword.arg == "timeout"
               and not (isinstance(keyword.value, ast.Constant) and keyword.value.value is None)
               for keyword in call.keywords)


def identity(relative, name, content):
    digest = hashlib.sha256(content.encode()).hexdigest()
    return f"{relative}:{name}:{digest}"


def rust_statement(source, masked, match):
    # Delimiters in comments and literals were masked, so they cannot split a
    # statement. Preserve literal bytes and token boundaries in the identity.
    start = max(masked.rfind(char, 0, match.start()) for char in ";{}") + 1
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
        tree = ast.parse(path.read_text(), filename=str(relative))
        exempt = set()
        if path.name == "support.py":
            for node in tree.body:
                if (isinstance(node, ast.ClassDef) and node.name == "Child") or (
                    isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
                    and node.name == "run_native"
                ):
                    exempt.update(ast.walk(node))
        modules, functions = python_subprocess_names(tree)
        for node in ast.walk(tree):
            if not isinstance(node, ast.Call) or node in exempt:
                continue
            name = subprocess_call(node.func, modules, functions)
            if name and not has_effective_timeout(node):
                found.append((identity(relative, name, ast.dump(node, include_attributes=False)),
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
