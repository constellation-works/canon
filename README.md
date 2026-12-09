<div align="center">
  <h1>canon</h1>
  <p>Versioned engineering rules for the repositories agents work in.</p>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-0.1.0-blue" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT licence"></a>
</div>

A git-only CLI that keeps a canon of versioned engineering rules, each with its reason, origin and check, vendors pinned copies into the repositories that adopt them, and reports whether each rule is checked, used and still worth keeping.
This pre-1.0 CLI provides `init`, `lint`, `migrate`, `amend`, `reindex` and `foresight` for managing a canon, plus `adopt`, `fetch`, `sync`, `check` and `resolve` for repositories that adopt one; `help` prints command help, `setup` installs the agent skill, `mcp` serves the commands as MCP tools, and the [user guide](docs/usage.md) explains command usage.

## Quick start

Prerequisites: macOS or Linux on arm64 or x86_64, a POSIX shell, `curl`, and `sha256sum` or `shasum`.

```sh
curl --fail --show-error --location --output install.sh https://github.com/constellation-works/canon/releases/download/vX.Y.Z/install.sh
sh install.sh vX.Y.Z
```

The installer verifies the binary's SHA-256 and installs `canon` in `~/.local/bin`, or in `CANON_INSTALL_DIR`. Replace `vX.Y.Z` with the release tag.

Or build it from source with a Rust toolchain and Cargo:

```sh
cargo install --git https://github.com/constellation-works/canon --locked canon
```

Contributors install from a checkout with `cargo install --path crates/canon --locked`.

Start a canon, then check that it follows the format.

```sh
canon init my-rules our-canon
canon lint our-canon
```

## Agent plugin

The [`canon` skill](skills/canon/SKILL.md) and the MCP server ship as one plugin for Claude Code, Codex and Antigravity. With `canon` on `PATH`, install the skill for each harness found, then run the MCP commands it prints:

```sh
canon setup
```

[Agent plugin](docs/usage.md#agent-plugin) also covers installing the plugin from this checkout.

## Starting point
Generated from the constellation Rust CLI template, version 43, kind `cli`; [`template.toml`](template.toml) records both.
Its template baseline and kind are recorded in [`template.toml`](template.toml).

## Learn more

- [Documentation index](docs/INDEX.md) for the documentation home.

- [User guide](docs/usage.md) for commands and troubleshooting.
- [Configuration](docs/usage.md#configuration) for flags, environment variables and defaults.
- [Architecture](ARCHITECTURE.md) for the crate layout and dependency rules.
- [Orbit adapter](orbit-plugin/README.md) for canon's tools in an Orbit workspace.
- [Feature board](docs/design/FEATURES.md) for design documents and their delivery stages.
- [Changelog](CHANGELOG.md) for release history.

## Contributing

See the [contributing guide](CONTRIBUTING.md) for the development gates and test workflow, and [SECURITY.md](SECURITY.md) to report a security problem.

This repository follows the constellation standards vendored in [`docs/standards/`](docs/standards/). Outside the constellation umbrella the standards are plain vendored files that `docs/standards/check.sh` only verifies.

## Licence

This project uses the [MIT License](LICENSE).
