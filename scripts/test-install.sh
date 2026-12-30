#!/bin/sh

# Exercise install.sh without network access: a fake `curl` serves the
# release assets and their signed checksum list from a fixture directory, and a
# fake `uname` stands in for an unsupported platform. The checksum list is
# signed with a throwaway key the installer trusts through its acknowledged
# CANON_RELEASE_PUBLIC_KEY_FILE override; the committed key's private half is
# the operator's, so the cases that need it use the real key to refuse.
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
# The release's signed checksum list, signed by a throwaway key: `sha256sum`
# format over the binaries, then a detached signature. The signing is the
# release script's: `openssl dgst -sha256 -sign`.
command -v openssl >/dev/null 2>&1 || { printf 'test-install: openssl is required\n' >&2; exit 1; }
openssl genrsa -out "$fixture/key.pem" 2048 >/dev/null 2>&1
openssl rsa -in "$fixture/key.pem" -pubout -out "$fixture/key.pub" >/dev/null 2>&1
openssl genrsa -out "$fixture/other-key.pem" 2048 >/dev/null 2>&1

sign_checksums() {
    # sign_checksums KEY: sign assets/canon-checksums.txt with KEY.
    openssl dgst -sha256 -sign "$1" -out "$fixture/assets/canon-checksums.txt.sig" \
        "$fixture/assets/canon-checksums.txt"
}

# `canon <semver>`, then the build's commit in parentheses when it has one.
version=${2:-"v$("$binary" --version | cut -d ' ' -f 2)"}

write_checksums() {
    sh scripts/fixture-release.sh "$fixture/assets" "$version"
}
write_checksums
sign_checksums "$fixture/key.pem"

cat > "$fixture/bin/curl" <<'FETCH'
#!/bin/sh
set -eu
while [ "$1" != "--output" ]; do shift; done
output=$2
url=$3
printf '%s\n' "$url" >> "$FIXTURE_LOG"
release_base=https://github.com/constellation-works/canon/releases/download/$EXPECTED_TAG
case "$url" in
    "$release_base/$EXPECTED_ASSET" | \
    "$release_base/canon-release.txt" | \
    "$release_base/canon-checksums.txt" | \
    "$release_base/canon-checksums.txt.sig")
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
# when FAKE_LDD is glibc, so the host's own libc never decides the test. A
# fixture marker represents an installed musl loader alongside glibc's report.
cat > "$fixture/bin/ldd" <<'LDD'
#!/bin/sh
if [ -n "${FAKE_MUSL_LOADER_PATH:-}" ] && [ ! -f "$FAKE_MUSL_LOADER_PATH" ]; then
    printf 'test-install: expected simulated musl loader is missing\n' >&2
    exit 2
fi
if [ "${FAKE_LDD:-}" = musl ]; then
    printf 'musl libc (x86_64)\nVersion 1.2.5\n' >&2
    exit 1
fi
if [ "${FAKE_LDD:-}" = glibc ]; then
    printf 'ldd (GNU libc) 2.39\n'
    exit 0
fi
# glibc built with a distribution's pkgversion in place of `GNU libc`; the
# copyright block after the banner is the same in every glibc build.
if [ "${FAKE_LDD:-}" = glibc-vendor ]; then
    printf 'ldd (Gentoo 2.39-r6 (patchset 4)) 2.39\n'
    printf 'Copyright (C) 2024 Free Software Foundation, Inc.\n'
    printf 'This is free software; see the source for copying conditions.  There is NO\n'
    printf 'warranty; not even for MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.\n'
    printf 'Written by Roland McGrath and Ulrich Drepper.\n'
    exit 0
fi
# The same vendor-banner glibc, but with its authors line translated as glibc's
# bash ldd renders it outside the C locale (TEXTDOMAIN=libc): the installer
# must probe ldd in the C locale, so only a C-locale probe sees English.
if [ "${FAKE_LDD:-}" = glibc-vendor-translated ]; then
    printf 'ldd (Gentoo 2.39-r6 (patchset 4)) 2.39\n'
    printf 'Copyright (C) 2024 Free Software Foundation, Inc.\n'
    printf 'This is free software; see the source for copying conditions.  There is NO\n'
    printf 'warranty; not even for MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.\n'
    # GNU gettext honors LANGUAGE ahead of LC_ALL, so model that override too.
    case "${LANGUAGE:-${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}}" in
        C | POSIX) printf 'Written by Roland McGrath and Ulrich Drepper.\n' ;;
        *) printf 'Geschrieben von Roland McGrath und Ulrich Drepper.\n' ;;
    esac
    exit 0
