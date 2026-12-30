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
lexical scope, so one alias can mean different modules in two functions, and a
parameter or local assignment hides an outer import. Every import that binds a
name in one scope counts, whatever the order. It does not follow a module object
assigned to another name, `getattr` or a dynamic import.

Prints one line per breach and exits 1 when there is one.
"""
import ast
from pathlib import Path
import sys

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


class Scope:
    """One Python scope: the names it binds, each with the `MODULES` it may hold."""

    def __init__(self, kind, parent):
        self.kind = kind  # "module", "class", "function" or "comprehension"
        self.parent = parent
        self.names = {}
        self.outer = {}  # name -> "global" or "nonlocal"

    def root(self):
        scope = self
        while scope.parent:
            scope = scope.parent
        return scope

    def owner(self, name):
        """The scope a binding of `name` made here lands in."""
        if self.outer.get(name) == "global":
            return self.root()
        if self.outer.get(name) == "nonlocal":
            scope = self.parent
            while scope and (scope.kind != "function" or name not in scope.names):
                scope = scope.parent
            return scope.owner(name) if scope else self
        return self

    def modules(self, name):
        """The modules `name` may be bound to when read in this scope."""
        found = set()
        scope = self
        while scope:
            if scope is not self and scope.kind == "class":
                scope = scope.parent  # nested scopes do not see class names
                continue
            declared = scope.outer.get(name)
            if declared == "global":
                return found | scope.root().names.get(name, set())
            if not declared and name in scope.names:
                found |= scope.names[name]
                # A class body reads the outer name until its own is bound.
                if scope.kind != "class":
                    return found
            scope = scope.parent
        return found


class References(ast.NodeVisitor):
    """Collect each scope's bindings, and each attribute read from a plain name."""

    def __init__(self):
        self.scope = Scope("module", None)
        self.scopes = [self.scope]
        self.attributes = []

    def bind(self, name, module=None):
        held = self.scope.names.setdefault(name, set())
        if module:
            held.add(module)

    def inside(self, kind, visit):
        outer = self.scope
        self.scope = Scope(kind, outer)
        self.scopes.append(self.scope)
        visit()
        self.scope = outer

    def visit_all(self, nodes):
        for node in nodes:
            if node is not None:
                self.visit(node)

    def visit_Import(self, node):
        for alias in node.names:
            # `import os.path` binds `os`; `import os.path as p` binds the submodule.
            target = alias.name if alias.asname else alias.name.split(".")[0]
            self.bind(alias.asname or target, target if target in MODULES else None)

    def visit_ImportFrom(self, node):
        for alias in node.names:
            if alias.name != "*":
                self.bind(alias.asname or alias.name)

    def visit_Name(self, node):
        if not isinstance(node.ctx, ast.Load):
            self.bind(node.id)

    def visit_NamedExpr(self, node):
        self.visit(node.value)
        inner = self.scope
        while self.scope.kind == "comprehension":
            self.scope = self.scope.parent
        self.bind(node.target.id)
        self.scope = inner

    def visit_Attribute(self, node):
        if isinstance(node.value, ast.Name):
            self.attributes.append((self.scope, node))
        self.generic_visit(node)

    def visit_Global(self, node):
        self.scope.outer.update(dict.fromkeys(node.names, "global"))

    def visit_Nonlocal(self, node):
        self.scope.outer.update(dict.fromkeys(node.names, "nonlocal"))

    def visit_ExceptHandler(self, node):
        if node.name:
            self.bind(node.name)
        self.generic_visit(node)

    def visit_MatchAs(self, node):
        if node.name:
            self.bind(node.name)
        self.generic_visit(node)

    visit_MatchStar = visit_MatchAs

    def visit_MatchMapping(self, node):
        if node.rest:
            self.bind(node.rest)
        self.generic_visit(node)

    def function(self, node, body):
        args = node.args
        params = [*args.posonlyargs, *args.args, *args.kwonlyargs, args.vararg, args.kwarg]
        params = [param for param in params if param]
        self.visit_all([*args.defaults, *args.kw_defaults, *(p.annotation for p in params)])

        def visit():
            for param in params:
                self.bind(param.arg)
            self.visit_all(body)

        self.inside("function", visit)

    def visit_FunctionDef(self, node):
        self.bind(node.name)
        self.visit_all([*node.decorator_list, *getattr(node, "type_params", []), node.returns])
        self.function(node, node.body)

    visit_AsyncFunctionDef = visit_FunctionDef

    def visit_Lambda(self, node):
        self.function(node, [node.body])

    def visit_ClassDef(self, node):
        self.bind(node.name)
        self.visit_all([*node.decorator_list, *getattr(node, "type_params", []), *node.bases])
        self.visit_all(node.keywords)
        self.inside("class", lambda: self.visit_all(node.body))

    def comprehension(self, node):
        first, *rest = node.generators
        self.visit(first.iter)
        values = [node.key, node.value] if isinstance(node, ast.DictComp) else [node.elt]
        self.inside("comprehension",
                    lambda: self.visit_all([first.target, *first.ifs, *rest, *values]))

    visit_ListComp = visit_SetComp = visit_GeneratorExp = visit_DictComp = comprehension

    def settle(self):
        """Move each `global` or `nonlocal` binding to the scope that owns it."""
        for scope in self.scopes:
            for name in scope.outer:
                owner = scope.owner(name)
                if owner is not scope and name in scope.names:
                    owner.names.setdefault(name, set()).update(scope.names[name])


def process_references(tree):
    """Yield `(line, text)` for each way `tree` reaches a process-creating function."""
    for node in ast.walk(tree):
        if isinstance(node, ast.ImportFrom) and not node.level and node.module in MODULES:
            for alias in node.names:
                if alias.name == "*" or creates_process(node.module, alias.name):
                    yield node.lineno, f"from {node.module} import {alias.name}"
    references = References()
    references.visit(tree)
    references.settle()
    for scope, node in references.attributes:
        for module in sorted(scope.modules(node.value.id)):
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
