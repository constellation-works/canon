# canon — agent guide

Loaded as both `AGENTS.md` and `CLAUDE.md` (a symlink). canon is a git-only CLI that keeps a canon of versioned engineering rules, vendors pinned copies into the repositories that adopt them, and reports whether each rule is checked, used and still worth keeping; it is for owners who steer agents with their own rules. Its template is the constellation Rust CLI template, version 43, kind `cli`, recorded in `template.toml`.

## Rules

- Work only on authorized scope. Neither implementation nor a PR request authorizes merging.
- Keep the template's architecture from the first command, even when a whole feature would fit in one file: replace the example domain in place, route a command from `main` and its handler through the kit's chokepoint and the core app to the store's record repositories, use the shared kit for infrastructure, and keep the dependency checks and tests. Moving file access, queries and rules out of handlers later costs repeated refactors, as it did in Scribe and Orbit.
- Before a new command's first commit, trace it against [ARCHITECTURE.md](ARCHITECTURE.md) and run the template gates. The template evolves upstream: the integrated revision you generated from is the baseline, and its design decisions settle a layout in transition.
- Before changing anything under `crates/`, read the [development rules](docs/development.md): layers, the kit, lints, boundaries, commands and MCP tools, auditing, output, environment variables, errors, contracts, store writes and tests.
- Don't add a crate, or a dependency between crates, without updating [`ARCHITECTURE.md`](ARCHITECTURE.md) and `scripts/check-dependency-direction.sh` in the same change (STD-02 R6). Every crate and top-level module has its place in `docs/architecture/<crate>.md` and a first-line `//!` doc, and `scripts/check-architecture-map.sh` (in `make structure`) fails on a unit the map misses, a path it names that does not exist, or a unit without that doc (STD-02 R43).
- Update affected docs in the same PR as the code; stale docs are a review blocker. Edit `AGENTS.md` only when a rule, a command or a pointer in it changes; a new feature is described in its own docs.
- Don't touch `CHANGELOG.md` during tasks; it is compiled at release time.
- Outside the constellation umbrella the standards are plain vendored files that `docs/standards/check.sh` only verifies.

## Branching

- `main` — releases only. `agent-main` — dev integration; every task PR targets it.

## Gates

- `make ci-fast` (no compile; `make help` lists its checks), `make ci-lint` and `make goldens` must pass before a task moves to review.
- After an intended change to help or output, run `make goldens UPDATE=1` and review the diff as a contract change.
- `make ci` (everything, including tests and doctests) runs in CI on Linux and macOS.
- Report commands and outcomes at handoff — passed, failed, not run — never "tested" (STD-04 R16).

<!-- constellation-standards:begin -->
<!-- Managed by the constellation's operations/scripts/sync-standards.sh; edits inside this block are overwritten. -->
## Constellation standards

This repository adopts these constellation standards, vendored read-only in `docs/standards/` (each a directory: `STD-nn.md` holds the rules, `why.md` and `checks.md` the reasons and gates):

- `STD-01@6` — [docs/standards/STD-01-cli-surface/STD-01.md](docs/standards/STD-01-cli-surface/STD-01.md): CLI surface — command grammar, inputs and effects, output modes, errors, help, and golden-tested public surfaces
- `STD-02@11` — [docs/standards/STD-02-rust-architecture-and-errors/STD-02.md](docs/standards/STD-02-rust-architecture-and-errors/STD-02.md): Rust architecture and errors — layering, visibility, typed errors, failure semantics, idiom and naming, logging, and…
- `STD-03@2` — [docs/standards/STD-03-concurrency-and-process-safety/STD-03.md](docs/standards/STD-03-concurrency-and-process-safety/STD-03.md): Concurrency and process safety — locks, channels, durable writes, state evolution, subprocess lifecycles, destructive…
- `STD-04@2` — [docs/standards/STD-04-testing-and-verification/STD-04.md](docs/standards/STD-04-testing-and-verification/STD-04.md): Testing and verification — test design, hermetic tests, honest gates, docs as contracts, and evidence-based…
- `STD-05@1` — [docs/standards/STD-05-security-boundaries/STD-05.md](docs/standards/STD-05-security-boundaries/STD-05.md): Security boundaries — authority, filesystem containment, child environments, redaction, local network surfaces, supply…
- `STD-06@5` — [docs/standards/STD-06-design-docs-and-feature-tracking/STD-06.md](docs/standards/STD-06-design-docs-and-feature-tracking/STD-06.md): Design docs and feature tracking — one folder per feature, a delivery stage separate from doc approval, a generated…
- `STD-08@4` — [docs/standards/STD-08-economy/STD-08.md](docs/standards/STD-08-economy/STD-08.md): Economy — bounded agent context, delta-only records, one channel per ask, bookkeeping off the page, one-line errors…
- `STD-09@6` — [docs/standards/STD-09-project-docs/STD-09.md](docs/standards/STD-09-project-docs/STD-09.md): Project docs — a shared structure for the README and common repository documentation
- `STD-11@6` — [docs/standards/STD-11-agent-context/STD-11.md](docs/standards/STD-11-agent-context/STD-11.md): Agent context files — skills and instruction files loaded by an agent harness
- `STD-12@7` — [docs/standards/STD-12-source-style/STD-12.md](docs/standards/STD-12-source-style/STD-12.md): Source style — names, vertical spacing, line width and the formatter gate, as a language-neutral core with one profile…

Follow them; they are normative. To deviate from a rule, record a decision in `docs/design/<feature>/4_decisions.md` citing `STD-nn@<version> §Rn`; never edit `docs/standards/` (`sh docs/standards/check.sh` enforces this).
Reviewers check every change against the adopted standards and report violations as `STD-nn §Rn` with file:line evidence.
<!-- constellation-standards:end -->
