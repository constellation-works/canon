#!/bin/sh

set -eu

fail() {
    printf 'canon installer: %s\n' "$*" >&2
    exit 1
}

usage() {
    printf '%s\n' 'Usage: sh install.sh vMAJOR.MINOR.PATCH' \
        'Installs the matching GitHub release binary in $CANON_INSTALL_DIR or $HOME/.local/bin,' \
        'after verifying the signature, release identity and binary checksum.'
}

if [ "$#" -eq 1 ] && [ "$1" = "--help" ]; then
    usage
    exit 0
fi

[ "$#" -eq 1 ] || fail "pass a release tag in the form vMAJOR.MINOR.PATCH"
version=$1
case "$version" in
    *[!v0-9.]*) fail "invalid release tag: $version" ;;
esac
printf '%s\n' "$version" | grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
    fail "invalid release tag: $version"

case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "unsupported CPU architecture" ;;
esac
case "$(uname -s)" in
    Darwin) target="$arch-apple-darwin" ;;
    Linux)
        # The Linux release binaries are GNU builds, which cannot start on musl.
        # A musl loader may also be installed on a glibc host, so require a
        # positive glibc report instead of treating that loader's presence as proof.
        # A distribution replaces the `GNU libc` pkgversion in glibc's banner
        # (Gentoo, Buildroot, Yocto), so the report is glibc if the banner names
        # it, or if the banner has glibc's `ldd (...) N.N` shape and its copyright
        # block names the Free Software Foundation and glibc ldd's authors.
        ldd_version=
        if command -v ldd >/dev/null 2>&1; then
            # glibc's ldd is a bash script that translates its report through
            # the libc message catalog, so probe it in the C locale: a vendor
            # banner (Gentoo, Buildroot, Yocto) is otherwise refused under a
            # non-English LANG/LC_ALL/LANGUAGE. LANGUAGE takes precedence over
            # LC_ALL in GNU gettext, so pin both.
            ldd_version=$(LC_ALL=C LANGUAGE=C ldd --version 2>&1 || true)
        fi
        if printf '%s\n' "$ldd_version" | grep -qi musl; then
            fail "the Linux release binaries need glibc and this system uses musl; build canon from source"
        fi
        printf '%s\n' "$ldd_version" | grep -qiE 'glibc|gnu libc' ||
            { printf '%s\n' "$ldd_version" | grep -qE '^ldd \(.+\) [0-9]+\.[0-9]+' &&
                printf '%s\n' "$ldd_version" | grep -qi 'free software foundation' &&
                printf '%s\n' "$ldd_version" | grep -qi 'Roland McGrath and Ulrich Drepper'; } ||
            fail "could not confirm glibc from ldd; GNU Linux binaries require glibc, so install a working glibc ldd or build canon from source"
        target="$arch-unknown-linux-gnu"
        ;;
    *) fail "supported systems are macOS and Linux" ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
    checksum() { sha256sum; }
elif command -v shasum >/dev/null 2>&1; then
    checksum() { shasum -a 256; }
else
    fail "sha256sum or shasum is required"
fi

