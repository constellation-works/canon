---
type: guide
summary: Operator procedure for validating, tagging and publishing a canon release from a reviewed commit, and smoke-testing its installer.
created_date: 2026-12-08
updated_date: 2026-12-10
---

# Releasing canon

Publication is an operator action. Preparation does not create a tag or a
GitHub release. For each release, choose an unused version and confirm the
final reviewed commit on `agent-main` and its CI before tagging. Use the exact
commit identified in the release handoff.

canon is not published to crates.io: the workspace sets `publish = false` and
depends on the cw-kit satellites by git revision. A release is the tag, its
GitHub release and `install.sh`.

## Validate the candidate

1. Fetch `agent-main`, check out the exact reviewed commit, and check
   `git status --short` is empty and `git rev-parse HEAD` matches the approved
   SHA. Confirm hosted Linux and macOS CI for that SHA. A newer commit can
   replace a waiting macOS run; start one with Actions → `ci macos` →
   **Run workflow** on a branch or tag at that SHA.
2. Check that `Cargo.toml` (`[workspace.package] version`), the three canon
   entries in `Cargo.lock`, `plugin/plugin.json`,
   `plugin/.claude-plugin/plugin.json`, `plugin/.codex-plugin/plugin.json` and
   `.claude-plugin/marketplace.json` agree with the proposed version;
   `make plugin-check` verifies the manifests. Resolve any discrepancy before
   release.
3. Run `CI=true STANDARDS_STRICT=1 make ci` and
   `cargo build --locked --release --bin canon`. Check `target/release/canon
   --version`, `--help`, and `init` then `lint` of a new canon in an isolated
   `CANON_ROOT` and directory. Record any live check not run.
4. Compile the version's section of [CHANGELOG.md](CHANGELOG.md) from the work
   merged since the last release, with any `### Breaking` migrations, and
   review it and the compatibility disposition with Daniel. Land it on
   `agent-main` through a pull request before tagging, so the tag carries it.

## Publish after confirmation

From that same clean checkout, with the approved version and SHA:

```sh
git tag -a vX.Y.Z -m 'canon vX.Y.Z'
git push origin vX.Y.Z
```

The tag push runs the [release workflow](.github/workflows/release.yml). It
fails when the tag does not match the version `canon --version` prints (its second word; the commit follows in parentheses). Wait for all four native
builds and installer smoke tests: `aarch64-apple-darwin`,
`x86_64-apple-darwin`, `aarch64-unknown-linux-gnu` and
`x86_64-unknown-linux-gnu`. The workflow then creates a GitHub **draft**
release with `install.sh`, one `canon-<target>` binary and one matching
`.sha256` per target.

1. Confirm the tag resolves to the approved SHA, the draft lists all eight
   binary and checksum assets plus `install.sh`, and each SHA-256 matches its
   downloaded binary.
2. Review the draft and replace its generated notes with the version's section
   of [CHANGELOG.md](CHANGELOG.md).
3. Publish the draft.
4. Smoke-test the published release in a disposable directory: download
   `install.sh` from the release, run it with the tag and a disposable
   `CANON_INSTALL_DIR`, and confirm the installed binary reports the version:

   ```sh
   dir=$(mktemp -d)
   curl --fail --location --output "$dir/install.sh" \
       https://github.com/constellation-works/canon/releases/download/vX.Y.Z/install.sh
   CANON_INSTALL_DIR="$dir/bin" sh "$dir/install.sh" vX.Y.Z
   "$dir/bin/canon" --version
   ```

5. Advance `main`, which receives only releases, to the tagged commit.

Do not move an existing tag; resolve a collision with Daniel. A broken
release is fixed forward with a patch release, and its draft or published
release is marked as such in its notes.

## A dry run

Actions → `release binaries` → **Run workflow** (or a pull request that
touches the workflow, Cargo files, `rust-toolchain.toml`, `crates/`,
`install.sh` or `scripts/test-install.sh`) builds and smoke-tests the four
targets exactly as a tag does. It creates no draft, so it can run at any time
to check the machinery.

## Install

See [install](docs/reference/install.md): `sh install.sh vX.Y.Z` for a release
binary, `cargo install --git https://github.com/constellation-works/canon
--locked canon` from source.
