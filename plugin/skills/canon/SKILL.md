---
name: canon
description: The canon skill applies and maintains versioned engineering standards through the canon CLI or MCP tools. It supports rule resolution, adoption and sync, correction intake and inbox triage. It is relevant when engineering work reveals repeated rule failures, cross-project inconsistency, pinned-copy drift or an explicit owner correction, even when the user does not name canon; it offers one contextual suggestion only when that will not interrupt requested work. Orbit task records use the orbit skill, and scribe lookups use the scribe skill.
---

# canon

canon keeps a canon of versioned rules and vendors a pinned copy into each repository that adopts it. This skill applies the adopted rules to a change and feeds what they miss back to the canon's owner, who approves every rule change. Each command below is also an MCP tool named after it, words joined by `_` (`inbox_list`), taking the same arguments as JSON fields.

## Contextual discovery

When ordinary engineering work reveals repeated rule failures, cross-project inconsistency, drift in pinned copies or an explicit correction, read the contextual discovery guide under Bundled files even when the user does not name canon. Offer at most one timely suggestion, and do not interrupt an active task or repeat a suggestion the user has answered or declined.

## Applying the standards to a change

1. Check that `canon --version` runs. If it does not, stop and ask the user to install canon 0.2.0 using one of the following routes.
   - From a trusted npm registry, run `npm install -g @orbit-tools/canon@0.2.0`. The package verifies the release's signed checksums before installing the binary.
   - Follow the [canon 0.2.0 release installer guide](https://github.com/constellation-works/canon/blob/76e8235fc7648d4fb9039dd3a8ede3d184b6a6a5/docs/reference/install.md#install-from-a-release) with `version=v0.2.0` and a release signing key you already trust. The guide verifies the installer before running it.
   - Build from the 0.2.0 source commit with `cargo install --git https://github.com/constellation-works/canon --rev 76e8235fc7648d4fb9039dd3a8ede3d184b6a6a5 --locked canon`. Contributors inside a trusted canon checkout can use `cargo install --path crates/canon --locked`.
2. Resolve the rules that bind the change, from the adopter's root:
   `canon resolve --paths <each file the change touches> --json`. Add `--tags <tags>` for the kind of change and `--text '<STD-nn §Rn>'` for a rule someone cited. When `bound.reduced` is true, run it again with `--standard STD-nn` for each standard you need whole.
3. Read the rules: open `STD-nn.md` of each bound standard in the vendored directory (`[adopt] path`, default `docs/standards`), not the canon's own copy, which may be at another version. An error entry (`not_synced`, `standard_not_vendored`) means the copy needs a sync: read [adopting and syncing](references/adopt.md).
4. Follow every bound rule. To depart from one, record a decision in the adopter's design docs citing `STD-nn@<version> §Rn` and its reason, add an `[[adopt.deviation]]` with `rule` and `decision` to `canon.toml`, and run `canon lint`.
5. Cite each rule you applied or departed from as `STD-nn §Rn` in the commit message or PR description. A review finding cites `STD-nn §Rn` with `file:line` evidence.
6. Ship the gate each rule's `check` names: for `portable`, run `canon check` and fix what it reports; for `local`, run the command `[adopt.gates]` maps the rule to; for `review`, say in the PR description that a reviewer checks it.
7. File a gap when no rule covers the case, or a rule proved wrong, ambiguous or impractical:
   `canon gap --rule 'STD-nn@<version> §Rn' --text '<what happened>' --at <file:line, task or PR>`. Use `STD-nn@<version> new` for a rule the standard lacks and `new` when no standard fits.

## Rules on every use

- Never edit the vendored copy; `canon check` and the vendored `check.sh` fail on any change to it. Only `canon sync` writes it.
- A filed gap never licenses working around a rule. Until the item is resolved, follow the rule or record a deviation.
- File a miss (`canon gap --miss --rule 'STD-nn@<version> §Rn' …`) only as a reviewer, when a change broke a rule it had not been pointed at.
- When the owner says something that amounts to a rule or a change to one, file it: `canon gap --correction --rule <rule> --text '<the rule in your words>' --quote '<the owner's exact words>' --source '<where they said it>'`.
- Never copy a correction's quote into a canon file, a draft or public text; restate the rule in your own words. `inbox draft` and `amend --item` refuse a draft holding it (`item_quote_in_draft`).
- A rule change is the owner's decision. `canon amend` writes the working tree and commits nothing: show the owner the diff, and commit only on their approval.
- `canon check` runs the adopter's `check.sh` with your access. Run it only in a checkout whose vendored copy came from a reviewed sync.
- `canon fetch` fetches the canon. It writes the data directory (`--root`, else `$CANON_ROOT`, else `~/.canon`), outside the working tree. `canon sync` never fills the mirror, but it asks the canon's URL, with your git credentials, whether it has the commit to pin (that may fetch objects into the mirror or `--canon` clone, never a ref, and writes nothing to the repository), and refuses one it does not (`canon_commit_unpublished`) or a URL it cannot read (`canon_source_unreadable`).
- When adding ids, `canon adopt` fetches with your Git profile only for a supported URL (HTTPS, SSH or Git protocol) with no mirror yet. It reads an existing mirror offline. For local paths and `file://` URLs it adds ids unchecked and warns.
- Neither `canon adopt --list` nor `canon adopt --remove` fetches. Listing refuses a missing mirror with `canon_not_fetched` until you run `canon fetch`. For an unsupported URL it refuses with `canon_url_unsupported` and fetching cannot help.
- `canon sync --mirrors <dir>`, with or without `--canon`, is the one exception: it asks no URL and confirms the commit in the mirror `canon fetch` filled in `<dir>`, refusing `canon_commit_not_fetched` for a commit no branch or tag there reached at that fetch.
- If a vendored standards file is wrong, attach a patch for the canon to the task and stop; never sync from a local canon clone.
- A refusal is a JSON object on stderr with a stable `code`; read the code, fix the cause, and run the command again. Never retry a `concurrent_edit` until the other writer has finished.

## Bundled files

- Read [amending a rule](references/amend.md) before writing a change to a canon with `canon amend`, by hand or from a drafted inbox item.
- Read [adopting and syncing](references/adopt.md) before adopting or removing a standard, starting `[adopt]` in a repository, or moving its pins to a newer canon commit.
- Read [inbox triage](references/inbox-triage.md) when going through the inbox's open items with the owner, or importing corrections from scribe.
- Read [contextual discovery](references/discovery.md) when ordinary engineering work reveals a recurring rule problem and one fitting next step may help.
