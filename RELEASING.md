---
type: guide
summary: Operator procedure for validating and tagging a canon release, which CI publishes, then promoting it to main and publishing the @orbit-tools/canon npm package.
reader: "An operator validating, tagging, and publishing a canon release"
question: "How do you validate a release candidate, tag it for publication, promote it to main, and publish and smoke-test npm?"
created_date: 2026-12-08
updated_date: 2027-01-01
---

# Releasing canon

Validate the exact reviewed commit on `agent-main` with CI and version checks, then push an annotated `vX.Y.Z` tag: the release workflow builds, verifies and publishes the GitHub release. Promote the tag to `main` afterwards, as a separate step. Canon adopts [STD-16](docs/standards/STD-16-release-engineering/STD-16.md).

Only the operator’s tag push publishes a GitHub release. Preparation, pull requests, manual workflow runs and merges to `main` leave it unpublished. Choose an unused version and use the exact commit from the release handoff.

Canon disables crates.io publication (`publish = false`). A release consists of the tag, its GitHub release (`install.sh`, four platform binaries, their checksum files, the release manifest and a signed checksum list), and the `@orbit-tools/canon` npm proxy package. The operator publishes npm separately.

## Validate the candidate

1. Fetch `agent-main`, check out the exact reviewed commit, and verify `git status --short` is empty and `git rev-parse HEAD` matches the approved SHA.
2. Put the `mac-ci` label on the release version pull request before its final push. A label edit alone starts no run. After integration and before tagging, dispatch [macOS CI](.github/workflows/ci-macos.yml) from Actions → `ci macos` → **Run workflow** on a branch or tag pointing at the exact approved commit. Branch pushes start no Mac job. Verify the run’s commit SHA and wait for `ci (macos-latest)` to succeed. A skipped job, a green workflow with no native result or a run on the pull request merge ref cannot qualify the release. Confirm [Linux CI](.github/workflows/ci.yml) also passed its full native and MSRV checks on that SHA. If either Linux result is missing, dispatch `ci` on the same revision and wait for both jobs to pass. Stop if any required result fails or the SHA differs.
3. Confirm every version-bearing file agrees with the proposed version (see the table below), resolving any discrepancy before release. Run `make plugin-validate` to validate `plugin/` with Claude Code; it needs the `claude` program locally, so it runs here before a release and is no CI requirement.
4. Run `CI=true STANDARDS_STRICT=1 make ci` and `cargo build --locked --release --bin canon`. Check `target/release/canon --version`, `--help`, and `init` then `lint` of a new canon in an isolated `CANON_ROOT` and directory. Record any live check not run.
5. Use the latest public stable [GitHub release](https://github.com/constellation-works/canon/releases/latest) as the compatibility baseline. A higher tag may belong to a build that never published. Fetch the tags, then run this Bash check. It prints the released tag only when the local tag object matches GitHub and resolves to a commit. Stop on any failure and reconcile the release and checkout before continuing.

   ```bash
   # Compatibility baseline
   (
     set -eu
     repo=repos/constellation-works/canon
     tag=$(gh api --hostname github.com "$repo/releases/latest" --jq \
       'select(.draft == false and .prerelease == false and .published_at != null) | .tag_name')
     [[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
     remote=$(gh api --hostname github.com "$repo/git/ref/tags/$tag" --jq .object.sha)
     local_tag=$(git rev-parse --verify "refs/tags/$tag")
     [[ $local_tag == "$remote" ]] || { echo "Tag mismatch for $tag" >&2; exit 1; }
     git rev-parse --verify "refs/tags/$tag^{commit}" >/dev/null
     echo "$tag"
   )
   ```

   Compare the public surface with that tag before fixing the release commit in step 7. For every command name, flag, accepted value, and config key the last released tag accepted, record whether the candidate preserves its meaning, changes its meaning, or removes or renames it. A spelling that remains accepted can still be a breaking change when its behavior or interpretation changes. Also list every JSON field and MCP tool the candidate no longer emits or accepts, and disposition each as a breaking removal rather than a silent cleanup. Record the old and candidate behavior, the compatibility disposition, and the release-note entry for every changed or gone item.

   The checked-in goldens are the fastest evidence for names and accepted values: diff `crates/canon/tests/goldens/help/` (commands and flags), `crates/canon/tests/goldens/output/` (JSON fields), and `crates/canon/tests/goldens/mcp/` (MCP tools) between that tag and the candidate. Diff config-key parsing and documentation too, since not every key appears in a golden. For any retained input whose meaning may have changed, inspect the old and candidate argument definitions, validation, handler behavior, and config interpretation; the goldens alone do not show semantic changes.

   Check each changed, removed, or renamed command name, flag, accepted value, or config key against [STD-01](docs/standards/STD-01-cli-surface/STD-01.md) R35. A removed or renamed flag or config key MUST stay accepted for at least one release, either as an alias of its replacement or as an ignored no-op. Check both compatibility paths: using an alias and using an ignored no-op must each print a warning to stderr on every use; the warning names the old input and, when there is one, its replacement. Record a changed meaning as breaking even when its spelling stays the same. Resolve any removal R35 does not allow — restore acceptance for this release — before fixing the release commit.

   Worked review: in 0.1.0, `canon status --report` wrote report pages. In 0.2.0, the same flag remained accepted but became an ignored no-op; users build pages from `canon status --json`. Record this as a breaking behavior change with an unchanged flag name, the old and new behavior, `--json` as the migration path, the 0.2.0 ignored-no-op grace, and the next release's rejection of `--report`. The 0.2.0 `### Breaking` entry is the release-note record. This retained flag would be missed by a check that lists only names gone from the candidate.
6. Before the version bump lands in the next step, retire any pre-manifest install notice: remove or rewrite every "No published release carries `canon-release.txt` yet" notice in [docs/reference/install.md](docs/reference/install.md) and [npm/README.md](npm/README.md), so neither file sends readers of the new release to the v0.2.0 instructions. Keep the guidance for v0.2.0 and older (the older-release paragraphs in both files). `make release-version-check` fails while such a notice remains for a version above 0.2.0. This must happen before the bump and the npm publish that carry the new release, because the npm package ships `npm/README.md` and npm versions are immutable.
7. Compile the version's section of [CHANGELOG.md](CHANGELOG.md) (`## X.Y.Z - <date>`) from work merged since the last release, with any `### Breaking` migrations, and review it and the compatibility disposition with Daniel. It is the release notes. In that same change, open a fresh empty `## Unreleased` section above the new release. Land it with the version bump in a preparation pull request into `agent-main`. Use the merged commit as the candidate and verify the required checks above on that exact commit.
8. Before tagging, the release owner must verify security review coverage through the exact candidate SHA ([STD-16 §R11](docs/standards/STD-16-release-engineering/STD-16.md)). Starting from the last ancestor with verified coverage, account for every change through the candidate, including manual merges and hotfixes. If no verified ancestor exists, review the full candidate. Record the verdict and supporting evidence for that SHA. Missing evidence, gaps in coverage or unresolved release blockers prevent clearance. If the candidate SHA changes, review any uncovered changes and obtain a new verdict before tagging.

### Version files to check

| File(s) | What must match | Automated check |
| --- | --- | --- |
| `Cargo.toml` | `[workspace.package] version` | Source of truth |
| `Cargo.lock` | Entries for `canon`, `canon-core`, and `canon-store` | `make release-version-check`, `--locked` builds |
| `npm/package.json` | `version` (names the GitHub Release tag `v<version>` it downloads) | `make release-version-check`, `npm test --prefix npm` |
| `plugin/plugin.json`, `plugin/.claude-plugin/plugin.json`, `plugin/.codex-plugin/plugin.json`, `.claude-plugin/marketplace.json` | Manifest and marketplace `version` | `make release-version-check`, `make plugin-check`, `make plugin-validate` |
| `plugin/.orbit-plugin/plugin.yaml` | `metadata.version` | `make release-version-check`, `make orbit-plugin-check` |
| `README.md` | Version badge | `make docs-check` |
| `skills/canon/SKILL.md`, `plugin/skills/canon/SKILL.md`, `plugin/README.md`, `wiki/Home.md` | The install pins: one version, and except in `wiki/Home.md` one commit. They name the proposed version or the release before it, so they do not change here but in [Move the install pins](#move-the-install-pins) | `make release-version-check` |
| `plugin/.orbit-plugin/lib/canon_orbit/canon_cli.py`, `plugin/.orbit-plugin/README.md`, `plugin/README.md` | The Orbit adapter's own pin, `CANON_COMMIT`: one commit in all three | `make release-version-check`, `make orbit-plugin-check` |
| `docs/reference/install.md`, `npm/README.md` | No "No published release carries `canon-release.txt` yet" notice above version 0.2.0 | `make release-version-check` |
| `crates/canon/tests/goldens/version/with-commit.txt`, `without-commit.txt` | The printed version | `make goldens` (the first only; the second is checked when built without a commit) |
| `release-signing.pub`, `install.sh`, `npm/scripts/install-binary.js` | Both installers' embedded release signing public keys match the committed public key | `make release-key-check` |

## Publish after confirmation

From that same clean checkout, with the approved version and SHA:

```sh
git tag -a vX.Y.Z -m 'canon vX.Y.Z'
git push origin vX.Y.Z
```

The tag push triggers the [release workflow](.github/workflows/release.yml). It fails if the tag does not match `v` plus the second word of `canon --version` (the commit follows in parentheses). Wait for all four native builds and installer smoke tests: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-gnu`.

After all four builds pass, the workflow runs [`scripts/release-publish.sh`](scripts/release-publish.sh). It stops before signing if a required asset is missing, a binary disagrees with its `.sha256` file, `CHANGELOG.md` lacks a section for the version or the signing secret is missing.

The publisher writes `canon-release.txt` and signs the checksum list that covers it. It verifies the signature with the committed [release key](#release-signing-key) and checks both files against the staged assets. It publishes the assets below in one public release with the changelog section as its notes. There is no draft to publish by hand.

A retry never replaces a release. It finishes without writing when the public release's asset digests equal the rebuilt ones. It fails if the assets differ or a draft exists for the tag.

1. Confirm the tag resolves to the approved SHA and the release lists all eight binary and checksum assets, `canon-release.txt`, `canon-checksums.txt`, `canon-checksums.txt.sig` and `install.sh`.
2. Smoke-test the published release from this checkout, whose committed `release-signing.pub` verifies the installer before it runs. The commands install into a disposable directory and stop at the first failure; confirm the last line prints the expected version (they need `curl`, `openssl`, `awk`, `cmp` and either `sha256sum` or `shasum`).

   ```sh
   (
     set -eu
     version=vX.Y.Z
     key=$PWD/release-signing.pub
     dir=$(mktemp -d)
     cd "$dir"
     release=https://github.com/constellation-works/canon/releases/download/$version
     for asset in install.sh canon-release.txt canon-checksums.txt canon-checksums.txt.sig; do
       curl --fail --show-error --location --proto '=https' --proto-redir '=https' \
         --output "$asset" "$release/$asset"
     done
     openssl dgst -sha256 -verify "$key" -signature canon-checksums.txt.sig canon-checksums.txt
     test "$(openssl dgst -sha256 -r canon-release.txt | cut -d ' ' -f 1)  canon-release.txt" = \
       "$(grep ' canon-release\.txt$' canon-checksums.txt)" ||
       { echo 'Release identity digest mismatch' >&2; exit 1; }
     LC_ALL=C awk -v tag="$version" '
       BEGIN { print "canon-release-v1 canon " tag }
       {
         if (NF != 2 || length($1) != 64 || $1 ~ /[^0-9a-f]/ || $2 <= prev) exit 1
         prev = $2
         print $1 "  " $2 > "expected-list"
         if ($2 == "canon-release.txt") next
         if ($2 == "install.sh") target = "portable"
         else {
           if ($2 !~ /^canon-(aarch64|x86_64)-(apple-darwin|unknown-linux-gnu)([.]sha256)?$/) exit 1
           target = $2
           sub(/^canon-/, "", target)
           sub(/[.]sha256$/, "", target)
         }
         print $2, target, $1
       }
       END { if (NR != 10) exit 1 }
     ' canon-checksums.txt > expected-release
     cmp expected-list canon-checksums.txt
     cmp expected-release canon-release.txt
     test "$(openssl dgst -sha256 -r install.sh | cut -d ' ' -f 1)  install.sh" = \
       "$(grep ' install\.sh$' canon-checksums.txt)" ||
       { echo 'install.sh does not match the signed checksum list' >&2; exit 1; }
     CANON_INSTALL_DIR="$dir/bin" sh install.sh "$version"
     "$dir/bin/canon" --version
   )
   ```

3. Promote the tag to `main` (below).

## Release signing key

The publisher writes `canon-release.txt` in UTF-8 with LF after each line. Its first line is `canon-release-v1 canon vX.Y.Z` with the exact release tag. Nine rows follow in byte order by filename. Each row gives the bare filename, target and lowercase SHA-256 hex digest separated by single spaces. Each binary and its `.sha256` file use the same target. The target for `install.sh` is `portable`.

The signed list covers these nine assets and the manifest itself, sorted by bare filename with two spaces after each digest. Installers verify the signature, then the manifest digest, then compare both files against the requested identity and complete expected asset set before downloading a binary. Missing, duplicate, malformed or inconsistent entries stop installation. The smoke commands above apply the same checks before executing `install.sh`.

Leave published assets unchanged. Releases through `v0.2.0` lack the manifest and the new installers refuse them. For an older version, build from a trusted checkout of its tag. Older installers still recognize the existing filenames and keep their original checks without authenticating the tag.

Each new release carries `canon-checksums.txt` in [`sha256sum` format](https://www.gnu.org/software/coreutils/manual/html_node/sha256sum-invocation.html) and `canon-checksums.txt.sig`, a detached RSA PKCS#1 v1.5 signature over the list's SHA-256. The publisher signs and verifies the list with these commands.

```sh
openssl dgst -sha256 -sign "$key" -out canon-checksums.txt.sig canon-checksums.txt
openssl dgst -sha256 -verify release-signing.pub -signature canon-checksums.txt.sig canon-checksums.txt
```

- **Public key.** [`release-signing.pub`](release-signing.pub) (key id `canon-release-key-1`; RSA 3072-bit, DER SHA-256 `82b413a94819422839126be7d14ab338c583e6d695c53b45503b4b93ca1fc16c`). Both installers, `install.sh` and `npm/scripts/install-binary.js`, embed these bytes; `make release-key-check` fails when either copy differs from the committed key. The constellation CLI compiles the key into itself to install canon.
- **Private key.** Actions secret `CANON_RELEASE_SIGNING_KEY_PEM` of `constellation-works/canon`, a PEM private key whose public half is `release-signing.pub`. It is canon's own key, not shared with another tool. The publish job passes it only to `scripts/release-publish.sh`, which refuses to publish when it is missing or its signature does not verify against the committed key.
- **Verification.** Both installers require a valid signature, a matching release identity and a unique signed digest matching the downloaded binary. Neither reads the per-binary `.sha256` files.
- **Shell installer.** `install.sh` requires `openssl`. For tests, `CANON_RELEASE_PUBLIC_KEY_FILE` replaces the key only with `CANON_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1`.
- **npm installer.** `npm/scripts/install-binary.js` uses Node's `crypto` and its own embedded copy of the key. It needs no `openssl`.

### Set up the key (one-time, operator)

Generating the key pair and storing the secret is the operator's act; no task or agent does it, and none needs the private key:

1. Generate the pair offline: `openssl genrsa -out canon-release-key.pem 3072`, then `openssl rsa -in canon-release-key.pem -pubout -out release-signing.pub`.
2. Store the private key as the Actions secret: `gh secret set CANON_RELEASE_SIGNING_KEY_PEM --repo constellation-works/canon < canon-release-key.pem`. Keep an offline backup in custody independent of GitHub, then remove the working copy.
3. Commit `release-signing.pub` and the same block in `install.sh` and in `npm/scripts/install-binary.js`; run `make release-key-check`.

### Rotate or revoke the key

Each release's `install.sh` embeds the key that signed that release, so published releases keep installing after a rotation. The npm package of a version embeds the key of the release it was published from; publish it only after the GitHub Release is public, with the key that signed that release. Rotation changes who is trusted, so it is the operator's decision:

1. Generate the successor pair offline, with custody independent of the old private key.
2. Replace `release-signing.pub` and the embedded blocks in `install.sh` and `npm/scripts/install-binary.js` together, name the new key `canon-release-key-N+1` here, and update `CANON_RELEASE_SIGNING_KEY_PEM`. Run `make release-key-check` and `make release-test`.
3. Cut a release; it is the first signed by the successor. Tell the constellation CLI's owner to compile in the new key before that release, or it cannot install it.
4. After a compromise, publish a patch signed by the new key, and delete or mark the exposed releases as broken in their notes.

## Promote to main

`main` receives only releases. Open a pull request from the exact tagged commit and merge it with a merge commit. Never push to `main` directly or promote the `agent-main` tip.

Keep `main` protected so changes require a pull request. Under **Settings → General → Pull Requests**, enable **Allow merge commits** (`allow_merge_commit`). [`scripts/release-promote.sh gate`](scripts/release-promote.sh) reads the fetched refs and uses `gh` to confirm this setting on `constellation-works/canon`. The lookup has a 10-second deadline, followed by a 0.5-second termination grace period and process cleanup. If the setting is disabled, the read fails, or it times out, stop and check the setting and your GitHub access before retrying. The gate needs Python 3 and changes neither settings nor refs.

Both `gate` and `verify` read the refs as last fetched, so fetch first (`git fetch origin --tags` before `gate`, `git fetch origin` before `verify`). If either refuses because `origin` has no `main` branch, fetch again and retry: the branch may simply be unfetched. If the remote still has no `main`, the operator must establish it before the first promotion. Create `main` at the first parent of the tagged commit (`git rev-parse 'vX.Y.Z^{commit}^1'`), not at the tag itself, and protect it (pull requests only, with merge commits allowed). Fetch the new branch before running the gate. The tag then has a commit to merge, and its tree is the merge result. No task or agent creates or protects the branch; that setup stays with the operator.

The first release candidate must have a parent commit. If a proposed first candidate is a root commit, add a preparation commit on `agent-main` and validate and tag that new commit. If a root commit has already been released, do not run its promotion gate, open its promotion pull request, or run its promotion verification. Instead cut a new release from a validated descendant and promote that release; do not move the published tag. This exception to STD-16 §R8 and §R10 is recorded in [the decision](docs/design/0-canon/4_decisions.md#a-published-root-release-cannot-be-promoted).

```sh
git fetch origin --tags &&
scripts/release-promote.sh gate vX.Y.Z &&
git push origin "vX.Y.Z^{commit}:refs/heads/promote/vX.Y.Z" &&
gh pr create --repo constellation-works/canon --base main --head promote/vX.Y.Z \
    --title "Promote vX.Y.Z to main" --body-file - <<'EOF'
Promotes the tagged commit vX.Y.Z.

Cases: Unchanged; this PR promotes the already tested tagged tree.
Coverage: The promotion gate verifies the tag and resulting tree; release validation covers the tagged commit.
Cost: The tagged tree adds no tests; promotion runs the normal PR checks.
Validation: Candidate CI and release checks, published release smoke test, and promotion gate passed as described in the release procedure.
EOF
```

Include links or details of the actual results in the body and correct it if any check was skipped. The gate also requires the tag to be on `origin/agent-main` and a clean merge of `origin/main` into it that yields exactly the tagged tree. If `main` holds a hotfix the release lacks, reconcile it on `agent-main` and cut a new release. Do not force the merge.

Merge the pull request with **Create a merge commit**, never squash or rebase, then check the result.

```sh
git fetch origin
scripts/release-promote.sh verify vX.Y.Z
```

`verify` reads only local refs. It refuses unless `origin/main` is a merge commit whose second parent is the tagged commit and whose tree is the tagged tree. `make release-test` exercises publication and promotion offline with a fake `gh`.

## Publish to npm

`@orbit-tools/canon` ([npm/](npm/README.md)) is a proxy and carries no binary. Its postinstall downloads `canon-checksums.txt` and `canon-checksums.txt.sig` from the GitHub Release whose tag is `v` plus the package version, verifies the signature with the key embedded in the package, checks `canon-release.txt` against the signed list and requested tag, then downloads `canon-<target>` and installs it only when its digest matches the signed list.

Only the operator publishes npm. No workflow publishes it, and an agent never runs `npm publish`.

You need publish rights on the `@orbit-tools` npm scope and its one-time password. The manifest sets `publishConfig.access` to `public`. npm versions are immutable.

Do these steps in order after the GitHub Release is public:

1. Work from a clean checkout of the tagged commit and confirm version alignment:

   ```sh
   git status --short
   python3 -I scripts/check-release-version.py
   ```

2. Confirm the GitHub Release for `vX.Y.Z` is public and holds all eight binary and checksum assets, `canon-release.txt`, `canon-checksums.txt`, `canon-checksums.txt.sig`, and `install.sh`. **npm must never be ahead of its release.**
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

5. Confirm the exact version on the public npm registry. Publication can take a few minutes to appear. Replace `X.Y.Z` with the version just published and run this Bash check with curl and jq. It allows ten lookups of up to ten seconds each, with 30 seconds between attempts.

   ```bash
   # Public npm version
   (
     set -uo pipefail
     version=X.Y.Z
     for attempt in {1..10}; do
       if curl --disable --proto '=https' --proto-redir '=https' --fail --silent --show-error --max-time 10 \
           "https://registry.npmjs.org/@orbit-tools%2fcanon/$version" |
           jq -e --arg v "$version" '.name == "@orbit-tools/canon" and .version == $v' >/dev/null; then
         echo "Confirmed @orbit-tools/canon@$version on the public registry"
         exit 0
       fi
       if (( attempt < 10 )); then sleep 30; fi
     done
     echo "@orbit-tools/canon@$version not confirmed. Check the publish before smoke testing." >&2
     exit 1
   )
   ```

   Proceed to step 6 and report publication only on success. On failure, stop and investigate the publish.

6. Smoke-test the published package on all four runners with Actions -> `smoke npm install` -> **Run workflow** (or `gh workflow run smoke-npm-install.yml --repo constellation-works/canon --ref agent-main -f version=X.Y.Z`). All four jobs (`macos-15`, `macos-15-intel`, `ubuntu-22.04-arm`, `ubuntu-22.04`) must pass. If a published version is broken, fix forward with a patch release and `npm deprecate` the broken version.

### Tag collisions and broken releases

Do not move an existing tag; resolve a tag collision with Daniel. Fix a broken release forward with a patch release, and mark the broken release as such in its notes. A draft left by an older workflow blocks the publish job for its tag; delete it by hand before re-running.

## Move the install pins

The skill, the plugin README and the wiki tell a user without `canon` which version to install, and the first two also which source commit. A release cannot name itself: its commit ID is not known before the commit, and npm has the version only after step 4 of [Publish to npm](#publish-to-npm). So the files inside a release name the one before it, and the pins move afterwards.

Do this once the GitHub release is public and step 6 there has passed, in one pull request into `agent-main`:

1. Set the new version, and the commit that `git rev-parse 'vX.Y.Z^{commit}'` prints, in `skills/canon/SKILL.md` and `plugin/README.md`. Set the version in `wiki/Home.md`, its links included. Run `make plugin-sync` for the copy in `plugin/skills/canon/SKILL.md`.
2. Read the sentences around the pins again. Those about signed checksums and the installer guide were written for v0.2.0. Later releases also carry `canon-release.txt`, which the installers check.
3. Look at the Orbit adapter's pin, `CANON_COMMIT` in `plugin/.orbit-plugin/lib/canon_orbit/canon_cli.py`. It names a commit that is no release, because v0.2.0 lacks a flag the adapter passes. In the first release that has every flag the adapter passes, set it to that release's commit there and in both plugin READMEs, and rewrite the sentences that say no release matches.
4. Fetch the tags and run `make release-version-check`. It must print no note: a note says that the pins still name the release before, or that the tag is not in the checkout and the commit was not compared.

If this step is forgotten, the next version bump fails `make release-version-check`.

A change that adds, removes or reorders an install command or a link to this repository's releases or files in those files also changes `INSTALL_ROUTES` in `scripts/check-release-version.py`.

The pins never move to a version that was tagged but not published, or that was published broken. If such a version has a section in `CHANGELOG.md`, the change that prepares the patch makes this the first line of that section, under its unchanged heading:

```md
**Do not install this version:** <the reason, and the version to use>
```

The check passes over a section that starts so and expects the release before it. If the pins had already moved to that version, set them back in the same change.

## A dry run

Open a pull request touching `.github/workflows/release.yml`, `Cargo.toml`, `install.sh`, `scripts/test-install.sh`, `scripts/fixture-release.sh`, `scripts/release-publish.sh`, or `release-signing.pub` for an automatic dry run. For any other change, start Actions -> `release binaries` -> **Run workflow** to request one by hand. Either way it builds and runs installer smoke tests on all four targets, as a tag does. Those tests sign fixture checksums with a throwaway key; the dry run does not use the release signing key or publish a release.

## Install

See the [install reference](docs/reference/install.md): `npm install -g @orbit-tools/canon` for the npm proxy, the verified `install.sh` for a release binary, or `cargo install --git https://github.com/constellation-works/canon --locked canon` from source.
