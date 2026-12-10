#!/bin/sh

set -eu

fail() {
    printf 'canon installer: %s\n' "$*" >&2
    exit 1
}

usage() {
    printf '%s\n' 'Usage: sh install.sh vMAJOR.MINOR.PATCH' \
        'Installs the matching GitHub release binary in $CANON_INSTALL_DIR or $HOME/.local/bin.'
}

if [ "$#" -eq 1 ] && [ "$1" = "--help" ]; then
    usage
    exit 0
fi

[ "$#" -eq 1 ] || fail "pass a release tag such as v0.1.0"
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

command -v curl >/dev/null 2>&1 || fail "curl is required"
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

download() {
    curl --disable --fail --silent --show-error --location --retry 3 \
        --proto '=https' --proto-redir '=https' --output "$2" "$1" ||
        fail "could not download $1"
}

asset="canon-$target"
release_url="https://github.com/constellation-works/canon/releases/download/$version"
download "$release_url/$asset.sha256" "$scratch/checksum"
expected=$(cat "$scratch/checksum")
case "$expected" in
    '' | *[!0-9a-f]*) fail "invalid SHA-256 for $asset" ;;
esac
[ "${#expected}" -eq 64 ] || fail "invalid SHA-256 length for $asset"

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
