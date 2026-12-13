---
type: guide
summary: Operator procedure for validating and tagging a canon release, which CI publishes, then promoting it to main and publishing the @orbit-tools/canon npm package.
reader: "An operator validating, tagging, and publishing a canon release"
question: "How do you validate a release candidate, tag it for publication, promote it to main, and publish and smoke-test npm?"
created_date: 2026-12-08
updated_date: 2026-12-13
---

# Releasing canon

Validate the exact reviewed commit on `agent-main` with CI and version checks, then push an annotated `vX.Y.Z` tag: the release workflow builds, verifies and publishes the GitHub release. Promote the tag to `main` afterwards, as a separate step. Canon follows [STD-16](docs/standards/STD-16-release-engineering/STD-16.md).

Pushing the tag is the operator action that publishes; preparation, pull requests, manual workflow runs and merges to `main` create no GitHub release, and nothing publishes npm. Choose an unused version and use the exact commit from the release handoff. Canon is not published to crates.io (`publish = false`, depending on the `cw-kit` satellites by git revision): a release is the tag, its GitHub release (`install.sh` and four platform binaries), and the `@orbit-tools/canon` npm proxy package.

## Validate the candidate

1. Fetch `agent-main`, check out the exact reviewed commit, and verify `git status --short` is empty and `git rev-parse HEAD` matches the approved SHA.
2. Confirm hosted [Linux CI](.github/workflows/ci.yml) and [macOS CI](.github/workflows/ci-macos.yml) passed for that SHA. If a newer commit replaced a waiting macOS run, start one with Actions -> `ci macos` -> **Run workflow** on a branch or tag at that SHA.
3. Confirm every version-bearing file agrees with the proposed version (see the table below), resolving any discrepancy before release.
4. Run `CI=true STANDARDS_STRICT=1 make ci` and `cargo build --locked --release --bin canon`. Check `target/release/canon --version`, `--help`, and `init` then `lint` of a new canon in an isolated `CANON_ROOT` and directory. Record any live check not run.
5. Compile the version's section of [CHANGELOG.md](CHANGELOG.md) (`## X.Y.Z - <date>`) from work merged since the last release, with any `### Breaking` migrations, and review it and the compatibility disposition with Daniel. It is the release notes. Land it, with the version bump, in a preparation pull request into `agent-main`, and tag only its merged commit once the required checks above passed on that commit.

### Version files to check

| File(s) | What must match | Automated check |
| --- | --- | --- |
| `Cargo.toml` | `[workspace.package] version` | Source of truth |
| `Cargo.lock` | Entries for `canon`, `canon-core`, and `canon-store` | `make release-version-check`, `--locked` builds |
| `npm/package.json` | `version` (names the GitHub Release tag `v<version>` it downloads) | `make release-version-check`, `npm test --prefix npm` |
| `plugin/plugin.json`, `plugin/.claude-plugin/plugin.json`, `plugin/.codex-plugin/plugin.json`, `.claude-plugin/marketplace.json` | Manifest and marketplace `version` | `make release-version-check`, `make plugin-check` |
| `plugin/.orbit-plugin/plugin.yaml` | `metadata.version` | `make release-version-check`, `make orbit-plugin-check` |
| `README.md` | Version badge | `make docs-check` |

## Publish after confirmation

From that same clean checkout, with the approved version and SHA:

```sh
git tag -a vX.Y.Z -m 'canon vX.Y.Z'
git push origin vX.Y.Z
```

The tag push triggers the [release workflow](.github/workflows/release.yml). It fails if the tag does not match `v` plus the second word of `canon --version` (the commit follows in parentheses). Wait for all four native builds and installer smoke tests: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-gnu`.

When every build passed, the workflow's publish job runs [`scripts/release-publish.sh`](scripts/release-publish.sh). It refuses, writing nothing, if an asset is missing, a binary does not match its `.sha256`, or `CHANGELOG.md` has no section for the version. Otherwise it publishes `install.sh`, the four `canon-<target>` binaries and their `.sha256` files, with that section as the notes, in one public release; there is no draft to publish by hand. A re-run never replaces a release: it finishes without writing when the public release's asset digests equal the rebuilt ones, and fails otherwise or when a draft exists for the tag.

1. Confirm the tag resolves to the approved SHA and the release lists all eight binary and checksum assets plus `install.sh`.
2. Smoke-test the published release in a disposable directory with `CANON_INSTALL_DIR` and confirm the installed binary prints the expected version:

   ```sh
   dir=$(mktemp -d)
   curl --fail --location --output "$dir/install.sh" \
       https://github.com/constellation-works/canon/releases/download/vX.Y.Z/install.sh
   CANON_INSTALL_DIR="$dir/bin" sh "$dir/install.sh" vX.Y.Z
   "$dir/bin/canon" --version
   ```

3. Promote the tag to `main` (below).

## Promote to main

`main` receives only releases, through a pull request from the exact tagged commit merged with a merge commit; never push `main` and never promote the `agent-main` tip. [`scripts/release-promote.sh`](scripts/release-promote.sh) reads the fetched refs and writes nothing:

```sh
git fetch origin --tags
scripts/release-promote.sh gate vX.Y.Z
git push origin "vX.Y.Z^{commit}:refs/heads/promote/vX.Y.Z"
gh pr create --repo constellation-works/canon --base main --head promote/vX.Y.Z \
    --title "Promote vX.Y.Z to main" --body "Promotes the tagged commit vX.Y.Z."
