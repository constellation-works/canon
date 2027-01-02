#!/usr/bin/env bash
# scripts/test-release.sh — offline tests for scripts/release-publish.sh and
# scripts/release-promote.sh (STD-16 R3 to R10). A fake `gh` keeps one release
# in a scratch directory; the promotion cases run on scratch repositories.
# Nothing reaches GitHub. Run by `make release-test`. The evidence step and the
# final ref comparison run through scripts/bounded_run/ with a deadline, so a
# stalled child fails its case.
set -euo pipefail

# Git's repository-local environment can override even `git -C`. Clear it
# before any fixture command, including commands run by release-promote.sh.
while IFS= read -r git_var; do
    unset "$git_var"
done < <(git rev-parse --local-env-vars)
unset GIT_CEILING_DIRECTORIES GIT_DISCOVERY_ACROSS_FILESYSTEM GIT_NAMESPACE

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0

# Isolated Git configuration for the promotion fixtures (STD-04 R7): the
# scratch repositories must not read the developer's global or system config
# (e.g. commit.gpgsign), and no host hook may run. The fixed identity keeps
# the fixture commits reproducible. Inherited by release-promote.sh, which
# runs in a subshell of each promotion case.
export GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_COUNT=1
export GIT_CONFIG_KEY_0=core.hooksPath
export GIT_CONFIG_VALUE_0=/dev/null
export GIT_AUTHOR_NAME=test
export GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=test
export GIT_COMMITTER_EMAIL=test@example.invalid

# Each case runs as an `if` condition, where `set -e` does not apply, so a case
# joins its assertions with `&&`.
check() {
    local name=$1
    shift
    if "$@" >"$work/out" 2>&1; then
        echo "ok   $name"
    else
        echo "FAIL $name" >&2
        sed 's/^/     /' "$work/out" >&2
        failures=$((failures + 1))
    fi
}

sha256() {
    if command -v sha256sum >/dev/null; then
        sha256sum <"$1" | cut -d ' ' -f 1
    else
        shasum -a 256 <"$1" | cut -d ' ' -f 1
    fi
}

