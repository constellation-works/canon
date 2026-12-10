---
type: guide
summary: Operator procedure for validating, tagging and publishing a canon release from a reviewed commit, and smoke-testing its installer.
reader: "An operator validating, tagging, and publishing a canon release"
question: "How do you validate a release candidate, publish a GitHub release, and smoke-test its installer?"
created_date: 2026-12-08
updated_date: 2026-12-10
---

# Releasing canon

Validate the exact reviewed commit on `agent-main` with CI and version checks, push an annotated `vX.Y.Z` tag so the release workflow builds and drafts the GitHub release, then publish and smoke-test the installer.

Publication is an operator action; preparation creates no tag or GitHub release. Choose an unused version and use the exact commit from the release handoff. Canon is not published to crates.io (`publish = false`, depending on the `cw-kit` satellites by git revision): a release is the tag, its GitHub release, and `install.sh`.

## Validate the candidate

1. Fetch `agent-main`, check out the exact reviewed commit, and verify `git status --short` is empty and `git rev-parse HEAD` matches the approved SHA.
2. Confirm hosted [Linux CI](.github/workflows/ci.yml) and [macOS CI](.github/workflows/ci-macos.yml) passed for that SHA. If a newer commit replaced a waiting macOS run, start one with Actions -> `ci macos` -> **Run workflow** on a branch or tag at that SHA.
3. Confirm every version-bearing file agrees with the proposed version (see the table below), resolving any discrepancy before release.
4. Run `CI=true STANDARDS_STRICT=1 make ci` and `cargo build --locked --release --bin canon`. Check `target/release/canon --version`, `--help`, and `init` then `lint` of a new canon in an isolated `CANON_ROOT` and directory. Record any live check not run.
5. Compile the version's section of [CHANGELOG.md](CHANGELOG.md) from work merged since the last release, with any `### Breaking` migrations, and review it and the compatibility disposition with Daniel. Land it on `agent-main` via pull request before tagging so the tag carries it.

### Version files to check

| File(s) | What must match | Automated check |
| --- | --- | --- |
| `Cargo.toml` | `[workspace.package] version` | Source of truth |
| `Cargo.lock` | Entries for `canon`, `canon-core`, and `canon-store` | `--locked` builds |
| `plugin/plugin.json`, `plugin/.claude-plugin/plugin.json`, `plugin/.codex-plugin/plugin.json`, `.claude-plugin/marketplace.json` | Manifest and marketplace `version` | `make plugin-check` |
| `orbit-plugin/.orbit-plugin/plugin.yaml` | `metadata.version` | `make orbit-plugin-check` |
| `README.md` | Version badge | `make docs-check` |

## Publish after confirmation

From that same clean checkout, with the approved version and SHA:

```sh
git tag -a vX.Y.Z -m 'canon vX.Y.Z'
git push origin vX.Y.Z
```

The tag push triggers the [release workflow](.github/workflows/release.yml). It fails if the tag does not match `v` plus the second word of `canon --version` (the commit follows in parentheses). Wait for all four native builds and installer smoke tests: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-gnu`.

The workflow creates a GitHub **draft** release containing `install.sh`, one `canon-<target>` binary, and one matching `.sha256` per target.

1. Confirm the tag resolves to the approved SHA, the draft lists all eight binary and checksum assets plus `install.sh`, and each SHA-256 matches its downloaded binary.
2. Review the draft and replace its generated notes with the version's section of [CHANGELOG.md](CHANGELOG.md).
3. Publish the draft.
4. Smoke-test the published release in a disposable directory with `CANON_INSTALL_DIR` and confirm the installed binary prints the expected version:

   ```sh
   dir=$(mktemp -d)
   curl --fail --location --output "$dir/install.sh" \
       https://github.com/constellation-works/canon/releases/download/vX.Y.Z/install.sh
   CANON_INSTALL_DIR="$dir/bin" sh "$dir/install.sh" vX.Y.Z
   "$dir/bin/canon" --version
   ```

5. Advance `main`, which receives only releases, to the tagged commit.

### Tag collisions and broken releases

Do not move an existing tag; resolve a tag collision with Daniel. Fix a broken release forward with a patch release, and mark the broken draft or published release as such in its notes.

## A dry run

Start Actions -> `release binaries` -> **Run workflow** — or open a pull request touching `.github/workflows/release.yml`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/**`, `install.sh`, or `scripts/test-install.sh`. It builds and smoke-tests all four targets exactly as a tag does, without creating a draft release.

## Install

See the [install reference](docs/reference/install.md): `sh install.sh vX.Y.Z` for a release binary, or `cargo install --git https://github.com/constellation-works/canon --locked canon` from source.
