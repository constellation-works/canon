---
type: guide
summary: How to set up a checkout of canon, the checks a change must pass, and how agents may work on it.
reader: "A contributor or coding agent setting up a checkout and preparing a pull request"
question: "How do you set up a checkout of canon, which checks must a change pass, and how may coding agents contribute?"
created_date: 2026-11-22
updated_date: 2026-12-29
---

# Contributing

Install Rust through rustup along with Git, Make, Python 3, and `jq`, target `agent-main` after passing the `make` gates below, and follow [AGENTS.md](AGENTS.md) when working with a coding agent.

For the codebase map and coding rules, see [canon documentation](docs/README.md), [ARCHITECTURE.md](ARCHITECTURE.md), and the [development rules](docs/development.md). When a new feature needs a design, copy the appropriate scaffold from [design conventions](docs/design/CONVENTIONS.md).

## Setup

Install these tools before building or running the gates:

- **Rust (via rustup):** Rustup reads [`rust-toolchain.toml`](rust-toolchain.toml) and installs the pinned toolchain with `rustfmt` and Clippy.
- **Git, Make, Python 3, and `jq`:** `jq` is required by `scripts/check-dependency-direction.sh` to inspect `cargo metadata`.

Both [Linux CI](.github/workflows/ci.yml) and [macOS CI](.github/workflows/ci-macos.yml) read [`rust-toolchain.toml`](rust-toolchain.toml) and pin the `cargo-deny` and `cargo-nextest` versions. Locally, the Makefile warns if `cargo-deny` or `cargo-nextest` is missing and falls back to plain `cargo test` when nextest is unavailable; CI requires both tools.

## Required checks

Pull requests target `agent-main`. [Linux CI](.github/workflows/ci.yml) uses `.github/ci_docs.py` to select a docs-only run for eligible prose-only pull request diffs. On `agent-main` pushes, it selects docs-only only when the previous push has a green Linux CI run. In either case, Linux CI runs `make docs-check standards-check` and skips compilation, tests, and `make msrv`; unclassified, uncovered, or risky changes keep the full checks.

[macOS CI](.github/workflows/ci-macos.yml) uses the same docs-only selection for pull requests and `agent-main` pushes whose previous `ci-macos` run was green. It skips its native job for those changes. On pull requests that are not docs-only, it can also skip the native job when every changed file meets the portable-diff rules below. An `agent-main` push without prior workflow coverage runs the native job, as do changes the workflow cannot classify safely.

The portable exception covers ordinary text additions, modifications, and deletions (old and new contents contain no NUL byte) consisting only of Markdown files at the repository root, under `docs/`, or directly under `npm/`, plus eligible Rust paths. Rust files qualify under `*-core/src/app/`, `*-core/src/format/`, `cw-base/src/`, or crate test directories. Rust paths and their old or new contents must also contain no portability-risk markers, such as platform APIs or filesystem and process behavior.

The workflow checks diffs on Ubuntu and runs macOS CI if detection fails or cannot establish that every changed file is portable. Other paths, binary (NUL-containing) Markdown or Rust changes, symlink changes, and Rust changes with risk markers keep native coverage enabled. To request native coverage for an otherwise portable pull request, ask a maintainer to dispatch the `ci macos` workflow on the pull request's head ref. Release-candidate coverage is described in [RELEASING.md](RELEASING.md).

To check Windows compilation, start [Windows compile](.github/workflows/windows-compile.yml) manually in Actions. It builds the workspace and test targets for `x86_64-pc-windows-msvc` without running tests. Download the `windows-compile` artifact within 14 days for the compiler log, including failed builds. This diagnostic does not gate merges or establish Windows support.

Before handing a change over, run the relevant gates:

| Command | What it checks |
| --- | --- |
| `make ci-fast` | Formatting, structure, source style, docs, standards, plugin mirror, release version and offline release-script tests, and Orbit plugin unit tests (no compile) |
| `make ci-lint` | Clippy (`-D warnings`) and `cargo-deny` |
| `make test` | `cargo-nextest` (or plain Cargo tests locally) and doctests |
| `make goldens` | `--help`, version, MCP tool list, and environment table goldens against the built binary |
| `make orbit-plugin-test` | Orbit adapter integration tests against the built binary |
| `make installer-test` | Offline `install.sh` smoke test against the built binary |
| `make ci` | All six gates above |

When your change updates generated files, regenerate and commit them in the same pull request:

| When you change | Run | What to commit |
| --- | --- | --- |
| Help text, CLI output, or environment variables | `make goldens UPDATE=1` | Review and commit the updated goldens as a contract change |
| A feature's design stage or next step | `make feature-board` | Commit the updated [feature board](docs/design/FEATURES.md) |
| Adding, removing, or re-summarizing a document | `make doc-index` | Commit the updated [documentation index](docs/INDEX.md) |

## Using agents

Coding agents may write and review changes in this repository. The [agent guide](AGENTS.md) (also symlinked as `CLAUDE.md`) is their brief: standing rules, branch rules, and gates.

An agent-authored change meets the same checks and review as any other, and a person decides what merges. Neither an implementation request nor a passing pull request authorizes an agent to merge. Agents never put an internal task or record id in help, messages, or a public document.
