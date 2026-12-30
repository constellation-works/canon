#!/bin/sh
# Offline installer fixtures only. Use the supplied sidecars for staged targets
# and inert digests for assets the test never serves. The caller signs the list.
set -eu
cd "$1"
digest() {
    openssl dgst -sha256 -r "$1" | cut -d ' ' -f 1
}
empty=$(printf '%064d' 0)
{
    printf 'canon-release-v1 canon %s\n' "$2"
    for arch in aarch64 x86_64; do
        for os in apple-darwin unknown-linux-gnu; do
            target=$arch-$os
            name=canon-$target
            binary=$empty
            sidecar=$empty
            if [ -f "$name.sha256" ]; then
                binary=$(cut -d ' ' -f 1 "$name.sha256")
                sidecar=$(digest "$name.sha256")
            fi
            printf '%s %s %s\n' "$name" "$target" "$binary" "$name.sha256" "$target" "$sidecar"
        done
    done
    installer=$empty
    if [ -f install.sh ]; then installer=$(digest install.sh); fi
    printf 'install.sh portable %s\n' "$installer"
} > canon-release.txt
{
    awk 'NR > 1 { print $3 "  " $1 }' canon-release.txt
    printf '%s  canon-release.txt\n' "$(digest canon-release.txt)"
} | LC_ALL=C sort -k 2 > canon-checksums.txt
