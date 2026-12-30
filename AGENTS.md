# canon — agent guide

Loaded as both `AGENTS.md` and `CLAUDE.md` (a symlink). canon is a git-only CLI that keeps a canon of versioned engineering rules, vendors pinned copies into the repositories that adopt them, and reports whether each rule is checked, used and still worth keeping; it is for owners who steer agents with their own rules. Its template is the constellation Rust CLI template, version 43, kind `cli`, recorded in `template.toml`.

## Rules

- Work only on authorized scope. Neither implementation nor a PR request authorizes merging.
- Keep the template's architecture from the first command, even when a whole feature would fit in one file: replace the example domain in place, route a command from `main` and its handler through the kit's chokepoint and the core app to the store's record repositories, use the shared kit for infrastructure, and keep the dependency checks and tests. Moving file access, queries and rules out of handlers later costs repeated refactors, as it did in Scribe and Orbit.
- Before a new command's first commit, trace it against [ARCHITECTURE.md](ARCHITECTURE.md) and run the template gates. The template evolves upstream: the integrated revision you generated from is the baseline, and its design decisions settle a layout in transition.
- Before changing anything under `crates/`, read the [development rules](docs/development.md): layers, the kit, lints, boundaries, commands and MCP tools, auditing, output, environment variables, errors, contracts, store writes and tests.
- Don't add a crate, or a dependency between crates, without updating [`ARCHITECTURE.md`](ARCHITECTURE.md) and `scripts/check-dependency-direction.sh` in the same change (STD-02 R6). Every crate and top-level module has its place in `docs/architecture/<crate>.md` and a first-line `//!` doc, and `scripts/check-architecture-map.sh` (in `make structure`) fails on a unit the map misses, a path it names that does not exist, or a unit without that doc (STD-02 R43).
- In the code's PR, also update affected docs, help, errors and docstrings. State every exception to what they claim; stale text blocks review. Edit `AGENTS.md` only when a rule, command or pointer in it changes; features get their own docs.
- Don't touch `CHANGELOG.md` during tasks; it is compiled at release time.
- Outside the constellation umbrella the standards are plain vendored files that `docs/standards/check.sh` only verifies.
- Never commit secrets: not in code, docs, records, commit messages or filenames.

## Branching

- `main` — releases only. `agent-main` — dev integration; every task PR targets it.

## Gates

- Complete the four [test evidence fields](.github/pull_request_template.md) in the PR body or, for direct commits, in the change record. CI checks the fields on ready PRs. Reviewers check the substance.
- Start at the public boundary. Extend an existing table for another input to the same invariant. Justify a unit test under STD-04 §R23. Keep sole security and incident guards under §R25. Compare test times on like runners and use no count ceiling.

- `make ci-fast` (no compile; the `ci-fast` prerequisite list in `Makefile` is the complete check list — `make help` only summarizes it), `make ci-lint` and `make goldens` must pass before a task moves to review.
- After an intended change to help or output, run `make goldens UPDATE=1` and review the diff as a contract change.
- Reduced Linux CI applies only to prose alone on paths accepted by the [Linux CI selector](.github/ci_docs.py): it keeps documentation and policy checks and skips native builds and MSRV. A prose-only `README.md` change can qualify while a prose-only `AGENTS.md` change retains the full Linux checks. Both sides of moves count. Unknown scope or lack of a green Linux push on the previous `agent-main` tip keeps full Linux checks. Dispatch `ci` if full Linux coverage is missing before release.
- The owner reserves scarce [macOS runners](.github/workflows/ci-macos.yml) for requests and releases (STD-04 v8 §R32). Add `mac-ci` to release PRs and optionally to Mac changes. Only manual dispatch or opening, reopening or pushing to a PR with that label runs the job. Label edits start nothing. Other runs report skipped, even on Linux fallback. [Before tagging](RELEASING.md), dispatch `ci macos` on the exact release commit and require native success. A skip never qualifies.
- Report commands and outcomes at handoff — passed, failed, not run — never "tested" (STD-04 R16).

<!-- canon:begin -->
<!-- Managed by canon sync; edits inside this block are overwritten. -->
## Standards from the constellation canon

This repository adopts these standards from the `constellation` canon, vendored read-only in `docs/standards/` (each a directory: `STD-nn.md` holds the rules, `why.md` and `checks.md` the reasons and gates):

- `STD-01@9` — [STD-01.md](docs/standards/STD-01-cli-surface/STD-01.md): CLI surface — command grammar, inputs and effects, output modes, errors, help, and golden-tested public surfaces
- `STD-02@21` — [STD-02.md](docs/standards/STD-02-architecture-and-errors/STD-02.md): Architecture and errors — layering, boundaries, typed errors, failure semantics, idiom and naming, logging, and test…
- `STD-03@3` — [STD-03.md](docs/standards/STD-03-concurrency-and-process-safety/STD-03.md): Concurrency and process safety — locks, channels, durable writes, state evolution, subprocess lifecycles, destructive…
- `STD-04@7` — [STD-04.md](docs/standards/STD-04-testing-and-verification/STD-04.md): Testing and verification — test design, hermetic tests, honest gates, docs as contracts, and evidence-based…
- `STD-05@4` — [STD-05.md](docs/standards/STD-05-security-boundaries/STD-05.md): Security boundaries — authority, filesystem containment, child environments, redaction, local network surfaces, supply…
- `STD-06@8` — [STD-06.md](docs/standards/STD-06-design-docs-and-feature-tracking/STD-06.md): Design docs and feature tracking — one folder per feature, a delivery stage separate from doc approval, a generated…
- `STD-09@9` — [STD-09.md](docs/standards/STD-09-project-docs/STD-09.md): Project docs — a shared structure for the README and common repository documentation
- `STD-11@7` — [STD-11.md](docs/standards/STD-11-agent-context/STD-11.md): Agent context — skills, instruction files, and any context an agent rereads
- `STD-12@13` — [STD-12.md](docs/standards/STD-12-source-style/STD-12.md): Language and source style — names, layout and idiom, as a common core with one subgroup per language
- `STD-16@3` — [STD-16.md](docs/standards/STD-16-release-engineering/STD-16.md): Release engineering

Follow them; they are normative. To deviate from a rule, record a decision in this repository's design docs citing `STD-nn@<version> §Rn` and list it under `[[adopt.deviation]]` in `canon.toml`; never edit `docs/standards/` (`sh docs/standards/check.sh` enforces this).
Reviewers check every change against the adopted standards and report violations as `STD-nn §Rn` with file:line evidence.
If a vendored standards file is wrong, attach a patch for the canon to the task and stop; never sync from a local canon clone.
Profile: [cli, rust, service, stateful]
Principles v1: [principles/principles.md](docs/standards/principles/principles.md)
<!-- canon:end -->
