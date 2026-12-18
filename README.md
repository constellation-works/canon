<div align="center">
  <a href="https://canon.constellation-works.com"><img src="docs/assets/logo.svg" alt="canon" width="96" height="96"></a>
  <h1>canon</h1>
  <p>Versioned engineering rules for the repositories agents work in.</p>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-0.1.1-blue" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT licence"></a>
</div>

Canon keeps your engineering standards in one git repository and gives each adopting repository a pinned copy with checks that enforce them. Your agents adopt, sync, and check the rules; you decide what the rules say.

**Status:** pre-1.0; commands and file formats may change.

## Quick start

Prerequisites: macOS, or Linux with glibc (not musl), on arm64 or x86_64, with Node.js 18 or newer for npm.

```sh
npm install -g @orbit-tools/canon
canon setup
```

1. `npm install -g @orbit-tools/canon` downloads the release binary for your platform, checks its SHA-256 and puts `canon` on `PATH` ([npm package](npm/README.md)).
2. `canon setup` installs the canon skill for Claude Code, Codex, and Antigravity. For Claude Code it prints the command to register the Model Context Protocol (MCP) server; for Codex it prints that command and a restart; for Antigravity it writes the plugin, including its MCP configuration, to `~/.gemini/config/plugins/canon/` and prints a restart.
3. Open a new chat and ask an agent to adopt a standard in your repository, or create a canon of your own to get a first result:

```sh
canon init my-rules our-canon
canon lint our-canon
```

<details>
<summary>Install without npm</summary>

With `curl`, `openssl` and `sha256sum` or `shasum`:

```sh
curl --fail --show-error --location --output install.sh https://github.com/constellation-works/canon/releases/download/vX.Y.Z/install.sh
sh install.sh vX.Y.Z
canon setup
```

Replace `vX.Y.Z` with a tag from [releases](https://github.com/constellation-works/canon/releases). `install.sh` verifies the signature of the release's checksum list and then the binary's SHA-256 checksum, and installs `canon` in `~/.local/bin` (or `CANON_INSTALL_DIR`).
</details>

<details>
<summary>Build from source</summary>

With a Rust toolchain and Cargo, run `cargo install --git https://github.com/constellation-works/canon --locked canon`. Contributors install from a local checkout with `cargo install --path crates/canon --locked`.
</details>

## How it works

Your standards live in one git repository as numbered standards (such as `STD-12`) of numbered rules (`§R12`), each with its reason and its check. An adopting repository declares the standards it needs, and an agent syncs pinned copies into its `docs/standards/` so CI enforces them.

When an agent finds a rule missing or wrong, it files a gap. A standard you state in a session is filed the same way, and each item comes back to you as a decision. Approved changes become a new version that repositories pick up when an agent syncs.

## Learn more

- [Documentation](docs/README.md): start here for setup, adopting a canon, checking a repository, and writing rules.
- [Guide](docs/usage.md): what to ask your agents for, the commands worth running yourself, and where decisions come back to you.
- [Command reference](docs/reference/README.md): every command, flag, output field, refusal code, and [configuration](docs/reference/settings.md#configuration) variable.
- [Format](docs/format.md): how a canon and an adopting repository lay out their files.
- [Orbit adapter](plugin/.orbit-plugin/README.md): canon's intake and inbox in an Orbit workspace.
- [Documentation index](docs/INDEX.md), [architecture](ARCHITECTURE.md), and the [feature board](docs/design/FEATURES.md).
- [Changelog](CHANGELOG.md): release history.

## Contributing

See the [contributing guide](CONTRIBUTING.md) for local setup and development gates, and [SECURITY.md](SECURITY.md) to report a security problem.

## Licence

This project uses the [MIT License](LICENSE).
