<div align="center">
  <img src="docs/assets/logo.svg" alt="canon logo" width="96" height="96">
  <h1>canon</h1>
  <p>Versioned engineering rules for the repositories agents work in.</p>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-0.1.0-blue" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT licence"></a>
</div>

Canon keeps your engineering standards in one place and gives every repository a pinned copy, with a check that enforces them. Your agents adopt, sync and check the rules; you decide what the rules say.

**Status:** pre-1.0; commands and file formats may change.

## Quick start

Prerequisites: macOS, or Linux with glibc (not musl), on arm64 or x86_64, with `curl` and `sha256sum` or `shasum`.

```sh
curl --fail --show-error --location --output install.sh https://github.com/constellation-works/canon/releases/download/vX.Y.Z/install.sh
sh install.sh vX.Y.Z
canon setup
```

1. `install.sh` verifies the binary and installs `canon` in `~/.local/bin`. Replace `vX.Y.Z` with the release tag.
2. `canon setup` installs the skill for Claude Code, Codex and Antigravity. For Claude Code and Codex it prints the command that registers the MCP server; for Antigravity it writes the canon plugin, MCP configuration included, to `~/.gemini/config/plugins/canon/` and prints only a restart.
3. Open a new chat and ask an agent to adopt a standard in your repository, or try a canon of your own:

```sh
canon init my-rules our-canon
canon lint our-canon
```

<details>
<summary>Build from source</summary>

With a Rust toolchain and Cargo: `cargo install --git https://github.com/constellation-works/canon --locked canon`. Contributors install from a checkout with `cargo install --path crates/canon --locked`.
</details>

## How it works

Your standards live in one repository, as numbered standards (`STD-12`) of numbered rules (`§R12`), each with its reason and its check. A repository adopts the standards it needs, and an agent syncs pinned copies into its `docs/standards/`. From then on the repository's CI runs the checks. When an agent finds a rule missing or wrong, it files a gap. A standard you state in a session is filed the same way. Each one comes back to you as a decision. The approved change becomes a new version, and each repository moves to it when an agent syncs.

## Learn more

- [Documentation](docs/README.md): start here for setup, adopting a canon, checking a repository and writing rules.
- [Guide](docs/usage.md): what to ask your agents for, the commands worth running yourself and where decisions come back to you.
- [Command reference](docs/reference/README.md): every command, flag, output field and refusal code, and the [configuration](docs/reference/settings.md#configuration) variables.
- [Format](docs/format.md): how a canon and an adopting repository lay out their files.
- [Orbit adapter](orbit-plugin/README.md): canon's intake and inbox in an Orbit workspace.
- [Documentation index](docs/INDEX.md), the [architecture](ARCHITECTURE.md) and the [feature board](docs/design/FEATURES.md).
- [Changelog](CHANGELOG.md): release history.

## Contributing

See the [contributing guide](CONTRIBUTING.md) for the development gates, and [SECURITY.md](SECURITY.md) to report a security problem.

## Licence

This project uses the [MIT License](LICENSE).