fi
# A banner of glibc's shape and generic FSF notice from a tool that is not
# glibc: the banner and notice alone must not select the GNU asset.
if [ "${FAKE_LDD:-}" = vendor-other ]; then
    printf 'ldd (Acme Tools 1.0) 1.0\n'
    printf 'Copyright (C) 2024 Free Software Foundation, Inc.\n'
    printf 'Written by the Acme Tools maintainers.\n'
    exit 0
fi
printf 'ldd: unrecognized libc report\n' >&2
exit 1
LDD
chmod +x "$fixture/bin/ldd"

# Model a musl loader being present even when ldd is absent or reports glibc.
mkdir "$fixture/lib"
musl_loader="$fixture/lib/ld-musl-$test_arch.so.1"
: > "$musl_loader"

export PATH="$fixture/bin:$PATH"
export EXPECTED_TAG="$version" EXPECTED_ASSET="$asset" FIXTURE_ASSETS="$fixture/assets"
export FIXTURE_LOG="$fixture/downloads"
export CANON_INSTALL_DIR="$fixture/install"
export CANON_RELEASE_PUBLIC_KEY_FILE="$fixture/key.pub"
export CANON_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1
: > "$FIXTURE_LOG"

fail() {
    printf 'test-install: %s\n' "$*" >&2
    exit 1
}

# An install writes the verified binary, version-pinned.
FAKE_LDD=glibc FAKE_MUSL_LOADER_PATH="$musl_loader" sh install.sh "$version"
installed="$CANON_INSTALL_DIR/canon"
test "$("$installed" --version | cut -d ' ' -f 1,2)" = "canon ${version#v}"
cmp "$binary" "$installed"

# Exercise Linux libc detection even when this fixture runs on macOS.
export EXPECTED_ASSET="$gnu_asset"
FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc \
    FAKE_MUSL_LOADER_PATH="$musl_loader" sh install.sh "$version"
test "$("$installed" --version | cut -d ' ' -f 1,2)" = "canon ${version#v}"
cmp "$binary" "$installed"

# A glibc whose distribution replaced the `GNU libc` pkgversion still selects
# the GNU asset: the fake curl refuses any other URL.
FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc-vendor \
    sh install.sh "$version"
test "$("$installed" --version | cut -d ' ' -f 1,2)" = "canon ${version#v}"
cmp "$binary" "$installed"

# The same vendor-banner glibc still selects the GNU asset when the caller's
# locale would translate its authors line: the installer probes ldd in the C
# locale. The fake curl refuses any other URL. First show the fixture really
# is translated outside the C locale and English inside it.
FAKE_LDD=glibc-vendor-translated \
    LANGUAGE=de LC_ALL=de_DE.UTF-8 ldd --version | grep -Fq 'Geschrieben von'
env -u LANGUAGE LC_ALL=C FAKE_LDD=glibc-vendor-translated ldd --version |
    grep -Fq 'Written by Roland McGrath and Ulrich Drepper'
FAKE_LDD=glibc-vendor-translated LANGUAGE=de LC_ALL=C ldd --version |
    grep -Fq 'Geschrieben von'
for caller_locale in 'LANGUAGE=de LC_ALL=de_DE.UTF-8' 'LANGUAGE=de LC_ALL=C' \
    'LANGUAGE=de' 'LC_ALL=de_DE.UTF-8' 'LANG=de_DE.UTF-8'; do
    # shellcheck disable=SC2086
    env -u LC_ALL -u LC_MESSAGES -u LANGUAGE -u LANG $caller_locale \
        FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc-vendor-translated \
        sh install.sh "$version"
    test "$("$installed" --version | cut -d ' ' -f 1,2)" = "canon ${version#v}"
    cmp "$binary" "$installed"
done

# A Linux host with a musl loader but no ldd must be refused before download.
# Keep only the commands needed to get as far as the fake download, with no
# ldd on PATH, so the old fallback would try the GNU checksum URL.
mkdir "$fixture/no-ldd-bin"
checksum_tool=sha256sum
command -v sha256sum >/dev/null 2>&1 || checksum_tool=shasum
for command in grep "$checksum_tool" mktemp rm cp cat mkdir install mv; do
    ln -s "$(command -v "$command")" "$fixture/no-ldd-bin/$command"
done
ln -s "$fixture/bin/uname" "$fixture/no-ldd-bin/uname"
ln -s "$fixture/bin/curl" "$fixture/no-ldd-bin/curl"
[ -f "$musl_loader" ] || fail "no simulated musl loader for the missing-ldd case"
if PATH="$fixture/no-ldd-bin" /bin/sh -c 'command -v ldd >/dev/null 2>&1'; then
    fail "missing-ldd fixture unexpectedly has ldd on PATH"
fi
: > "$FIXTURE_LOG"
if PATH="$fixture/no-ldd-bin" FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" \
    /bin/sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted Linux with a musl loader and no ldd"
