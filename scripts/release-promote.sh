#!/usr/bin/env bash
# scripts/release-promote.sh — promote a published tag to `main` (STD-16 R8 to
# R10). Promotion is separate from publication and never pushes `main`.
#
#   scripts/release-promote.sh gate <tag>     before opening the promotion PR
#   scripts/release-promote.sh verify <tag>   after merging it
#
# gate uses gh to confirm Canon allows merge commits. The tagged commit must
# be on the remote's `agent-main`. Merging the remote's `main` into it must
# yield the tagged tree without conflicts, so an unreconciled hotfix stops
# promotion. verify refuses unless the remote's `main` is a merge commit whose
# second parent is the tagged commit and whose tree is the tagged tree.
# Both read the refs as last fetched, so fetch first. REMOTE (default origin)
# selects the local tracking refs. The promotion destination is always
# github.com/constellation-works/canon. Needs Git 2.38 or later; gate also
# needs Python 3 and gh.
# scripts/test-release.sh runs both against scratch repositories.
set -euo pipefail

fail() {
    printf 'release-promote: %s\n' "$1" >&2
    exit 1
}

[[ $# -eq 2 && ( $1 == gate || $1 == verify ) ]] || {
    echo "usage: scripts/release-promote.sh gate|verify <tag>" >&2
    exit 2
}
mode=$1
tag=$2
remote=${REMOTE:-origin}
release=$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}") || fail "no tag $tag"
tree=$(git rev-parse "$release^{tree}")
main=$(git rev-parse --verify --quiet "refs/remotes/$remote/main^{commit}") ||
    fail "$remote has no main branch; fetch first (git fetch $remote), and if the remote \
still has no main, an operator creates it before the first promotion (RELEASING.md)"

if [[ $mode == gate ]]; then
    git merge-base --is-ancestor "$release" "refs/remotes/$remote/agent-main" ||
        fail "$tag ($release) is not on $remote/agent-main"
    setting_status=0
    allowed=$(python3 -I "$(dirname "$0")/release-repo-setting.py") || setting_status=$?
    if (( setting_status > 128 )); then
        exit "$setting_status"
    fi
    (( setting_status == 0 )) ||
        fail "could not read allow_merge_commit from GitHub; check gh access and retry"
    [[ $allowed == true ]] ||
        fail "GitHub must confirm Allow merge commits (allow_merge_commit) is enabled for Canon"
    merged=$(git merge-tree --write-tree "$main" "$release") ||
        fail "merging $remote/main into $tag conflicts; reconcile main first"
    [[ "$(head -n 1 <<<"$merged")" == "$tree" ]] ||
        fail "merging $remote/main into $tag changes the tagged tree; \
main holds content the release lacks"
    echo "release-promote: $tag can be promoted; open a pull request from $release to main" \
        "and merge it with a merge commit"
else
    [[ "$(git rev-parse "$main^2" 2>/dev/null)" == "$release" ]] ||
        fail "$remote/main is not a merge commit whose second parent is $tag ($release)"
    [[ "$(git rev-parse "$main^{tree}")" == "$tree" ]] ||
        fail "$remote/main's tree differs from $tag's"
    echo "release-promote: $remote/main is the promotion of $tag"
fi
