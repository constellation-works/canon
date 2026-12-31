---
type: guide
summary: How to install canon through npm, a release binary, or from source, what canon --version prints, and how to load shell completions.
reader: "Someone installing canon on a workstation or in CI, or checking which build is installed"
question: "How do you install canon, and what does canon --version report?"
created_date: 2026-12-10
updated_date: 2026-12-31
---

# Install

Install `canon` through the `@orbit-tools/canon` npm package or the release installer `install.sh` on macOS or glibc Linux, or build it from source with Cargo, and check your build with `canon --version`.

## Contents

- [Install with npm](#install-with-npm)
- [Install from a release](#install-from-a-release)
- [Build from source](#build-from-source)
- [Check the installed version](#check-the-installed-version)
- [What the installer checks and refuses](#what-the-installer-checks-and-refuses)
- [Shell completions](#shell-completions)

## Install with npm

Install the `@orbit-tools/canon` proxy package globally (requires Node 18 or newer):

```sh
npm install -g @orbit-tools/canon
canon --version
```

The package carries no native binary. Its postinstall selects GitHub Release tag `v<version>` from the npm package version. It uses Node's `crypto` and the embedded canon release key to verify the signed checksum list, the release identity and the binary as described below. It needs no `openssl`.

Under npm 12 or `--ignore-scripts`, the first `canon` command downloads and verifies the binary the same way, or approve postinstall with `npm install -g --allow-scripts=@orbit-tools/canon @orbit-tools/canon`. See [npm/README.md](../../npm/README.md) for `CANON_BINARY` and `CANON_SKIP_DOWNLOAD`.

## Install from a release

Use a [release](https://github.com/constellation-works/canon/releases) that includes `canon-release.txt`. Replace `vX.Y.Z` in both steps with its exact tag. You need `curl`, `openssl`, `awk`, `cmp` and either `sha256sum` or `shasum`.

**Older releases.** Releases through `v0.2.0` lack the manifest. The new installers and these commands refuse them. To install `v0.2.0`, follow the [v0.2.0 installation guide](https://github.com/constellation-works/canon/blob/v0.2.0/docs/reference/install.md#install-from-a-release), which verifies the signed checksums without authenticating the tag. Build from a trusted checkout of the older tag if you need another older release. Earlier installers can still select their original filenames on new releases, but they cannot authenticate the tag. Release `v0.1.0` also lacks a signature.

1. The first time, get the release signing key and keep it for later versions:

   ```sh
   curl --fail --show-error --location --proto '=https' --proto-redir '=https' \
     --output canon-release-signing.pub \
     https://raw.githubusercontent.com/constellation-works/canon/vX.Y.Z/release-signing.pub
   ```

2. In the same directory, download the installer, verify its signed digest and release identity with that key, and run it. The commands stop at the first failure, before `install.sh` runs:

   ```sh
   (
     set -eu
     version=vX.Y.Z
     key=$PWD/canon-release-signing.pub
     dir=$(mktemp -d)
     cd "$dir"
     release=https://github.com/constellation-works/canon/releases/download/$version
     for asset in install.sh canon-release.txt canon-checksums.txt canon-checksums.txt.sig; do
       curl --fail --show-error --location --proto '=https' --proto-redir '=https' \
         --output "$asset" "$release/$asset"
     done
     openssl dgst -sha256 -verify "$key" -signature canon-checksums.txt.sig canon-checksums.txt
     test "$(openssl dgst -sha256 -r canon-release.txt | cut -d ' ' -f 1)  canon-release.txt" = \
       "$(grep ' canon-release\.txt$' canon-checksums.txt)" ||
       { echo 'Release identity digest mismatch' >&2; exit 1; }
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
     ' canon-checksums.txt > expected-release
     cmp expected-list canon-checksums.txt
     cmp expected-release canon-release.txt
     test "$(openssl dgst -sha256 -r install.sh | cut -d ' ' -f 1)  install.sh" = \
       "$(grep ' install\.sh$' canon-checksums.txt)" ||
       { echo 'install.sh does not match the signed checksum list' >&2; exit 1; }
     sh install.sh "$version"
   )
   ```

The key you download in step 1 is trusted on first use: it comes from the same GitHub repository as the release, so the check cannot detect a repository that was already compromised that day. To lower that risk, compare the key with the one inside the `@orbit-tools/canon` npm package (`scripts/install-binary.js`), which is published separately. With a key you already hold, the check detects any later change to `install.sh` that the key's owner did not sign.

The installer authenticates `canon-checksums.txt` with its detached RSA/SHA-256 signature and the embedded [release key](../../release-signing.pub). It checks the digest of `canon-release.txt` against that list, then verifies the product `canon`, exact requested tag and every expected filename, target and digest. The commands above do the same before running `install.sh`.

The installer downloads `canon-<target>`, checks its SHA-256 and installs `canon` into `$CANON_INSTALL_DIR` (default `~/.local/bin`). Put that directory on your `PATH`.

It supports macOS and Linux with glibc on `arm64` (`aarch64`) and `x86_64` (`amd64`). The Linux binaries are GNU builds and do not run on musl systems such as Alpine; build from source there.

## Build from source

With a Rust toolchain and Cargo, install directly from the git repository:

```sh
cargo install --git https://github.com/constellation-works/canon --locked canon
```

Contributors working in a local checkout can install the checked-out revision:

```sh
cargo install --path crates/canon --locked
```

## Check the installed version

Run `canon --version` to print the installed package version and the abbreviated git commit it was built from, for example `canon 0.1.0 (a3f8e3f)`. The hash has at least 7 characters: Git gives more when 7 would not name one commit in that checkout.

When the checkout had uncommitted changes at build time, `-dirty` follows the hash (`canon 0.1.0 (a3f8e3f-dirty)`).

A build without its own git metadata — such as a crates tarball or a source tree nested inside another git repository — prints the version alone (`canon 0.1.0`).

The [MCP server](mcp.md) reports that same version-and-commit string without the leading `canon ` prefix (for example, `0.1.0 (a3f8e3f)`) in `serverInfo.version`, with `"canon"` in `serverInfo.name`.

## What the installer checks and refuses

`install.sh` never runs a downloaded script. It downloads only the signed checksum list, its signature, the identity manifest and the release binary over HTTPS and exits 1 without installing on any of these conditions:

| Condition | Why the installer refuses |
|---|---|
| Tag is not `vMAJOR.MINOR.PATCH` | Rejects missing tags, extra arguments, leading zeros or other characters |
| Unsupported OS or CPU | Only macOS and Linux on `arm64`/`aarch64` or `x86_64`/`amd64` are supported |
| Linux on musl or unconfirmed glibc | GNU binaries fail on musl; `ldd --version` must confirm glibc |
| Missing download or verification tool | Requires `curl`, `openssl`, `awk`, `cmp` and either `sha256sum` or `shasum` on `PATH` |
| Checksum list or signature missing, or the signature does not verify | The list must be signed by the canon release key before any checksum in it is trusted |
| Missing, malformed, repeated or inconsistent release identity | Requires the exact product, tag and complete set of asset names, targets and digests covered by the signed list |
| List does not name the binary exactly once, or the digest is invalid or mismatched | Requires one entry of 64 lowercase hex digits matching the downloaded binary |
| Destination is a link or directory | Refuses to replace a symlink or directory at `$CANON_INSTALL_DIR/canon` |

## Shell completions

`canon completions <shell>` prints a completion script for `bash`, `zsh` or `fish` to stdout. Save it where your shell loads completions, for example as `_canon` in a directory on zsh's `fpath`:

```sh
canon completions zsh
```

Regenerate the script after an upgrade so new commands and flags complete.
