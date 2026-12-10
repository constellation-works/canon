---
type: guide
summary: How to install canon from a release binary or build from source, and what canon --version prints.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Install

From a release, download `install.sh` from the
[GitHub release](https://github.com/constellation-works/canon/releases) and
run it with the release tag:

```sh
sh install.sh vX.Y.Z
```

It supports macOS, and Linux with glibc, on arm64 and x86_64. The Linux
binaries are GNU builds: they do not run on a musl system such as Alpine, so the
installer refuses one; build from source there. It downloads that release's
`canon-<target>` binary and its `.sha256`, refuses a binary whose SHA-256 does
not match, and installs `canon` in `$CANON_INSTALL_DIR`, default
`~/.local/bin`; put that directory on `PATH`. It never runs a downloaded
script, and it refuses an unsupported system or CPU, a tag that is not
`vMAJOR.MINOR.PATCH` and a destination that is a link or a directory.

From source, with a Rust toolchain and Cargo:

```sh
cargo install --git https://github.com/constellation-works/canon --locked canon
```

Contributors install from a checkout, which installs the checked-out code:

```sh
cargo install --path crates/canon --locked
```

`canon --version` prints the installed version and the commit it was built from: `canon 0.1.0 (a3f8e3f)`, with `-dirty` after the hash when the tree had changes. A build without git metadata (a crates tarball) prints `canon 0.1.0`. The MCP server reports the same text as its `serverInfo` version.
