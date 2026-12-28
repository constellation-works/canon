#!/usr/bin/env python3
"""Keep SECURITY.md in step with apps using the operator's Git profile.

Check the two current routes, direct fetch_vars access and fetch::fill.
This is a source convention check. It does not resolve aliases or wrappers.
"""

from pathlib import Path
import re
import sys


ROOT = Path(__file__).resolve().parents[1]
APPS = ROOT / "crates/canon-core/src/app"
PROFILE = re.compile(r"\b(?:fetch_vars|fetch\s*::\s*fill)\s*\(")


def profile_commands():
    """Collect the command name of each app calling a profile route."""
    for path in APPS.rglob("*.rs"):
        relative = path.relative_to(APPS)
        if "tests" in relative.parts:
            continue
        lines = path.read_text(encoding="utf-8").splitlines()
        code = "\n".join(line for line in lines if not line.lstrip().startswith("//"))
        if PROFILE.search(code):
            yield Path(relative.parts[0]).stem.replace("_", "-")


def main():
    """Check the scope and both relevant limits independently."""
    commands = set(profile_commands())
    if not commands:
        sys.exit("No Git profile calls found. Check the app paths and profile routes.")
    policy = (ROOT / "SECURITY.md").read_text(encoding="utf-8")
    sections = re.split(r"^## (.+)$", policy, flags=re.MULTILINE)
    by_title = dict(zip(sections[1::2], sections[2::2]))
    limits = by_title.get("Known limits", "").split("\n- **")
    errors = []
    for title in ("Scope", "One local user", "Networked git calls use your git profile"):
        section = by_title.get("Scope", "") if title == "Scope" else next(
            (entry for entry in limits if entry.startswith(title + ".**")), "")
        named = set(re.findall(r"`(?:canon )?([a-z-]+)`", section))
        for command in sorted(commands - named):
            errors.append(f"SECURITY.md ({title}) omits the Git profile user `{command}`")
    if errors:
        sys.exit("\n".join(errors))


if __name__ == "__main__":
    main()
