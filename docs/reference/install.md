---
type: guide
summary: How to install canon through npm, a release binary, or from source, what canon --version prints, and how to load shell completions.
reader: "Someone installing canon on a workstation or in CI, or checking which build is installed"
question: "How do you install canon, and what does canon --version report?"
created_date: 2026-12-10
updated_date: 2026-12-21
---

# Install

Install `canon` through the `@orbit-tools/canon` npm package or the release installer `install.sh` on macOS or glibc Linux, or build it from source with Cargo, and check your build with `canon --version`.

## Install with npm

Install the `@orbit-tools/canon` proxy package globally (requires Node 18 or newer):

```sh
npm install -g @orbit-tools/canon
canon --version
```

The package carries no native binary: its postinstall uses the npm package version to select GitHub Release tag `v<version>`, downloads `canon-checksums.txt` and `canon-checksums.txt.sig` from that URL, verifies the signature against the release signing key embedded in the package (the same key as `install.sh`, with Node's `crypto`; no `openssl` needed), and only then reads the binary's SHA-256 from that signed list, downloads `canon-<target>`, checks its digest and installs it. This authenticates the checksum-list contents and verifies the binary bytes against the signed entry. The requested tag/package version is not included in the signed data, so these checks do not authenticate that the assets belong to that specific release. A checksum list and matching binary signed for another release with the same key could pass if served at the requested URL. Under npm 12 or `--ignore-scripts`, the first `canon` command downloads and verifies the binary the same way, or approve postinstall with `npm install -g --allow-scripts=@orbit-tools/canon @orbit-tools/canon`. See [npm/README.md](../../npm/README.md) for `CANON_BINARY` and `CANON_SKIP_DOWNLOAD`.

## Install from a release

You need `curl`, `openssl`, and `sha256sum` or `shasum`. Replace `vX.Y.Z` in both steps with a tag from [releases](https://github.com/constellation-works/canon/releases), `v0.1.1` or later: `v0.1.0` has no signature.

1. The first time, get the release signing key and keep it for later versions:

   ```sh
   curl --fail --show-error --location --proto '=https' --proto-redir '=https' \
     --output canon-release-signing.pub \
     https://raw.githubusercontent.com/constellation-works/canon/vX.Y.Z/release-signing.pub
   ```

2. In the same directory, download the installer, verify it with that key, and run it. The commands stop at the first failure, before `install.sh` runs:

   ```sh
   (
     set -eu
     version=vX.Y.Z
     key=$PWD/canon-release-signing.pub
     dir=$(mktemp -d)
     cd "$dir"
     release=https://github.com/constellation-works/canon/releases/download/$version
     for asset in install.sh canon-checksums.txt canon-checksums.txt.sig; do
       curl --fail --show-error --location --proto '=https' --proto-redir '=https' \
         --output "$asset" "$release/$asset"
     done
     openssl dgst -sha256 -verify "$key" -signature canon-checksums.txt.sig canon-checksums.txt
     test "$(openssl dgst -sha256 -r install.sh | cut -d ' ' -f 1)  install.sh" = \
       "$(grep ' install\.sh$' canon-checksums.txt)" ||
       { echo 'install.sh does not match the signed checksum list' >&2; exit 1; }
     sh install.sh "$version"
   )
   ```

The key you download in step 1 is trusted on first use: it comes from the same GitHub repository as the release, so the check cannot detect a repository that was already compromised that day. To lower that risk, compare the key with the one inside the `@orbit-tools/canon` npm package (`scripts/install-binary.js`), which is published separately. With a key you already hold, the check detects any later change to `install.sh` that the key's owner did not sign.

The installer downloads the release's `canon-checksums.txt` and `canon-checksums.txt.sig` over HTTPS and verifies the signature (RSA over SHA-256, with `openssl`) against the release signing key built into `install.sh`, the one committed as [`release-signing.pub`](../../release-signing.pub). Only then does it read the binary's SHA-256 from that signed list, download `canon-<target>`, check its digest, and install `canon` into `$CANON_INSTALL_DIR` (default `~/.local/bin`). Put that directory on your `PATH`. The tag selects the download URL, but the signed list does not include the requested tag, so its signature does not authenticate that the assets belong to that specific release.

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

Run `canon --version` to print the installed package version and the 7-character git commit it was built from — for example, `canon 0.1.0 (a3f8e3f)`.

When the checkout had uncommitted changes at build time, `-dirty` follows the hash (`canon 0.1.0 (a3f8e3f-dirty)`).

A build without its own git metadata — such as a crates tarball or a source tree nested inside another git repository — prints the version alone (`canon 0.1.0`).

The [MCP server](mcp.md) reports that same version-and-commit string without the leading `canon ` prefix (for example, `0.1.0 (a3f8e3f)`) in `serverInfo.version`, with `"canon"` in `serverInfo.name`.

## What the installer checks and refuses

`install.sh` never runs a downloaded script. It downloads only the signed checksum list, its signature and the release binary over HTTPS and exits 1 without installing on any of these conditions:

| Condition | Why the installer refuses |
|---|---|
| Tag is not `vMAJOR.MINOR.PATCH` | Rejects missing tags, extra arguments, leading zeros or other characters |
| Unsupported OS or CPU | Only macOS and Linux on `arm64`/`aarch64` or `x86_64`/`amd64` are supported |
| Linux on musl or unconfirmed glibc | GNU binaries fail on musl; `ldd --version` must confirm glibc |
| Missing `curl`, `openssl` or SHA-256 tool | Requires `curl`, `openssl` and either `sha256sum` or `shasum` on `PATH` |
| Checksum list or signature missing, or the signature does not verify | The list must be signed by the canon release key before any checksum in it is trusted |
| List does not name the binary exactly once, or the digest is invalid or mismatched | Requires one entry of 64 lowercase hex digits matching the downloaded binary |
| Destination is a link or directory | Refuses to replace a symlink or directory at `$CANON_INSTALL_DIR/canon` |

## Shell completions

`canon completions <shell>` prints a completion script for `bash`, `zsh` or `fish` to stdout. Save it where your shell loads completions, for example as `_canon` in a directory on zsh's `fpath`:

```sh
canon completions zsh
```

Regenerate the script after an upgrade so new commands and flags complete.