command -v awk >/dev/null 2>&1 || fail "awk is required to verify release identity"
command -v cmp >/dev/null 2>&1 || fail "cmp is required to verify release identity"
command -v curl >/dev/null 2>&1 || fail "curl is required"
command -v openssl >/dev/null 2>&1 || fail "openssl is required to verify the release signature"
install_dir=${CANON_INSTALL_DIR:-"${HOME:?HOME is not set}/.local/bin"}
case "$install_dir" in
    /*) ;;
    *) install_dir="$PWD/$install_dir" ;;
esac

scratch=$(mktemp -d "${TMPDIR:-/tmp}/canon-install.XXXXXX")
staged=
cleanup() {
    if [ -n "$staged" ]; then
        rm -f "$staged"
    fi
    rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

legacy="Releases through v0.2.0 lack canon-release.txt."
legacy="$legacy For an older release, build from a trusted checkout of its tag."

download() {
    curl --disable --fail --silent --show-error --location --retry 3 \
        --proto '=https' --proto-redir '=https' --output "$2" "$1" ||
        fail "could not download $1${3:+. $3}"
}

# The release signing key, trusted by this installer (release-signing.pub in the
# repository holds the same bytes; scripts/check-installer-pubkey.sh keeps them
# equal). The key id is a generation label, not a date.
write_release_key() {
    cat > "$1" <<'KEY'
-----BEGIN PUBLIC KEY-----
MIIBojANBgkqhkiG9w0BAQEFAAOCAY8AMIIBigKCAYEA7D3rxwwElVUqOdbcsW9f
bxML9KH9232QsG3ClLJMaiVhTKRAHixYjdNKaulk89W25Y02jVCgFEwOJ3Iiz8Zd
5pzPgrGp72J5cMdm+BrOMsQdh87VzVMPfHGlCYBVj5HXZ+1ugtOOcwBdtN69HPyM
DsrBG1/tHm1LYGR7lOW+ya6GMf3VujsaM+oO4fVraJoyE4PYPzT+uzKyh26QjkQz
Np0GQk5l3LcdvgSa21mYo44qZIax6TDxmtAII+tRmv3QHI/ZHKytL+l+8XYnK34l
eckVHQgsPbl2yKqDSpbG1FKiU6MLEmCqK/EBewzIPD98PHOisBBFl+0bXqnhxL0B
VXrLM68B0J/fJBjeY5vL4evGXImPXdSF7x1ZLZu+W21ICXHn8NBSlw34FORrWKkg
IFvgyyI8ROtA/ZH1tJvQ7q6MVe5Gzv/e8L7MuYqFWGUsfFR3SxvcUWAlAQts9DYk
sCQX5Qo3n01teP/ocKo8w3YK83jpLhX2M+uR691DC0FFAgMBAAE=
-----END PUBLIC KEY-----
KEY
}

asset="canon-$target"
release_url="https://github.com/constellation-works/canon/releases/download/$version"

# Authenticate the checksum list before trusting any checksum in it. A
# replacement key is an explicit trust change that needs its acknowledgement.
if [ -n "${CANON_RELEASE_PUBLIC_KEY_FILE:-}" ]; then
    [ "${CANON_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE:-}" = 1 ] ||
        fail "CANON_RELEASE_PUBLIC_KEY_FILE requires CANON_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1"
    [ -f "$CANON_RELEASE_PUBLIC_KEY_FILE" ] ||
        fail "CANON_RELEASE_PUBLIC_KEY_FILE does not exist: $CANON_RELEASE_PUBLIC_KEY_FILE"
    printf 'canon installer: trusting the replacement release signing key %s\n' \
        "$CANON_RELEASE_PUBLIC_KEY_FILE" >&2
    public_key=$CANON_RELEASE_PUBLIC_KEY_FILE
else
    public_key="$scratch/release-signing.pub"
    write_release_key "$public_key"
fi
download "$release_url/canon-checksums.txt" "$scratch/checksums" "$legacy"
download "$release_url/canon-checksums.txt.sig" "$scratch/checksums.sig"
openssl dgst -sha256 -verify "$public_key" -signature "$scratch/checksums.sig" \
    "$scratch/checksums" > /dev/null 2>&1 ||
    fail "the signature of canon-checksums.txt for $version does not verify against the canon release signing key; refusing to install"

signed_digest() {
    awk -v name="$1" '$2 == name { digest = $1; count++ }
        END {
            if (!count) exit 3
            if (count != 1) exit 1
            print digest
        }' "$scratch/checksums" || {
        if [ "$?" = 3 ] && [ "$1" = canon-release.txt ]; then
            fail "canon-checksums.txt lacks $1. $legacy"
        fi
        fail "canon-checksums.txt must list $1 exactly once"
    }
}

expected=$(signed_digest "$asset")
identity=$(signed_digest canon-release.txt)
download "$release_url/canon-release.txt" "$scratch/canon-release.txt" "$legacy"
actual=$(checksum < "$scratch/canon-release.txt")
[ "${actual%% *}" = "$identity" ] || fail "SHA-256 mismatch for canon-release.txt"

# Reconstruct both files from the authenticated digests and the requested tag.
# Ten strictly ordered names exhaust the allowed set. Compare even the final LF.
(
    cd "$scratch" || exit 1
    LC_ALL=C awk -v tag="$version" '
      BEGIN { print "canon-release-v1 canon " tag }
      {
        if (NF != 2 || length($1) != 64 || $1 ~ /[^0-9a-f]/ || $2 <= prev) exit 1
        prev = $2
        print $1 "  " $2 > "expected-list"
        if ($2 == "canon-release.txt") next
        if ($2 == "install.sh") target = "portable"
        else {
          if ($2 !~ /^canon-(aarch64|x86_64)-(apple-darwin|unknown-linux-gnu)([.]sha256)?$/) exit 1
          target = $2
          sub(/^canon-/, "", target)
          sub(/[.]sha256$/, "", target)
        }
        print $2, target, $1
      }
      END { if (NR != 10) exit 1 }
    ' checksums > expected-release &&
    cmp -s expected-list checksums &&
    cmp -s expected-release canon-release.txt
) || fail "release identity does not match canon $version and its signed checksums"

download "$release_url/$asset" "$scratch/canon"
actual=$(checksum < "$scratch/canon")
[ "${actual%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset"

mkdir -p "$install_dir"
destination="$install_dir/canon"
[ ! -L "$destination" ] && [ ! -d "$destination" ] ||
    fail "refusing to replace $destination"

staged=$(mktemp "$install_dir/.canon.XXXXXX")
install -m 0755 "$scratch/canon" "$staged"
mv -f "$staged" "$destination"
staged=
printf 'Installed canon %s to %s\n' "$version" "$destination"
