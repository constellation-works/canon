#!/bin/sh
# scripts/check-installer-pubkey.sh — the public key install.sh trusts is the
# committed release-signing.pub, byte for byte, and parses as a public key
# (RELEASING.md, Release signing key). Run by `make release-key-check`.
set -eu

cd "$(dirname "$0")/.."

fail() {
    printf 'check-installer-pubkey: %s\n' "$1" >&2
    exit 1
}

[ -f release-signing.pub ] || fail "release-signing.pub is missing"
embedded=$(sed -n '/^-----BEGIN PUBLIC KEY-----$/,/^-----END PUBLIC KEY-----$/p' install.sh)
[ -n "$embedded" ] || fail "install.sh embeds no public key"
[ "$(printf '%s\n' "$embedded" | grep -c 'BEGIN PUBLIC KEY')" -eq 1 ] ||
    fail "install.sh embeds more than one public key; list the trust set in RELEASING.md first"
[ "$embedded" = "$(cat release-signing.pub)" ] ||
    fail "the public key in install.sh differs from release-signing.pub"
if command -v openssl >/dev/null 2>&1; then
    openssl pkey -pubin -in release-signing.pub -noout 2>/dev/null ||
        fail "release-signing.pub is not a public key"
else
    printf 'check-installer-pubkey: openssl not installed; skipped parsing release-signing.pub\n' >&2
fi
printf 'check-installer-pubkey: ok\n'