```

The gate refuses unless the tag is on `origin/agent-main` and merging `origin/main` into it is clean and yields exactly the tagged tree. A refusal means `main` holds something the release lacks, such as an unreconciled hotfix: reconcile it on `agent-main` and cut a new release; do not force anything. Merge the pull request with **Create a merge commit**, never squash or rebase, then check the result:

```sh
git fetch origin
scripts/release-promote.sh verify vX.Y.Z
```

`verify` refuses unless `origin/main` is a merge commit whose second parent is the tagged commit and whose tree is the tagged tree. `make release-test` runs both scripts and the publish script offline.

**`main` does not exist yet.** Canon's repository has no `main` branch, so the gate stops at the first promotion. Before it, an operator creates `main` at the first release's tagged commit and protects it (pull requests only, merge commits allowed); no task or agent creates it.

## Publish to npm

`@orbit-tools/canon` ([npm/](npm/README.md)) is a proxy and carries no binary. Its postinstall downloads `canon-<target>` and `canon-<target>.sha256` from the GitHub Release whose tag is `v` plus the package version, and installs the binary only when the digest matches. Publication is an operator action; no workflow publishes, and an agent never runs `npm publish`.

You need publish rights on the `@orbit-tools` npm scope and its one-time password. The manifest sets `publishConfig.access` to `public`. npm versions are immutable.

Do these steps in order after the GitHub Release is public:

1. Work from a clean checkout of the tagged commit and confirm version alignment:

   ```sh
   git status --short
   python3 -I scripts/check-release-version.py
   ```

2. Confirm the GitHub Release for `vX.Y.Z` is public and holds all eight binary and checksum assets. **npm must never be ahead of its release.**
3. Run the local npm tests, offline smoke checks, and dry run (none publishes):

   ```sh
   npm test --prefix npm
   scripts/smoke-npm-install.sh --local-package-check
   cargo build --locked --release --bin canon
   scripts/smoke-npm-install.sh --local-binary-check target/release/canon
   (cd npm && npm publish --dry-run)
   ```

   The dry run must list five files: `LICENSE`, `README.md`, `bin/canon.js`, `package.json`, and `scripts/install-binary.js`.

4. Publish from `npm/` as an authorized publisher (supplying your OTP if prompted):

   ```sh
   (cd npm && npm publish)
   ```

5. Smoke-test the published package on all four runners with Actions -> `smoke npm install` -> **Run workflow** (or `gh workflow run smoke-npm-install.yml --repo constellation-works/canon --ref agent-main -f version=X.Y.Z`). All four jobs (`macos-15`, `macos-15-intel`, `ubuntu-22.04-arm`, `ubuntu-22.04`) must pass. If a published version is broken, fix forward with a patch release and `npm deprecate` the broken version.

### Tag collisions and broken releases

Do not move an existing tag; resolve a tag collision with Daniel. Fix a broken release forward with a patch release, and mark the broken release as such in its notes. A draft left by an older workflow blocks the publish job for its tag; delete it by hand before re-running.

## A dry run

Start Actions -> `release binaries` -> **Run workflow** — or open a pull request touching `.github/workflows/release.yml`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/**`, `install.sh`, `scripts/test-install.sh`, or `scripts/release-publish.sh`. It builds and smoke-tests all four targets exactly as a tag does, and publishes nothing.

## Install

See the [install reference](docs/reference/install.md): `npm install -g @orbit-tools/canon` for the npm proxy, `sh install.sh vX.Y.Z` for a release binary, or `cargo install --git https://github.com/constellation-works/canon --locked canon` from source.
