#!/usr/bin/env python3
"""The local STD-12 checks: singular names (R1) and shell style (R2, R4, R5).

STD-12's Rust layout checks are not here. The canon's vendored script,
docs/standards/STD-12-source-style/checks/source_style.py, owns them, and
docs/standards/check.sh runs it (`make standards-check`).

Run through scripts/check-singular-names.sh (mode `names`) and
scripts/check-source-style.sh (mode `shell`, the default); each passes its mode
as the first argument. The checks live in the scripts/source_style/ package.
Each breach is printed as file:line: rule: message (the line is left out for a
path), and any breach exits 1.

- R1 (`names`): a module, source directory or source file name ending in `s`
  fails unless it is allowed. `examples` and `benches` are allowed only as a
  crate-root directory, where Cargo fixes them. `tests` is allowed as the
  crate-root directory and as a module's unit-test directory and module,
  which STD-02 R19 fixes (`<module>/tests/`, `mod tests;`). Module names are
  read from `mod` declarations, inline or with `#[path]`, as well as from
  paths. ALLOWED_SINGULARS holds singulars that end in `s`. Every tracked or
  new `.rs` file is read, apart from a file whose leading comment block says
  `@generated`, which STD-12 exempts.
- Shell (`shell`: R2, R4, R5): the shell sources in `SHELL_SOURCES` are read
  for one-letter bindings (R2), a blank line before each function (R4) and
  the 100-character width (R5). The shell scanner is ported from
  Scribe's `scripts/check-script-style.py` at commit
  1bb484a7eee6fe7de2039a8aef29ee7bf4c7591b; see
  `scripts/source_style/shell.py`. `SHELL_SOURCES` is the one list to
  extend when another shell script is ready for the check.

Known limits, left to review:
- R1 reads names, so it cannot tell an irregular plural (`children`) from a
  singular, nor a plural from a singular ending in `s` outside the allow-list.
"""

import os
import subprocess
import sys
from pathlib import Path

# `python3 -I` leaves the script's directory off sys.path, so add it for the package,
# and write no bytecode cache into the repository.
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from source_style.lexer import lex, leading_comments_say_generated  # noqa: E402
from source_style.naming import check_names  # noqa: E402
from source_style.shell import check_shell_source  # noqa: E402


# The shell scripts the style check reads (R2, R4, R5): each script listed here
# is checked. A new `scripts/*.sh` file is added to this list when it is ready
# for the check. Leave a script out only for a documented exception, such as
# `scripts/release-publish.sh`, a release script whose changes land by hand.
SHELL_SOURCES = [
    "scripts/check-architecture-map.sh",
    "scripts/check-dependency-direction.sh",
    "scripts/check-installer-pubkey.sh",
    "scripts/check-module-cycles.sh",
    "scripts/check-private-task-ids.sh",
    "scripts/check-singular-names.sh",
    "scripts/check-source-style.sh",
    "scripts/check-terminal-guard.sh",
    "scripts/check-test-modules.sh",
    "scripts/cleanup-branches.sh",
    "scripts/release-promote.sh",
    "scripts/smoke-npm-install.sh",
    "scripts/test-install.sh",
    "scripts/test-release.sh",
]


def tracked_sources():
    listing = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.rs"],
        check=True,
        capture_output=True,
    ).stdout.decode()
    return sorted(
        path for path in set(listing.split("\0"))
        if path and not path.startswith("target/") and os.path.exists(path)
    )


def rust_sources():
    """Every Rust source R1 reads: the tracked and new ones that are not generated."""
    sources = []
    for path in tracked_sources():
        with open(path, encoding="utf-8") as handle:
            lines, _ = lex(handle.read())
        if not leading_comments_say_generated(lines):
            sources.append(path)
    return sources


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "shell"
    breaches = []

    def report(path, row, rule, message):
        where = f"{path}:{row}" if row else path
        breaches.append(f"{where}: {rule}: {message}")

    if mode == "names":
        sources = rust_sources()
        check_names(sources, report)
        file_count = len(sources)
        label = "singular-names"
        rules = "R1"
    else:
        file_count = 0
        for shell_path in SHELL_SOURCES:
            if not os.path.exists(shell_path):
                continue
            file_count += 1
            with open(shell_path, encoding="utf-8") as handle:
                check_shell_source(shell_path, handle.read(), report)
        label = "shell-style"
        rules = "shell R2, R4, R5"

    if breaches:
        print("\n".join(breaches), file=sys.stderr)
        print(f"{label}: {len(breaches)} breach(es) of STD-12 ({rules})", file=sys.stderr)
        return 1
    print(f"{label}: ok ({file_count} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
