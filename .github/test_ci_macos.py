"""Exercise the native job's event filters and condition without starting a runner."""

import ast
import re
from pathlib import Path

WORKFLOW = Path(__file__).with_name("workflows") / "ci-macos.yml"


def selected(condition, event, action, labels):
    """Interpret only the predicates and boolean operators used by this job."""
    predicates = {
        "github.event_name == 'workflow_dispatch'": event == "workflow_dispatch",
        "github.event_name == 'pull_request'": event == "pull_request",
        "github.event.action != 'closed'": action != "closed",
        "contains(github.event.pull_request.labels.*.name, 'mac-ci')": any(
            label.casefold() == "mac-ci" for label in labels
        ),
    }
    for predicate, value in predicates.items():
        condition = condition.replace(predicate, str(value))
    condition = condition.replace("&&", " and ").replace("||", " or ")

    def evaluate(node):
        if isinstance(node, ast.Constant) and isinstance(node.value, bool):
            return node.value
        if isinstance(node, ast.BoolOp):
            values = [evaluate(child) for child in node.values]
            return all(values) if isinstance(node.op, ast.And) else any(values)
        raise AssertionError(f"unsupported macOS job condition: {condition}")

    return evaluate(ast.parse(condition, mode="eval").body)


def exercise():
    workflow = WORKFLOW.read_text(encoding="utf-8")
    # A label edit alone must not replace a failed check on the same revision.
    events = re.search(r"(?m)^on:\n((?:  .*\n)+)", workflow)
    if not events:
        raise AssertionError("missing macOS workflow events")
    triggers = dict(
        line.strip().split(":", 1)
        for line in events[1].splitlines()
        if not line.strip().startswith("#")
    )
    if set(triggers) != {"push", "pull_request", "workflow_dispatch"}:
        raise AssertionError(f"unexpected macOS workflow events: {triggers}")
    if not re.fullmatch(r"\s*\{\s*branches:\s*\[agent-main\]\s*\}", triggers["push"]):
        raise AssertionError("expected integration pushes to report a skipped job")
    types = re.fullmatch(r"\s*\{\s*types:\s*\[([^]]+)\]\s*\}", triggers["pull_request"])
    if not types or set(map(str.strip, types[1].split(","))) != {
        "opened", "synchronize", "reopened", "closed"
    }:
        raise AssertionError(f"unexpected pull request events: {triggers['pull_request']}")

    job = re.search(r"(?m)^  ci:\n(?:    .*\n)*?    if: >-\n((?:      .*\n)+)", workflow)
    if not job:
        raise AssertionError("missing native job condition")
    condition = " ".join(job[1].split())
    for event, action, labels, expected in [
        ("pull_request", "opened", [], False),
        ("pull_request", "opened", ["mac-ci"], True),
        ("pull_request", "synchronize", [], False),
        ("pull_request", "synchronize", ["mac-ci-extra"], False),
        ("pull_request", "synchronize", ["docs", "mac-ci"], True),
        ("pull_request", "reopened", ["MAC-CI"], True),
        ("pull_request", "closed", ["mac-ci"], False),
        ("push", "", [], False),
        ("workflow_dispatch", "", [], True),
    ]:
        actual = selected(condition, event, action, labels)
        if actual != expected:
            raise AssertionError((event, action, labels, expected, actual))


if __name__ == "__main__":
    exercise()
