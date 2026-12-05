<div align="center">
  <h1>canon</h1>
  <p>Versioned engineering rules for the repositories agents work in.</p>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-0.1.0-blue" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT licence"></a>
</div>

A git-only CLI that keeps a canon of versioned engineering rules, each with its reason, origin and check, vendors pinned copies into the repositories that adopt them, and reports whether each rule is checked, used and still worth keeping.
This project is pre-1.0: `canon init`, `canon lint` and `canon migrate` are built beside the template's note example, while vendoring and the rule reports are still design in [docs/design/canon/](docs/design/canon/).

## Quick start

Prerequisites: a Rust toolchain with Cargo and a checkout of this repository.

```sh
cargo install --path crates/canon --locked
```

See where it keeps its data, and the store's format once one exists.

```sh
canon status
```

Add a note and see it in the list.

```sh
canon note add "Call the plumber" --tag home --priority high
canon note list
```

## Starting point
Generated from the constellation Rust CLI template, version 43, kind `cli`; [`template.toml`](template.toml) records both.
Its template baseline and kind are recorded in [`template.toml`](template.toml).

## Learn more

- [Documentation index](docs/INDEX.md) for the documentation home.

- [User guide](docs/usage.md) for commands and troubleshooting.
- [Configuration](docs/usage.md#configuration) for flags, environment variables and defaults.
- [Architecture](ARCHITECTURE.md) for the crate layout and dependency rules.
- [Feature board](docs/design/FEATURES.md) for design documents and their delivery stages.
- [Changelog](CHANGELOG.md) for release history.

## Contributing

See the [contributing guide](CONTRIBUTING.md) for the development gates and test workflow, and [SECURITY.md](SECURITY.md) to report a security problem.

This repository follows the constellation standards vendored in [`docs/standards/`](docs/standards/). Outside the constellation umbrella the standards are plain vendored files that `docs/standards/check.sh` only verifies.

## Licence

This project uses the [MIT License](LICENSE).