# The fake `gh`: `release view` prints the stored release as the publish
# script's --jq asks for, or fails when there is none; `release create`
# records its arguments and notes, and fails when a release exists. Promotion
# reads the repository setting without contacting GitHub.
mkdir -p "$work/bin"
cat >"$work/bin/gh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
state=$FAKE_GH
case "$1 $2" in
    "repo view")
        [[ $3 == github.com/constellation-works/canon &&
           $4 == --json && $5 == mergeCommitAllowed &&
           $6 == --jq && $7 == '.mergeCommitAllowed == true' ]] || exit 2
        case "$FAKE_MERGE" in
            unreadable) echo true; exit 1 ;;
            auth-error)
                echo "gh: To get started with GitHub CLI, please run: gh auth login" >&2
                exit 1 ;;
            killed)
                echo "about to die" >&2
                kill -9 "$$" ;;
            killed-quiet)
                kill -9 "$$" ;;
            empty) exit 0 ;;
            stalled) exec sleep 30 ;;
            stalled-ready)
                printf 'ready\n' >"$FAKE_GH/gh-ready.tmp"
                mv "$FAKE_GH/gh-ready.tmp" "$FAKE_GH/gh-ready"
                exec sleep 30 ;;
            oversized) printf '%0200d\n' 0 ;;
            *) echo "$FAKE_MERGE" ;;
        esac ;;
    "release view")
        [[ -f "$state/release" ]] || { echo "release not found" >&2; exit 1; }
        cat "$state/release" ;;
    "release create")
        [[ ! -f "$state/release" ]] || { echo "already exists" >&2; exit 1; }
        shift 2
        printf '%s\n' "$@" >"$state/create"
        while [[ $# -gt 0 ]]; do
            [[ $1 == --notes-file ]] && cp "$2" "$state/notes"
            shift
        done ;;
    *) echo "fake gh: unexpected $*" >&2; exit 1 ;;
esac
EOF
chmod +x "$work/bin/gh"

# A candidate: a checkout with CHANGELOG.md, install.sh and the release
# signing public key (the fixture's own throwaway key pair, whose private half
# is key.pem), and a dist directory holding every target's binary and checksum.
candidate() {
    local dir=$1
    rm -rf "$dir" && mkdir -p "$dir/dist" "$dir/gh"
    printf '# Changelog\n\n## Unreleased\n\n## 1.2.3 - 2026-12-13\n\n- The notes.\n\n' \
        >"$dir/CHANGELOG.md"
    # A version nobody should install keeps its heading; its section opens with the mark.
    printf '## 1.2.2 - 2026-12-01\n\n%s\n\n- Older.\n' \
        '**Do not install this version:** use 1.2.3.' >>"$dir/CHANGELOG.md"
    echo 'echo install' >"$dir/install.sh"
    openssl genrsa -out "$dir/key.pem" 2048 >/dev/null 2>&1
    openssl rsa -in "$dir/key.pem" -pubout -out "$dir/release-signing.pub" >/dev/null 2>&1
    for target in aarch64-apple-darwin x86_64-apple-darwin \
        aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu; do
        echo "binary $target" >"$dir/dist/canon-$target"
        sha256 "$dir/dist/canon-$target" >"$dir/dist/canon-$target.sha256"
    done
}

# publish_signed_by DIR TAG PEM: run the publish script with PEM as the signing
# secret ("" leaves it empty).
publish_signed_by() {
    local dir=$1 tag=$2 pem=$3
    (cd "$dir" && PATH="$work/bin:$PATH" FAKE_GH="$dir/gh" REPO=example/canon \
        CANON_RELEASE_SIGNING_KEY_PEM="$pem" \
        bash "$root/scripts/release-publish.sh" "$tag" dist)
}

publish() {
    publish_signed_by "$1" "$2" "$(cat "$1/key.pem")"
}

# The release view a public release with exactly the candidate's assets gives:
# the script's own run supplies the signed checksum files, and its recorded
# create call is cleared so a retry can be seen to write nothing.
public_release() {
    local dir=$1
    publish "$dir" v1.2.3 && rm "$dir/gh/create" || return 1
    {
        echo false
        for asset in "$dir/install.sh" "$dir"/dist/*; do
            printf '%s sha256:%s\n' "$(basename "$asset")" "$(sha256 "$asset")"
        done
    } >"$dir/gh/release"
}

fresh_tag_publishes_every_asset_with_its_notes() {
    local dir=$work/fresh
    candidate "$dir"
    publish "$dir" v1.2.3 &&
        [[ $(grep -c '^dist/canon-' "$dir/gh/create") -eq 11 ]] &&
        grep -qx install.sh "$dir/gh/create" &&
        grep -qx dist/canon-release.txt "$dir/gh/create" &&
        grep -qx dist/canon-checksums.txt "$dir/gh/create" &&
        grep -qx dist/canon-checksums.txt.sig "$dir/gh/create" &&
        ! grep -qx -- --draft "$dir/gh/create" &&
        grep -qx -- '- The notes.' "$dir/gh/notes" &&
        ! grep -q 'Older\|Do not install' "$dir/gh/notes"
}

# The signed list covers every asset but itself and its signature, install.sh
# included, in `sha256sum` format; the signature verifies against the committed
# public key and fails against a changed list.
checksums_list_every_asset_and_verify() {
    local dir list asset name target
    dir=$work/signed
    candidate "$dir"
    publish "$dir" v1.2.3 || return 1
    list=$dir/dist/canon-checksums.txt
    local identity="$dir/dist/canon-release.txt"
    [[ $(wc -l <"$list") -eq 10 && $(wc -l <"$identity") -eq 10 ]] &&
        [[ $(head -1 "$identity") == 'canon-release-v1 canon v1.2.3' ]] &&
        tail -n +2 "$identity" | LC_ALL=C sort -c &&
        LC_ALL=C sort -c -k 2 "$list" &&
        grep -Fxq "$(sha256 "$identity")  canon-release.txt" "$list" &&
        grep -Fxq "install.sh portable $(sha256 "$dir/install.sh")" "$identity" &&
        grep -qx "$(sha256 "$dir/install.sh")  install.sh" "$list" &&
        for asset in "$dir"/dist/canon-*-*; do
            name=${asset##*/}
            target=${name#canon-}
            grep -Fxq "$name ${target%.sha256} $(sha256 "$asset")" "$identity" || return 1
            grep -Fxq "$(sha256 "$asset")  $name" "$list" || return 1
        done &&
        openssl dgst -sha256 -verify "$dir/release-signing.pub" \
            -signature "$dir/dist/canon-checksums.txt.sig" "$list" &&
        echo tampered >>"$list" &&
        ! openssl dgst -sha256 -verify "$dir/release-signing.pub" \
            -signature "$dir/dist/canon-checksums.txt.sig" "$list"
}

unset_signing_key_refuses() {
    local dir=$work/nokey said
    candidate "$dir"
    ! said=$(publish_signed_by "$dir" v1.2.3 "" 2>&1) && [[ ! -f "$dir/gh/create" ]] &&
        grep -q CANON_RELEASE_SIGNING_KEY_PEM <<<"$said"
}

key_that_does_not_match_the_public_key_refuses() {
    local dir=$work/wrongkey said
    candidate "$dir"
    openssl genrsa -out "$dir/other.pem" 2048 >/dev/null 2>&1
    ! said=$(publish_signed_by "$dir" v1.2.3 "$(cat "$dir/other.pem")" 2>&1) &&
        [[ ! -f "$dir/gh/create" ]] && grep -q 'does not verify' <<<"$said"
}

garbage_signing_key_refuses() {
    local dir=$work/garbagekey
    candidate "$dir"
    ! publish_signed_by "$dir" v1.2.3 'not a key' && [[ ! -f "$dir/gh/create" ]]
}

missing_public_key_refuses() {
    local dir=$work/nopub
    candidate "$dir"
    rm "$dir/release-signing.pub"
    ! publish "$dir" v1.2.3 && [[ ! -f "$dir/gh/create" ]]
}

missing_asset_refuses() {
    local dir=$work/missing
    candidate "$dir"
    rm "$dir/dist/canon-x86_64-apple-darwin.sha256"
    ! publish "$dir" v1.2.3 && [[ ! -f "$dir/gh/create" ]]
}

checksum_mismatch_refuses() {
    local dir=$work/mismatch
    candidate "$dir"
    echo tampered >>"$dir/dist/canon-aarch64-unknown-linux-gnu"
    ! publish "$dir" v1.2.3 && [[ ! -f "$dir/gh/create" ]]
}

no_changelog_section_refuses() {
    local dir=$work/notes
    candidate "$dir"
    ! publish "$dir" v9.9.9 && [[ ! -f "$dir/gh/create" ]]
}

non_version_tag_refuses() {
    local dir=$work/tag
    candidate "$dir"
    ! publish "$dir" latest && [[ ! -f "$dir/gh/create" ]]
}

retry_of_identical_public_release_writes_nothing() {
    local dir=$work/identical
    candidate "$dir"
    public_release "$dir"
    publish "$dir" v1.2.3 && [[ ! -f "$dir/gh/create" ]]
}

retry_with_different_assets_refuses() {
    local dir=$work/different
    candidate "$dir"
    public_release "$dir"
    echo rebuilt >>"$dir/dist/canon-x86_64-unknown-linux-gnu"
    sha256 "$dir/dist/canon-x86_64-unknown-linux-gnu" \
        >"$dir/dist/canon-x86_64-unknown-linux-gnu.sha256"
    ! publish "$dir" v1.2.3 && [[ ! -f "$dir/gh/create" ]]
}

existing_draft_refuses() {
    local dir=$work/draft
    candidate "$dir"
    public_release "$dir"
    sed -i.bak '1s/false/true/' "$dir/gh/release"
    ! publish "$dir" v1.2.3 && [[ ! -f "$dir/gh/create" ]]
}

# Promotion: a repository whose remote-tracking refs stand in for origin.
# main is at the first release; agent-main moved on and v1.1.0 tags it.
history() {
    local dir=$1
    rm -rf "$dir" && git init -q -b agent-main "$dir"
    g() { git -C "$dir" -c user.name=t -c user.email=t@example.com "$@"; }
    echo 1.0 >"$dir/version" && g add version && g commit -qm 1.0
    g update-ref refs/remotes/origin/main HEAD
    echo 1.1 >"$dir/version" && g commit -qam 1.1 && g tag v1.1.0
    g update-ref refs/remotes/origin/agent-main HEAD
}

promote() {
    local dir=$1
    shift
    (cd "$dir" && PATH="$work/bin:$PATH" FAKE_GH="$dir" FAKE_MERGE="${FAKE_MERGE:-true}" \
        bash "$root/scripts/release-promote.sh" "$@")
}

# Prepended to the embedded Python that waits for a child: the bounded runner,
# and a cancellation that ends this process by the same signal, so the shell
# above sees an interrupted child as it would without the runner.
bounded_python=$(cat <<'PY'
import os
import signal
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.environ["RELEASE_TEST_SCRIPTS"])

import bounded_run


def end_by_signal(kind, error, trace):
    if not issubclass(kind, bounded_run.Cancelled):
        sys.__excepthook__(kind, error, trace)
        return
    print(f"cancelled by signal {error.signum}", file=sys.stderr, flush=True)
    signal.signal(error.signum, signal.SIG_DFL)
    os.kill(os.getpid(), error.signum)


sys.excepthook = end_by_signal
PY
)

run_bounded_python() {
    RELEASE_TEST_SCRIPTS="$root/scripts" python3 -c "$bounded_python
$(cat)" "$@"
}

# Exercise the documented body against the actual workflow step, offline.
# Arguments: the repository holding the guide and workflow, and the seconds
# each run of the step may take.
promotion_body_satisfies_evidence_workflow() {
    run_bounded_python "${1:-$root}" "$work" "${2:-30}" <<'PY'
import json
from pathlib import Path
import textwrap

root, work = map(Path, sys.argv[1:3])
timeout = int(sys.argv[3])
guide = (root / "RELEASING.md").read_text(encoding="utf-8")
promotion = guide.split("## Promote to main\n", 1)[1].split("```sh\n", 1)[1].split("\n```", 1)[0]
command, body = promotion.split("--body-file - <<'EOF'\n", 1)
body, _ = body.split("\nEOF", 1)
assert "gh pr create" in command and "--draft" not in command
workflow = (root / ".github/workflows/test-evidence.yml").read_text(encoding="utf-8")
step = textwrap.dedent(workflow.split("        run: |\n", 1)[1])
event = work / "evidence-event.json"
env = {**os.environ, "GITHUB_EVENT_PATH": str(event)}
for label, candidate, expected in (
    ("promotion", body, 0),
    ("contributor missing evidence", "A contributor change without evidence.", 1),
    ("blank template", (root / ".github/pull_request_template.md").read_text(encoding="utf-8"), 1),
):
    event.write_text(
        json.dumps({"pull_request": {"draft": False, "body": candidate}}),
        encoding="utf-8",
    )
    result = bounded_run.command_run([sys.executable, "-c", step], env=env, timeout=timeout)
    if result.returncode != expected:
        raise AssertionError(
            f"{label}: exit {result.returncode}, expected {expected}: "
            f"{result.stderr.decode('utf-8', 'replace')}"
        )
PY
}

# Run the operator's Bash blocks verbatim, with only the documented placeholder
# filled in. A missing or renamed block must not silently pass.
procedure() {
    local block
    block=$(awk -v marker="# $1" '
        $0 == "   " marker { found=1; next }
        found && /^   ```$/ { exit }
        found { sub(/^   /, ""); print }
    ' "$root/RELEASING.md") || return 1
    [[ -n $block ]] || { echo "missing release step: $1" >&2; return 1; }
    # Pass stubs explicitly. Some versions of Bash ignore exported functions.
    shift
    bash -c "$(declare -f "$@")
${block//X.Y.Z/1.2.3}"
}

baseline_uses_the_published_tag() (
    local dir=$work/baseline selected
    history "$dir" && cd "$dir" && git tag v1.2.0 || return 1
    # The newer tag exists locally but its release never published.
    gh() {
        case "$*" in
            "api --hostname github.com repos/constellation-works/canon/releases/latest --jq "*)
                echo v1.1.0 ;;
            "api --hostname github.com repos/constellation-works/canon/git/ref/tags/v1.1.0 --jq .object.sha")
                echo "$published" ;;
            *) return 1 ;;
        esac
    }
    export published
    published=$(git rev-parse refs/tags/v1.1.0) || return 1
    selected=$(procedure "Compatibility baseline" gh) && [[ $selected == v1.1.0 ]] &&
        git tag -f v1.1.0 HEAD^ && ! procedure "Compatibility baseline" gh &&
        git tag -d v1.1.0 && ! procedure "Compatibility baseline" gh
)

registry_requires_an_exact_version() (
    local result
    curl() {
        [[ $* == *"--max-time 10 "* &&
           ${!#} == "https://registry.npmjs.org/@orbit-tools%2fcanon/1.2.3" ]] || return 1
        echo lookup >>"$calls"
        [[ $answer != unavailable ]] || return 22
        echo "$answer"
    }
    sleep() { :; }
    export calls="$work/lookups" answer
    for answer in unavailable '' '{"name":"@orbit-tools/canon","version":"1.2.30"}' \
        '{"name":"other","version":"1.2.3"}'; do
        : >"$calls"
        ! result=$(procedure "Public npm version" curl sleep 2>&1) &&
            [[ $result == *"not confirmed"* && $(wc -l <"$calls") -eq 10 ]] || return 1
    done
    answer='{"name":"@orbit-tools/canon","version":"1.2.3"}'
    : >"$calls"
    procedure "Public npm version" curl sleep && [[ $(wc -l <"$calls") -eq 1 ]]
)

gate_passes_for_a_tag_on_agent_main() {
    history "$work/p1"
    promote "$work/p1" gate v1.1.0
}

gate_ignores_python_path_and_safe_path() {
    local dir=$work/python-path shadow=$work/python-shadow
    history "$dir" || return 1
    mkdir -p "$shadow"
    cat >"$shadow/bounded_run.py" <<'PY'
from pathlib import Path

Path(__file__).with_name("shadow-imported").touch()
raise RuntimeError("hostile PYTHONPATH bounded_run was imported")
PY
    (
        unset PYTHONDONTWRITEBYTECODE
        PYTHONSAFEPATH=1 PYTHONPATH="$shadow" promote "$dir" gate v1.1.0
    ) &&
        [[ ! -e "$shadow/shadow-imported" &&
           ! -e "$root/scripts/bounded_run/__pycache__" ]]
}

gate_requires_merge_commits() {
    local dir=$work/setting setting said before
    history "$dir" || return 1
    before=$(git -C "$dir" show-ref) || return 1
    for setting in false empty unreadable oversized; do
        if said=$(FAKE_MERGE=$setting promote "$dir" gate v1.1.0 2>&1); then
            echo "gate accepted $setting: $said"
            return 1
        fi
        [[ $said == *allow_merge_commit* && $said != *'within 10 seconds'* &&
           $(git -C "$dir" show-ref) == "$before" ]] ||
            { echo "unexpected refusal for $setting: $said"; return 1; }
        if [[ $setting == unreadable ]]; then
            [[ $said == *'exited 1'* && $said == *'no error output'* ]] ||
                { echo "missing exit detail for $setting: $said"; return 1; }
        fi
    done
}

gate_reports_gh_failure_details() {
    local dir=$work/gh-fail before said status
    history "$dir" || return 1
    before=$(git -C "$dir" show-ref) || return 1

    status=0
    said=$(FAKE_MERGE=auth-error promote "$dir" gate v1.1.0 2>&1) || status=$?
    [[ $status -eq 1 && $said == *'exited 1'* &&
       $said == *'gh auth login'* &&
       $said == *allow_merge_commit* &&
       $said == *'check gh access and retry'* &&
       $said != *'within 10 seconds'* &&
       $(git -C "$dir" show-ref) == "$before" ]] ||
        { echo "unexpected auth-error refusal (status $status): $said"; return 1; }

    status=0
    said=$(FAKE_MERGE=killed promote "$dir" gate v1.1.0 2>&1) || status=$?
    [[ $status -eq 1 && $said == *'terminated by signal 9 (SIGKILL)'* &&
       $said == *'about to die'* &&
       $said == *allow_merge_commit* &&
       $said == *'check gh access and retry'* &&
       $said != *'within 10 seconds'* &&
       $(git -C "$dir" show-ref) == "$before" ]] ||
        { echo "unexpected killed refusal (status $status): $said"; return 1; }

    status=0
    said=$(FAKE_MERGE=killed-quiet promote "$dir" gate v1.1.0 2>&1) || status=$?
    [[ $status -eq 1 && $said == *'terminated by signal 9 (SIGKILL)'* &&
       $said == *'no error output'* &&
       $said != *'within 10 seconds'* &&
       $(git -C "$dir" show-ref) == "$before" ]] ||
        { echo "unexpected killed-quiet refusal (status $status): $said"; return 1; }
}

# Arguments: the git that lists the refs after the cancellation, and the seconds
# it may take.
gate_preserves_cancellation_exit_status() {
    local dir=$work/cancel before real_git real_python ref_git ref_timeout=${2:-30}
    history "$dir" || return 1
    before=$(git -C "$dir" show-ref) || return 1
    real_git=$(command -v git)
    ref_git=${1:-$real_git}
    real_python=$(command -v python3)
    mkdir -p "$dir/bin"
    cat >"$dir/bin/git" <<'EOF'
#!/usr/bin/env bash
if [[ $1 == merge-tree ]]; then touch "$FAKE_GH/merge-tree-called"; fi
exec "$REAL_GIT" "$@"
EOF
    cat >"$dir/bin/python3" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$$" >"$FAKE_GH/helper.pid.tmp"
mv "$FAKE_GH/helper.pid.tmp" "$FAKE_GH/helper.pid"
exec "$REAL_PYTHON" "$@"
EOF
    chmod +x "$dir/bin/git" "$dir/bin/python3"
    run_bounded_python "$root" "$work" "$dir" "$real_git" "$real_python" "$before" \
        "$ref_git" "$ref_timeout" <<'PY'
import contextlib
from pathlib import Path
import subprocess
import time

root, work, dir_path = map(Path, sys.argv[1:4])
real_git, real_python, before, ref_git, ref_timeout = sys.argv[4:9]
pid_file = dir_path / "helper.pid"
ready_file = dir_path / "gh-ready"
env = {
    **os.environ,
    "PATH": f"{dir_path}/bin:{work}/bin:{os.environ['PATH']}",
    "REAL_GIT": real_git,
    "REAL_PYTHON": real_python,
    "FAKE_GH": str(dir_path),
    "FAKE_MERGE": "stalled-ready",
}
helper_pid = None
proc = subprocess.Popen(
    ["bash", str(root / "scripts/release-promote.sh"), "gate", "v1.1.0"],
    cwd=dir_path, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
)
try:
    deadline = time.monotonic() + 5.0
    while not (pid_file.exists() and ready_file.exists()):
        if proc.poll() is not None:
            raise AssertionError(f"gate exited early ({proc.returncode}): {proc.stderr.read()}")
        if time.monotonic() >= deadline:
            raise AssertionError("fake gh did not start within 5 seconds")
        time.sleep(0.02)
    helper_pid = int(pid_file.read_text(encoding="utf-8").strip())
    os.kill(helper_pid, signal.SIGTERM)
    out, err = proc.communicate(timeout=5)
finally:
    if proc.poll() is None:
        if helper_pid is not None:
            with contextlib.suppress(ProcessLookupError):
                os.kill(helper_pid, signal.SIGTERM)
            with contextlib.suppress(subprocess.TimeoutExpired):
                proc.wait(timeout=2)
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=5)

expected = 128 + signal.SIGTERM.value
if proc.returncode != expected:
    raise AssertionError(
        f"exit {proc.returncode}, expected {expected}: stdout={out!r} stderr={err!r}"
    )
if f"cancelled by signal {signal.SIGTERM.value}" not in err:
    raise AssertionError(f"missing cancellation message: {err!r}")
if "within 10 seconds" in err or "allow_merge_commit" in err:
    raise AssertionError(f"cancellation swallowed into refusal: {err!r}")
if (dir_path / "merge-tree-called").exists():
    raise AssertionError("merge-tree was called after cancellation")
refs = bounded_run.command_run(
    [ref_git, "-C", str(dir_path), "show-ref"], timeout=int(ref_timeout),
)
if refs.returncode != 0:
    raise AssertionError(f"show-ref exited {refs.returncode}: {refs.stderr!r}")
if refs.stdout.decode().strip() != before.strip():
    raise AssertionError(f"refs changed: {refs.stdout!r}")
PY
}

# A stalled child must fail its case at the deadline, not hold the suite.
stalled_evidence_step_fails() {
    local dir=$work/stalled-evidence said
    mkdir -p "$dir/.github/workflows" || return 1
    cp "$root/RELEASING.md" "$dir/" &&
        cp "$root/.github/pull_request_template.md" "$dir/.github/" || return 1
    printf '        run: |\n          import time\n          time.sleep(60)\n' \
        >"$dir/.github/workflows/test-evidence.yml"
    if said=$(promotion_body_satisfies_evidence_workflow "$dir" 1 2>&1); then
        echo "a stalled evidence step passed: $said"
        return 1
    fi
    [[ $said == *'did not finish within 1 seconds'* ]] || { echo "$said"; return 1; }
}

stalled_ref_listing_fails() {
    local stalled=$work/stalled-git said
    printf '#!/usr/bin/env bash\nexec sleep 60\n' >"$stalled" && chmod +x "$stalled" || return 1
    if said=$(gate_preserves_cancellation_exit_status "$stalled" 1 2>&1); then
        echo "a stalled ref listing passed: $said"
        return 1
    fi
    [[ $said == *'show-ref'*'did not finish within 1 seconds'* ]] || { echo "$said"; return 1; }
}

# Stopping the suite ends the embedded Python by the signal it was sent, and
# its child with it.
cancelled_wait_ends_by_the_signal() {
    local ready=$work/cancel-ready pid child runner status=0 tries=0
    rm -f "$ready"
    run_bounded_python "$ready" <<'PY' &
child = 'echo $$ $PPID >"$0.tmp"; mv "$0.tmp" "$0"; exec sleep 60'
bounded_run.command_run(["bash", "-c", child, sys.argv[1]], timeout=30)
PY
    pid=$!
    until [[ -e $ready ]]; do
        tries=$((tries + 1))
        [[ $tries -le 250 ]] || { kill "$pid"; echo "the child did not start"; return 1; }
        sleep 0.02
    done
    read -r child runner <"$ready"
    kill -TERM "$runner"
    wait "$pid" || status=$?
    [[ $status -eq 143 ]] || { echo "status $status, expected 143"; return 1; }
    ! kill -0 "$child" 2>/dev/null
}

gate_times_out_before_merge_tree() {
    local dir=$work/timeout said before start elapsed real_git
    history "$dir" || return 1
    before=$(git -C "$dir" show-ref) || return 1
    real_git=$(command -v git)
    mkdir -p "$dir/bin"
    cat >"$dir/bin/git" <<'EOF'
#!/usr/bin/env bash
if [[ $1 == merge-tree ]]; then touch "$FAKE_GH/merge-tree-called"; fi
exec "$REAL_GIT" "$@"
EOF
    chmod +x "$dir/bin/git"
    start=$SECONDS
    if said=$(PATH="$dir/bin:$PATH" REAL_GIT="$real_git" FAKE_MERGE=stalled \
        promote "$dir" gate v1.1.0 2>&1); then
        echo "gate accepted a stalled lookup: $said"
        return 1
    fi
    elapsed=$((SECONDS - start))
    [[ $elapsed -ge 10 && $elapsed -le 14 && $said == *'did not finish within 10 seconds'* &&
       $said == *'check gh access and retry'* && ! -e "$dir/merge-tree-called" &&
       $(git -C "$dir" show-ref) == "$before" ]]
}

gate_refuses_a_tag_off_agent_main() {
    local said
    history "$work/p2" || return 1
    g() { git -C "$work/p2" -c user.name=t -c user.email=t@example.com "$@"; }
    g checkout -q -b side refs/remotes/origin/main &&
        echo side >"$work/p2/version" && g commit -qam side && g tag v1.2.0 &&
        ! said=$(promote "$work/p2" gate v1.2.0 2>&1) && grep -q 'is not on' <<<"$said"
}

gate_refuses_main_content_the_tag_lacks() {
    local said
    history "$work/p3" || return 1
    g() { git -C "$work/p3" -c user.name=t -c user.email=t@example.com "$@"; }
    g checkout -q -b hotfix refs/remotes/origin/main &&
        echo fix >"$work/p3/hotfix" && g add hotfix && g commit -qm hotfix &&
        g update-ref refs/remotes/origin/main HEAD &&
        ! said=$(promote "$work/p3" gate v1.1.0 2>&1) &&
        grep -q 'changes the tagged tree' <<<"$said"
}

gate_refuses_a_conflict() {
    local said
    history "$work/p4" || return 1
    g() { git -C "$work/p4" -c user.name=t -c user.email=t@example.com "$@"; }
    g checkout -q -b hotfix refs/remotes/origin/main &&
        echo 1.0.1 >"$work/p4/version" && g commit -qam 1.0.1 &&
        g update-ref refs/remotes/origin/main HEAD &&
        ! said=$(promote "$work/p4" gate v1.1.0 2>&1) && grep -q 'conflicts' <<<"$said"
}

gate_refuses_without_main() {
    history "$work/p5"
    git -C "$work/p5" update-ref -d refs/remotes/origin/main
    local said
    ! said=$(promote "$work/p5" gate v1.1.0 2>&1) && grep -q 'no main branch' <<<"$said" &&
        grep -q 'git fetch' <<<"$said" && grep -q 'operator creates it' <<<"$said" &&
        grep -q 'RELEASING.md' <<<"$said"
}

# What merging the promotion pull request leaves on main.
land() {
    local dir=$1 tree=$2
    shift 2
    git -C "$dir" update-ref refs/remotes/origin/main \
        "$(git -C "$dir" -c user.name=t -c user.email=t@example.com \
            commit-tree "$tree" "$@" -m promote)"
}

first_release_promotes_from_parent() {
    local dir=$work/first
    git init -q -b agent-main "$dir" || return 1
    g() { git -C "$dir" -c user.name=t -c user.email=t@example.com "$@"; }
    echo base >"$dir/version" && g add version && g commit -qm base &&
        echo 1.0 >"$dir/version" && g commit -qam release && g tag v1.0.0 &&
        g update-ref refs/remotes/origin/agent-main HEAD &&
        g update-ref refs/remotes/origin/main 'v1.0.0^{commit}^1' &&
        promote "$dir" gate v1.0.0 &&
        [[ $(g rev-list --count 'refs/remotes/origin/main..v1.0.0^{commit}') -gt 0 ]] &&
        land "$dir" 'v1.0.0^{tree}' -p refs/remotes/origin/main -p v1.0.0 &&
        promote "$dir" verify v1.0.0
}

verify_passes_for_a_merge_commit_of_the_tag() {
    history "$work/v1"
    land "$work/v1" v1.1.0^{tree} -p refs/remotes/origin/main -p v1.1.0
    FAKE_MERGE=unreadable promote "$work/v1" verify v1.1.0
}

verify_refuses_a_squash() {
    local said
    history "$work/v2" || return 1
    land "$work/v2" v1.1.0^{tree} -p refs/remotes/origin/main &&
        ! said=$(promote "$work/v2" verify v1.1.0 2>&1) &&
        grep -q 'is not a merge commit' <<<"$said"
}

verify_refuses_a_tree_other_than_the_tag() {
    local said
    history "$work/v3" || return 1
    land "$work/v3" refs/remotes/origin/main^{tree} -p refs/remotes/origin/main -p v1.1.0 &&
        ! said=$(promote "$work/v3" verify v1.1.0 2>&1) && grep -q 'tree differs' <<<"$said"
}

inherited_git_environment_leaves_caller_untouched() {
    local dir=$work/outer index=$work/outer-index before_index before_refs before_file mode
    git init -q -b main "$dir" &&
        echo original >"$dir/version" && git -C "$dir" add version &&
        git -C "$dir" commit -qm original &&
        echo staged >"$dir/version" &&
        GIT_INDEX_FILE="$index" git -C "$dir" add version &&
        echo unstaged >"$dir/version" || return 1
    before_index=$(sha256 "$index")
    before_refs=$(git -C "$dir" show-ref)
    before_file=$(sha256 "$dir/version")
    for mode in index all; do
        if [[ $mode == index ]]; then
            env GIT_INDEX_FILE="$index" \
                bash "$root/scripts/test-release.sh" --skip-isolation-regression || return 1
        else
            env GIT_INDEX_FILE="$index" GIT_DIR="$dir/.git" GIT_WORK_TREE="$dir" \
                GIT_COMMON_DIR="$dir/.git" \
                bash "$root/scripts/test-release.sh" --skip-isolation-regression || return 1
        fi
        [[ $(sha256 "$index") == "$before_index" && $(git -C "$dir" show-ref) == "$before_refs" &&
            $(sha256 "$dir/version") == "$before_file" &&
            $(GIT_INDEX_FILE="$index" git -C "$dir" show :version) == staged ]] || return 1
    done
}

for case in fresh_tag_publishes_every_asset_with_its_notes \
    checksums_list_every_asset_and_verify unset_signing_key_refuses \
    key_that_does_not_match_the_public_key_refuses garbage_signing_key_refuses \
    missing_public_key_refuses missing_asset_refuses \
    checksum_mismatch_refuses no_changelog_section_refuses non_version_tag_refuses \
    retry_of_identical_public_release_writes_nothing retry_with_different_assets_refuses \
    existing_draft_refuses promotion_body_satisfies_evidence_workflow \
    gate_passes_for_a_tag_on_agent_main gate_ignores_python_path_and_safe_path \
    gate_requires_merge_commits \
    gate_reports_gh_failure_details gate_preserves_cancellation_exit_status \
    gate_times_out_before_merge_tree \
    gate_refuses_a_tag_off_agent_main \
    gate_refuses_main_content_the_tag_lacks gate_refuses_a_conflict gate_refuses_without_main \
    first_release_promotes_from_parent verify_passes_for_a_merge_commit_of_the_tag \
    verify_refuses_a_squash \
    verify_refuses_a_tree_other_than_the_tag; do
    check "$case" "$case"
done
if [[ ${1:-} != --skip-isolation-regression ]]; then
    check baseline_uses_the_published_tag baseline_uses_the_published_tag
    check registry_requires_an_exact_version registry_requires_an_exact_version
    check stalled_evidence_step_fails stalled_evidence_step_fails
    check stalled_ref_listing_fails stalled_ref_listing_fails
    check cancelled_wait_ends_by_the_signal cancelled_wait_ends_by_the_signal
    check inherited_git_environment_leaves_caller_untouched \
        inherited_git_environment_leaves_caller_untouched
fi
[[ $failures -eq 0 ]] || { echo "test-release: $failures failed" >&2; exit 1; }
echo "test-release: all passed"
