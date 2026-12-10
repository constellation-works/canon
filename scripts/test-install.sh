#!/bin/sh

# Exercise install.sh without network access: a fake `curl` serves the
# release assets from a fixture directory, and a fake `uname` stands in for an
# unsupported platform.
#
#   sh scripts/test-install.sh [ARTIFACT [VERSION]]
#
# ARTIFACT is a built `canon-<target>` with its `.sha256` beside it, as the
# release workflow stages them. Without arguments the script stages
# target/debug/canon as the artifact for this host, which `make installer-test`
# does after building it.
set -eu

fixture=$(mktemp -d "${TMPDIR:-/tmp}/canon-test-install.XXXXXX")
trap 'rm -rf "$fixture"' EXIT
mkdir "$fixture/bin" "$fixture/assets"
real_uname=$(command -v uname)

if [ "$#" -ge 1 ]; then
    artifact=$1
    case "$artifact" in
        /*) ;;
        *) artifact="$PWD/$artifact" ;;
    esac
    asset=${artifact##*/}
    cp "$artifact" "$artifact.sha256" "$fixture/assets/"
    binary=$artifact
else
    binary="$PWD/target/debug/canon"
    [ -x "$binary" ] || { printf 'build canon first: %s is missing\n' "$binary" >&2; exit 1; }
    case "$("$real_uname" -m)" in
        arm64 | aarch64) arch=aarch64 ;;
        x86_64 | amd64) arch=x86_64 ;;
        *) printf 'unsupported host CPU for the default artifact\n' >&2; exit 1 ;;
    esac
    case "$("$real_uname" -s)" in
        Darwin) asset="canon-$arch-apple-darwin" ;;
        Linux) asset="canon-$arch-unknown-linux-gnu" ;;
        *) printf 'unsupported host system for the default artifact\n' >&2; exit 1 ;;
    esac
    cp "$binary" "$fixture/assets/$asset"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum < "$binary" | cut -d ' ' -f 1 > "$fixture/assets/$asset.sha256"
    else
        shasum -a 256 < "$binary" | cut -d ' ' -f 1 > "$fixture/assets/$asset.sha256"
    fi
fi
case "$("$real_uname" -m)" in
    arm64 | aarch64) test_arch=aarch64 ;;
    x86_64 | amd64) test_arch=x86_64 ;;
    *) printf 'unsupported host CPU for the Linux installer fixture\n' >&2; exit 1 ;;
esac
gnu_asset="canon-$test_arch-unknown-linux-gnu"
if [ "$asset" != "$gnu_asset" ]; then
    cp "$fixture/assets/$asset" "$fixture/assets/$gnu_asset"
    cp "$fixture/assets/$asset.sha256" "$fixture/assets/$gnu_asset.sha256"
fi
# `canon <semver>`, then the build's commit in parentheses when it has one.
version=${2:-"v$("$binary" --version | cut -d ' ' -f 2)"}

cat > "$fixture/bin/curl" <<'FETCH'
#!/bin/sh
set -eu
while [ "$1" != "--output" ]; do shift; done
output=$2
url=$3
printf '%s\n' "$url" >> "$FIXTURE_LOG"
case "$url" in
    https://github.com/constellation-works/canon/releases/download/"$EXPECTED_TAG"/"$EXPECTED_ASSET" | \
    https://github.com/constellation-works/canon/releases/download/"$EXPECTED_TAG"/"$EXPECTED_ASSET".sha256)
        cp "$FIXTURE_ASSETS/${url##*/}" "$output"
        ;;
    *)
        printf 'Unexpected installer URL: %s\n' "$url" >&2
        exit 1
        ;;
esac
FETCH
chmod +x "$fixture/bin/curl"

# `uname -s` and `uname -m` answer FAKE_UNAME_S and FAKE_UNAME_M when set.
cat > "$fixture/bin/uname" <<FAKE
#!/bin/sh
case "\$1" in
    -s) [ -z "\${FAKE_UNAME_S:-}" ] || { printf '%s\n' "\$FAKE_UNAME_S"; exit 0; } ;;
    -m) [ -z "\${FAKE_UNAME_M:-}" ] || { printf '%s\n' "\$FAKE_UNAME_M"; exit 0; } ;;
esac
exec "$real_uname" "\$@"
FAKE
chmod +x "$fixture/bin/uname"

# `ldd --version` answers as musl's ldd when FAKE_LDD is musl, and as glibc's
# otherwise, so the host's own libc never decides the test. The installer
# determines libc from this output and does not inspect host loader paths.
cat > "$fixture/bin/ldd" <<'LDD'
#!/bin/sh
if [ "${FAKE_LDD:-}" = musl ]; then
    printf 'musl libc (x86_64)\nVersion 1.2.5\n' >&2
    exit 1
fi
printf 'ldd (GNU libc) 2.39\n'
LDD
chmod +x "$fixture/bin/ldd"

export PATH="$fixture/bin:$PATH"
export EXPECTED_TAG="$version" EXPECTED_ASSET="$asset" FIXTURE_ASSETS="$fixture/assets"
export FIXTURE_LOG="$fixture/downloads"
export CANON_INSTALL_DIR="$fixture/install"
: > "$FIXTURE_LOG"

fail() {
    printf 'test-install: %s\n' "$*" >&2
    exit 1
}

# An install writes the verified binary, version-pinned.
FAKE_LDD=glibc sh install.sh "$version"
installed="$CANON_INSTALL_DIR/canon"
test "$("$installed" --version | cut -d ' ' -f 1,2)" = "canon ${version#v}"
cmp "$binary" "$installed"

# Exercise Linux libc detection even when this fixture runs on macOS.
export EXPECTED_ASSET="$gnu_asset"
FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc sh install.sh "$version"
test "$("$installed" --version | cut -d ' ' -f 1,2)" = "canon ${version#v}"
cmp "$binary" "$installed"

# A malformed tag fails before any download.
: > "$FIXTURE_LOG"
for bad in latest v1.2 1.2.3 v1.2.3-rc.1 'v1.2.3;rm'; do
    if sh install.sh "$bad" > "$fixture/error" 2>&1; then
        fail "installer accepted the tag $bad"
    fi
    grep -F 'invalid release tag' "$fixture/error" > /dev/null || fail "no tag error for $bad"
done
[ ! -s "$FIXTURE_LOG" ] || fail "installer downloaded for an invalid tag"

# An unsupported system or CPU fails before any download.
if FAKE_UNAME_S=FreeBSD sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted an unsupported system"
fi
grep -F 'supported systems are macOS and Linux' "$fixture/error" > /dev/null || fail "no system error"
if FAKE_UNAME_M=riscv64 sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted an unsupported CPU"
fi
grep -F 'unsupported CPU architecture' "$fixture/error" > /dev/null || fail "no CPU error"
: > "$FIXTURE_LOG"
if FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=musl sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted a musl Linux system"
fi
grep -F 'need glibc and this system uses musl' "$fixture/error" > /dev/null || fail "no musl error"
[ ! -s "$FIXTURE_LOG" ] || fail "installer downloaded on an unsupported platform"
cmp "$binary" "$installed"

# A bad download must fail before replacing the previously installed binary.
printf 'damaged\n' >> "$fixture/assets/$EXPECTED_ASSET"
if FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted an invalid checksum"
fi
grep -F 'SHA-256 mismatch' "$fixture/error" > /dev/null || fail "no checksum error"
cmp "$binary" "$installed"
printf 'test-install: ok\n'
