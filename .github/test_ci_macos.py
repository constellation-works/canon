"""Exercise the macOS workflow's selection and previous-coverage rules."""

import os
import re
import subprocess
import tempfile
from pathlib import Path

WORKFLOW = Path(__file__).with_name("workflows") / "ci-macos.yml"


def evaluate(expression, event, action, labels, result, docs, cancelled=False):
    # Translate the expression read from the job itself. Unknown syntax fails
    # rather than silently accepting a policy the fixture does not exercise.
    values = {
        "cancelled()": repr(cancelled),
        "github.event_name": repr(event),
        "github.event.action": repr(action),
        "contains(github.event.pull_request.labels.*.name, 'mac-ci')": repr(
            any(label.lower() == "mac-ci" for label in labels)
        ),
        "needs.changes.result": repr(result),
        "needs.changes.outputs.docs": repr(docs),
    }
    for key, value in values.items():
        expression = expression.replace(key, value)
    expression = expression.replace("!=", " != ").replace("==", " == ")
    expression = expression.replace("&&", " and ").replace("||", " or ")
    expression = re.sub(r"!(?!=)", " not ", expression).strip()
    if not re.fullmatch(r"[a-zA-Z0-9_' ()!=]+", expression):
        raise AssertionError(f"unsupported workflow expression: {expression}")
    return eval(expression, {"__builtins__": {}}, {})


def exercise():
    workflow = WORKFLOW.read_text()
    match = re.search(r"(?m)^  ci:\n.*?^    if: \$\{\{ (.*?) \}\}", workflow, re.S)
    assert match, "native job selection expression is missing"
    expression = match.group(1)
    cases = [
        # event, action, labels, classifier result, docs output, cancelled, run
        ("pull_request", "opened", [], "success", "true", False, False),
        ("pull_request", "opened", ["mac-ci"], "success", "true", False, True),
        ("pull_request", "synchronize", [], "success", "false", False, True),
        ("pull_request", "opened", [], "failure", "", False, True),
        ("pull_request", "closed", ["mac-ci"], "skipped", "", False, False),
        ("push", "", [], "success", "true", False, False),
        ("push", "", [], "success", "false", False, True),
        ("push", "", [], "failure", "", False, True),
        ("workflow_dispatch", "", [], "skipped", "", False, True),
        ("workflow_dispatch", "", [], "skipped", "", True, False),
    ]
    for event, action, labels, result, docs, cancelled, expected in cases:
        actual = evaluate(expression, event, action, labels, result, docs, cancelled)
        assert actual == expected, (event, action, labels, result, docs, cancelled, actual)

    # Execute the workflow's own shell step with a fake API: a prior failed,
    # missing, mismatched or unavailable run must never grant coverage.
    step = re.search(
        r"(?ms)^      - name: Check previous push coverage\n.*?^        run: \|\n(.*?)(?=^      - )",
        workflow,
    )
    assert step, "previous-coverage step is missing"
    script = "\n".join(line[10:] for line in step.group(1).splitlines())
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        gh = root / "gh"
        gh.write_text(
            '#!/bin/bash\n'
            'if [[ "$2" == *"/jobs?"* ]]; then printf "%s\\n" "$FAKE_JOB"; '
            'else printf "%s\\n" "$FAKE_RUN"; fi\n'
            'exit "${FAKE_STATUS:-0}"\n'
        )
        gh.chmod(0o755)
        output = root / "output"
        base = "a" * 40
        for run_id, job, status, expected in [
            ("123", "success", "0", True),
            ("123", "failure", "0", False),
            ("123", "skipped", "0", False),
            ("", "", "0", False),
            ("invalid", "success", "0", False),
            ("123", "success", "1", False),
        ]:
            output.write_text("")
            env = dict(os.environ, PATH=f"{root}:{os.environ['PATH']}", BASE=base,
                       GITHUB_REPOSITORY="example/repo", GITHUB_OUTPUT=str(output),
                       FAKE_RUN=run_id, FAKE_JOB=job, FAKE_STATUS=status)
            subprocess.run(["bash", "-e", "-o", "pipefail", "-c", script], env=env, check=True)
            assert (output.read_text().strip() == "covered=true") == expected, (run_id, job, status)


if __name__ == "__main__":
    exercise()
