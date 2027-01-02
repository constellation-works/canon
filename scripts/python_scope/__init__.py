"""Resolve imported names in their Python lexical scope, from `ast` alone.

A gate subclasses `Bindings`, names the modules it watches, collects the nodes it
judges with the scope each is in, and asks that scope what a name may be bound
to. Each name is resolved in its lexical scope, so one alias can mean different
modules in two functions, and a parameter or local assignment hides an outer
import. Every import that binds a name in one scope counts, whatever the order.
A module object assigned to another name, `getattr`, a dynamic import and the
names a star import binds are not followed.
"""
import ast


class Scope:
    """One Python scope: the names it binds, each with what its imports give it.

    A binding is `(module, member)`, where `member` is None for the module itself,
    mapped to the position of the last import that made it.
    """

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

    def hold(self, name, bindings):
        """Bind `name` here to `bindings`, which may be empty."""
        held = self.names.setdefault(name, {})
        for binding, position in bindings.items():
            held[binding] = max(position, held.get(binding, 0))

    def bindings(self, name):
        """What `name` may be bound to when read in this scope.

        The list runs from outer scopes to inner ones, and in import order within
        a scope, so its last entry is the nearest scope's last import.
        """
        found = []
        scope = self
        while scope:
            if scope is not self and scope.kind == "class":
                scope = scope.parent  # nested scopes do not see class names
                continue
            declared = scope.outer.get(name)
            if declared == "global":
                found.append(scope.root().names.get(name, {}))
                break
            if not declared and name in scope.names:
                found.append(scope.names[name])
                # A class body reads the outer name until its own is bound.
                if scope.kind != "class":
                    break
            scope = scope.parent
        return [binding for held in reversed(found) for binding in sorted(held, key=held.get)]


class Bindings(ast.NodeVisitor):
    """Collect each scope's bindings of the names imported from `modules`."""

    def __init__(self, modules):
        self.modules = modules
        self.scope = Scope("module", None)
        self.scopes = [self.scope]
        self.imported = 0

    def read(self, tree):
        """Visit `tree`, then move each `global` or `nonlocal` binding to its owner."""
        self.visit(tree)
        for scope in self.scopes:
            for name in scope.outer:
                owner = scope.owner(name)
                if owner is not scope and name in scope.names:
                    owner.hold(name, scope.names[name])

    def bind(self, name, module=None, member=None):
        bindings = {}
        if module in self.modules:
            self.imported += 1
            bindings[(module, member)] = self.imported
        self.scope.hold(name, bindings)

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
            self.bind(alias.asname or target, target)

    def visit_ImportFrom(self, node):
        for alias in node.names:
            if alias.name != "*":
                module = None if node.level else node.module
                self.bind(alias.asname or alias.name, module, alias.name)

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
