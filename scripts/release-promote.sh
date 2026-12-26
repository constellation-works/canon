#!/usr/bin/env bash
# scripts/release-promote.sh — promote a published tag to `main` (STD-16 R8 to
# R10). Promotion is separate from publication and never pushes `main`.
#
#   scripts/release-promote.sh gate <tag>     before opening the promotion PR
#   scripts/release-promote.sh verify <tag>   after merging it
#
# gate refuses unless the tag's commit is on the remote's `agent-main` and
# merging the remote's `main` into it is clean and yields exactly the tagged
# tree, so `main` holds nothing the release lacks (an unreconciled hotfix
# stops it). verify refuses unless the remote's `main` is a merge commit whose
# second parent is the tagged commit and whose tree is the tagged tree.
# Neither writes; both read the refs as last fetched, so fetch first. Set
# REMOTE (default origin) to read another remote. Needs Git 2.38 or later.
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
    fail "$remote has no main branch; an operator creates it before the first promotion \
(RELEASING.md)"

if [[ $mode == gate ]]; then
    git merge-base --is-ancestor "$release" "refs/remotes/$remote/agent-main" ||
        fail "$tag ($release) is not on $remote/agent-main"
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
