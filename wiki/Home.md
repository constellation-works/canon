# Canon user guide

Canon keeps engineering rules in a Git repository called a **canon**. Each project chooses which standards to follow and commits a pinned copy. When a rule changes upstream, your project keeps its current version until you review and sync the update.

This guide follows [Canon v0.2.0](https://github.com/constellation-works/canon/releases/tag/v0.2.0).

[Install](#install) · [Try it](#try-it) · [Adopt a standard](#adopt-a-standard) · [Daily commands](#daily-commands) · [Troubleshooting](#troubleshooting)

## Install

Use Git and Node.js 18 or newer on macOS or Linux with glibc, on arm64 or x86_64. To install the version in this guide, run

```sh
npm install -g @orbit-tools/canon@0.2.0
canon --version
canon --help
```

Look for `canon 0.2.0` in the version output. If npm skips the install script, the first invocation can download the binary. For the signed installer or a source build, see [installation options](https://github.com/constellation-works/canon/blob/v0.2.0/docs/reference/install.md).

## Try it

If your team already has a canon, skip to [Adopt a standard](#adopt-a-standard). Otherwise, start in a scratch directory.

```sh
canon init my-rules our-canon
canon lint our-canon
```

Expect a clean report for **zero standards**. The name is `my-rules` and the directory is `our-canon`. Open `our-canon/canon.toml` and `our-canon/docs/standards/_template/` to see what was created. The template is a starting point. Before adding your first rule with `canon amend`, initialize Git and make an initial commit in `our-canon`, because `canon amend` compares against `HEAD`:

```sh
cd our-canon
git init && git add . && git commit -m "chore: init canon"
```

Then follow [writing a standard](https://github.com/constellation-works/canon/blob/v0.2.0/docs/reference/amend.md) to add a rule with `canon amend`, commit the change, and publish the canon in Git before asking a project to adopt it.

## Adopt a standard

Start at the root of the project that will follow the rules. Replace the example URL with your team's Git URL in all three commands. Replace `STD-01` with an ID from the list.

```sh
canon fetch --canon-url https://example.invalid/rules.git
canon adopt --list --canon-url https://example.invalid/rules.git
canon adopt STD-01 --canon-url https://example.invalid/rules.git
```

Fetch creates a local mirror. Listing reads that mirror. Adoption writes your selection to `canon.toml`. To see which rules need a decision and which files would change, preview the sync.

```sh
canon sync --dry-run
```

If the selection looks right, copy the pinned files into the project.

```sh
canon sync
```

Review the diff and new files, especially check scripts. They run with your permissions when you check the repository. Once you trust them, run

```sh
canon check
```

A clean result reports that the copy is intact and shows how its pins compare with the mirror. Commit the declaration, the generated files under `docs/standards/` (including `canon.lock`), and the updated instruction file together.

## Daily commands

Run these from the adopting project.

| Goal | Command |
| --- | --- |
| Validate the declaration | `canon lint` |
| Refresh the mirror without changing the pinned files | `canon fetch` |
| See available standards and which ones you selected | `canon adopt --list` |
| Preview an update before applying it | `canon sync --dry-run` |
| Apply the update for review | `canon sync` |
| Run the checks and inspect pin drift | `canon check` |
| Inspect findings grouped by rule | `canon check --by-rule` |

Use the ordinary check as your gate. The grouped report can succeed even when it lists findings. A dry run leaves your project files alone, but it can contact the Git remote to confirm that the selected commit is published.

## Troubleshooting

- **Listing reports a missing mirror.** Listing never fetches. Run the fetch step above, including the URL if you have no adoption declaration yet. A local path or file URL cannot supply a mirror for listing.
- **An ID is unknown.** Refresh the mirror and copy the ID from the list. A newer standard may be missing from an older mirror.
- **Sync refuses an unpublished commit.** Check that the configured Git URL is reachable with your credentials and that a branch or tag there reaches the commit. Refresh the mirror and preview again.
- **The pinned copy has changed locally.** Inspect the diff before restoring the reviewed files from Git. Make rule changes in the source canon and bring them back through sync.

## Reference

[Adoption and sync](https://github.com/constellation-works/canon/blob/v0.2.0/docs/reference/adopt.md) · [Checks](https://github.com/constellation-works/canon/blob/v0.2.0/docs/reference/check.md) · [Command reference](https://github.com/constellation-works/canon/blob/v0.2.0/docs/reference/README.md) · [Repository format](https://github.com/constellation-works/canon/blob/v0.2.0/docs/format.md)