fi
grep -F 'could not confirm glibc from ldd' "$fixture/error" > /dev/null ||
    fail "no actionable error when ldd is absent"
[ ! -s "$FIXTURE_LOG" ] || fail "installer downloaded without an ldd report"
cmp "$binary" "$installed"

# On macOS the same minimal PATH reaches the verification tool checks without ldd.
for tool in awk cmp; do
    if PATH="$fixture/no-ldd-bin" FAKE_UNAME_S=Darwin FAKE_UNAME_M="$test_arch" \
        /bin/sh install.sh "$version" > "$fixture/error" 2>&1; then
        fail "installer accepted missing $tool"
    fi
    grep -F "$tool is required" "$fixture/error" >/dev/null || fail "no missing $tool error"
    [ ! -s "$FIXTURE_LOG" ] || fail "installer downloaded without $tool"
    ln -s "$(command -v "$tool")" "$fixture/no-ldd-bin/$tool"
done

# An installed but unusable ldd report is also insufficient evidence for GNU.
: > "$FIXTURE_LOG"
if FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=unknown \
    sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted an unrecognized libc report"
fi
grep -F 'could not confirm glibc from ldd' "$fixture/error" > /dev/null ||
    fail "no actionable error for an unrecognized libc report"
[ ! -s "$FIXTURE_LOG" ] || fail "installer downloaded with an unrecognized libc report"
cmp "$binary" "$installed"

# A non-glibc banner shaped like glibc's is still insufficient evidence for GNU.
: > "$FIXTURE_LOG"
if FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=vendor-other \
    sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted a non-glibc vendor banner"
fi
grep -F 'could not confirm glibc from ldd' "$fixture/error" > /dev/null ||
    fail "no actionable error for a non-glibc vendor banner"
[ ! -s "$FIXTURE_LOG" ] || fail "installer downloaded with a non-glibc vendor banner"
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
grep -F 'supported systems are macOS and Linux' "$fixture/error" > /dev/null ||
    fail "no system error"
if FAKE_UNAME_M=riscv64 sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted an unsupported CPU"
fi
grep -F 'unsupported CPU architecture' "$fixture/error" > /dev/null || fail "no CPU error"
: > "$FIXTURE_LOG"
if FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=musl \
    sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted a musl Linux system"
fi
grep -F 'need glibc and this system uses musl' "$fixture/error" > /dev/null || fail "no musl error"
[ ! -s "$FIXTURE_LOG" ] || fail "installer downloaded on an unsupported platform"
cmp "$binary" "$installed"

# A bad download must fail before replacing the previously installed binary.
cp "$fixture/assets/$EXPECTED_ASSET" "$fixture/good-binary"
printf 'damaged\n' >> "$fixture/assets/$EXPECTED_ASSET"
if FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc \
    sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted an invalid checksum"
fi
grep -F 'SHA-256 mismatch' "$fixture/error" > /dev/null || fail "no checksum error"
cmp "$binary" "$installed"
cp "$fixture/good-binary" "$fixture/assets/$EXPECTED_ASSET"

# Refuse invalid signatures or identities before downloading the binary.
# Each case starts from a good, signed list.
install_refused() {
    # install_refused CASE MESSAGE: the installer exits 1 with MESSAGE, never
    # fetches the binary and leaves the installed one alone.
    : > "$FIXTURE_LOG"
    if FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc \
        sh install.sh "$version" > "$fixture/error" 2>&1; then
        fail "installer accepted $1"
    fi
    grep -F "$2" "$fixture/error" > /dev/null || fail "no actionable error for $1"
    if grep -F "/$EXPECTED_ASSET" "$FIXTURE_LOG" | grep -v 'canon-checksums' > /dev/null; then
        fail "installer downloaded the binary after refusing $1"
    fi
    cmp "$binary" "$installed"
}

restore_signed() {
    write_checksums
    sign_checksums "$fixture/key.pem"
}

# A tampered list: a digest swapped after signing.
sed "s/^[0-9a-f]\{64\}/$(printf '%064d' 0)/" \
    "$fixture/assets/canon-checksums.txt" > "$fixture/tampered"
cp "$fixture/tampered" "$fixture/assets/canon-checksums.txt"
install_refused "a checksum list altered after signing" "does not verify"
restore_signed

# A list signed by some other key.
sign_checksums "$fixture/other-key.pem"
install_refused "a checksum list signed by an untrusted key" "does not verify"
restore_signed

# A garbage signature.
printf 'not a signature\n' > "$fixture/assets/canon-checksums.txt.sig"
install_refused "a malformed signature" "does not verify"
restore_signed

