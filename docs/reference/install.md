---
type: guide
summary: How to install canon from a release binary or build from source, and what canon --version prints.
reader: "Someone installing canon on a workstation or in CI, or checking which build is installed"
question: "How do you install canon, and what does canon --version report?"
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Install

Install `canon` with the release installer `install.sh` on macOS or glibc Linux, or build it from source with Cargo, and check your build with `canon --version`.

## Install from a release

Download `install.sh` from the [GitHub release](https://github.com/constellation-works/canon/releases) and pass the release tag you want:

```sh
sh install.sh vX.Y.Z
```

Run `sh install.sh --help` to see its usage line.

The installer downloads that release's `canon-<target>` binary and its `.sha256` checksum over HTTPS, verifies the SHA-256 digest, and installs `canon` into `$CANON_INSTALL_DIR` (default `~/.local/bin`). Put that directory on your `PATH`.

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

`install.sh` never runs a downloaded script. It downloads only the release binary and its `.sha256` file over HTTPS and exits 1 without installing on any of these conditions:

| Condition | Why the installer refuses |
|---|---|
| Tag is not `vMAJOR.MINOR.PATCH` | Rejects missing tags, extra arguments, leading zeros or other characters |
| Unsupported OS or CPU | Only macOS and Linux on `arm64`/`aarch64` or `x86_64`/`amd64` are supported |
| Linux on musl or unconfirmed glibc | GNU binaries fail on musl; `ldd --version` must confirm glibc |
| Missing `curl` or SHA-256 tool | Requires `curl` and either `sha256sum` or `shasum` on `PATH` |
| Invalid or mismatched `.sha256` | Requires 64 lowercase hex digits matching the downloaded binary |
| Destination is a link or directory | Refuses to replace a symlink or directory at `$CANON_INSTALL_DIR/canon` |
