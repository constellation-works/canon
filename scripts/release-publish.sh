#!/usr/bin/env bash
# scripts/release-publish.sh — publish one tag's verified GitHub release
# (STD-16 R4 to R7). The release workflow runs it after every build job passed.
#
#   scripts/release-publish.sh <tag> <dist-dir>
#
# <dist-dir> holds what the build jobs uploaded: `canon-<target>` and
# `canon-<target>.sha256` for each supported target. It refuses, writing
# nothing, when a required asset is missing, a binary does not match the
# checksum that ships with it, CHANGELOG.md has no section for the version, or
# the signing key is missing. Otherwise it writes `canon-checksums.txt`
# (`sha256sum` format, one line for every other asset, install.sh included),
# signs it into `canon-checksums.txt.sig` with the private key in
# $CANON_RELEASE_SIGNING_KEY_PEM (detached RSA PKCS#1 v1.5 over SHA-256),
# verifies that signature against the committed `release-signing.pub`, and
# publishes the assets, both files and the CHANGELOG section together,
# never as a draft. A retry never replaces a release: when one exists for the
# tag it finishes without writing if it is public and its asset digests equal
# the candidate's, and refuses in every other case.
#
# Run it from the repository root: it reads CHANGELOG.md, install.sh and
# release-signing.pub there. `openssl` signs and verifies.
#
# `gh` is the only tool that talks to GitHub; set REPO (default
# $GITHUB_REPOSITORY) to name the repository. scripts/test-release.sh runs
# this against a fake `gh`.
set -euo pipefail

# Every supported target; the release workflow's build matrix lists the same.
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu)

fail() {
    printf 'release-publish: %s\n' "$1" >&2
    exit 1
}

[[ $# -eq 2 ]] || { echo "usage: scripts/release-publish.sh <tag> <dist-dir>" >&2; exit 2; }
tag=$1
dist=$2
repo=${REPO:-${GITHUB_REPOSITORY:-}}
[[ -n "$repo" ]] || fail "set REPO or GITHUB_REPOSITORY"
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$tag is not a vX.Y.Z tag"
version=${tag#v}

sha256() {
    if command -v sha256sum >/dev/null; then
        sha256sum <"$1" | cut -d ' ' -f 1
    else
        shasum -a 256 <"$1" | cut -d ' ' -f 1
    fi
}

# R4, R5: every required asset is present, and each binary matches the
# checksum that ships with it.
assets=(install.sh)
for target in "${TARGETS[@]}"; do
    binary="$dist/canon-$target"
    [[ -f "$binary" && -f "$binary.sha256" ]] || fail "missing canon-$target or its .sha256 in $dist"
    [[ "$(sha256 "$binary")" == "$(tr -d '[:space:]' <"$binary.sha256")" ]] ||
        fail "canon-$target does not match its .sha256"
    assets+=("$binary" "$binary.sha256")
done
[[ -f install.sh ]] || fail "missing install.sh"
[[ -f release-signing.pub ]] || fail "missing release-signing.pub"
command -v openssl >/dev/null || fail "openssl is required to sign the checksums"
[[ -n "${CANON_RELEASE_SIGNING_KEY_PEM:-}" ]] ||
    fail "CANON_RELEASE_SIGNING_KEY_PEM must hold the private key matching release-signing.pub (RELEASING.md)"

# R6: the release notes are the version's CHANGELOG.md section.
notes=$(mktemp)
signing_key=$(mktemp)
trap 'rm -f "$notes" "$signing_key"' EXIT
awk -v version="$version" '
    /^## / { if (inside) exit; split($0, words, " "); inside = (words[2] == version); next }
    inside { print }
' CHANGELOG.md >"$notes"
grep -q '[^[:space:]]' "$notes" || fail "CHANGELOG.md has no section for $version"

# The signed checksum list: every asset but itself and its signature, in
# `sha256sum` format with bare names, so `sha256sum --check` works in a
# directory holding the assets. RSA PKCS#1 v1.5 signatures are deterministic,
# so a rebuild of identical assets signs to identical bytes.
checksums=$dist/canon-checksums.txt
signature=$checksums.sig
for asset in "${assets[@]}"; do
    printf '%s  %s\n' "$(sha256 "$asset")" "$(basename "$asset")"
done | LC_ALL=C sort -k 2 >"$checksums"
printf '%s\n' "$CANON_RELEASE_SIGNING_KEY_PEM" >"$signing_key"
openssl dgst -sha256 -sign "$signing_key" -out "$signature" "$checksums" ||
    fail "could not sign canon-checksums.txt with CANON_RELEASE_SIGNING_KEY_PEM"
openssl dgst -sha256 -verify release-signing.pub -signature "$signature" "$checksums" >/dev/null ||
    fail "the signature does not verify against release-signing.pub; the secret is not its private key"
assets+=("$checksums" "$signature")

# R7: a retry never replaces a release or its assets.
if existing=$(gh release view "$tag" --repo "$repo" --json isDraft,assets \
    --jq '(.isDraft|tostring), (.assets[] | "\(.name) \(.digest)")' 2>/dev/null); then
    [[ "$(head -n 1 <<<"$existing")" == false ]] ||
        fail "a draft release exists for $tag; resolve it by hand (RELEASING.md)"
    expected=$(for asset in "${assets[@]}"; do
        printf '%s sha256:%s\n' "$(basename "$asset")" "$(sha256 "$asset")"
    done | sort)
    actual=$(tail -n +2 <<<"$existing" | sort)
    [[ "$actual" == "$expected" ]] ||
        fail "$tag is already public with different assets; nothing was written"
    echo "release-publish: $tag is already public with identical assets; nothing written"
    exit 0
fi

gh release create "$tag" "${assets[@]}" --repo "$repo" --verify-tag \
    --title "canon $tag" --notes-file "$notes"
echo "release-publish: published $tag"