# A missing signature or list is a failed download, not a pass.
mv "$fixture/assets/canon-checksums.txt.sig" "$fixture/sig.away"
install_refused "a release without a signature" "could not download"
mv "$fixture/sig.away" "$fixture/assets/canon-checksums.txt.sig"
mv "$fixture/assets/canon-checksums.txt" "$fixture/list.away"
install_refused "a release without a checksum list" "could not download"
mv "$fixture/list.away" "$fixture/assets/canon-checksums.txt"

# A correctly signed list that omits or repeats the asset gives no checksum to trust.
grep -v " $EXPECTED_ASSET\$" "$fixture/assets/canon-checksums.txt" > "$fixture/short" || :
cp "$fixture/short" "$fixture/assets/canon-checksums.txt"
sign_checksums "$fixture/key.pem"
install_refused "a signed list without the asset" "must list $EXPECTED_ASSET exactly once"
restore_signed
cat "$fixture/assets/canon-checksums.txt" > "$fixture/twice"
grep " $EXPECTED_ASSET\$" "$fixture/assets/canon-checksums.txt" >> "$fixture/twice"
cp "$fixture/twice" "$fixture/assets/canon-checksums.txt"
sign_checksums "$fixture/key.pem"
install_refused "a signed list naming the asset twice" "must list $EXPECTED_ASSET exactly once"
restore_signed

manifest=$fixture/assets/canon-release.txt
list=$fixture/assets/canon-checksums.txt
mv "$manifest" "$fixture/absent"
hint="Releases through v0.2.0 lack canon-release.txt. For an older release, build from a trusted"
install_refused "missing manifest" "$hint"
mv "$fixture/absent" "$manifest"
echo altered >> "$manifest"
install_refused "altered manifest" "SHA-256 mismatch for canon-release.txt"
restore_signed
grep -v '  canon-release\.txt$' "$list" > "$fixture/legacy"
cp "$fixture/legacy" "$list"
sign_checksums "$fixture/key.pem"
install_refused "legacy list" "$hint"
restore_signed

grep '  canon-release\.txt$' "$list" > "$fixture/duplicate"
cat "$fixture/duplicate" >> "$list"
sign_checksums "$fixture/key.pem"
install_refused "duplicate manifest digest" "must list canon-release.txt exactly once"
restore_signed
sed 's/  install.sh$/  install.sh extra/' "$list" > "$fixture/extra"
cp "$fixture/extra" "$list"
sign_checksums "$fixture/key.pem"
install_refused "extra field in signed list" "release identity"
restore_signed

# Sign the changed identity itself, so a valid signature and manifest digest
# are insufficient to install the wrong release or a partial asset set.
awk '{ printf "%s\r\n", $0 }' "$list" > "$fixture/crlf"
cp "$fixture/crlf" "$list"
sign_checksums "$fixture/key.pem"
install_refused "CRLF signed list" "must list $EXPECTED_ASSET exactly once"
restore_signed
case "$test_arch" in aarch64) sibling=x86_64 ;; *) sibling=aarch64 ;; esac
for edit in "s/ $test_arch-unknown-linux-gnu / $sibling-unknown-linux-gnu /" \
    '1s/ canon / other /' '1s/ v/ v99/' "s/ $test_arch-unknown-linux-gnu / other /" \
    '1d' '2d' '2p' '2s/ [0-9a-f]*$/ bad/' '2s/^canon-/other-/'; do
    sed "$edit" "$manifest" > "$fixture/change"
    cp "$fixture/change" "$manifest"
    digest=$(openssl dgst -sha256 -r "$manifest" | cut -d ' ' -f 1)
    sed "s/^.*  canon-release\.txt\$/$digest  canon-release.txt/" "$list" > "$fixture/change"
    cp "$fixture/change" "$list"
    sign_checksums "$fixture/key.pem"
    install_refused "signed identity changed by $edit" "release identity"
    restore_signed
done

# Without the override, the installer trusts only its embedded canon release
# key: a list signed by any other key, this fixture's included, is refused.
: > "$FIXTURE_LOG"
if env -u CANON_RELEASE_PUBLIC_KEY_FILE -u CANON_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE \
    FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc \
    sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer trusted a key other than the embedded release key"
fi
grep -F 'canon release signing key' "$fixture/error" > /dev/null ||
    fail "no error for an untrusted signer"
cmp "$binary" "$installed"

# A replacement key needs its acknowledgement.
if env -u CANON_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE \
    FAKE_UNAME_S=Linux FAKE_UNAME_M="$test_arch" FAKE_LDD=glibc \
    sh install.sh "$version" > "$fixture/error" 2>&1; then
    fail "installer accepted a replacement key without acknowledgement"
fi
grep -F 'ACKNOWLEDGE_TRUST_CHANGE' "$fixture/error" > /dev/null || fail "no acknowledgement error"
cmp "$binary" "$installed"
printf 'test-install: ok\n'
