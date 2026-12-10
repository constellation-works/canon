---
type: guide
summary: How canon is used day to day — what to ask your agents for, the few commands worth running yourself, and where each decision comes back to you.
created_date: 2026-11-22
updated_date: 2026-12-10
---

# Using canon

This tool keeps your engineering standards in one repository and copies them, pinned to a version, into every repository that follows them. Agents do almost all of the work: they adopt standards, sync new versions, run the checks and file what the rules miss. What comes back to you is the decisions: a new rule, a changed rule, or a rule nobody uses any more.

This page covers the practical side. Every command, flag, refusal code and output field is in the [command reference](reference.md). `canon <command> --help` gives the same for one command.

## What you ask for, and what runs

| You want | Ask an agent for | It runs |
| --- | --- | --- |
| A repository to follow a standard | "adopt STD-03 in orbit" | `canon adopt`, then `canon sync` and `canon check` |
| The new version of a standard everywhere | "sync STD-12 v10 in formation and the template" | `canon sync --to <rev>`, fixes what the new check finds |
| To know which rules apply to a change | Nothing: agents look this up before they edit | `canon resolve --paths <files>` |
| A rule that is missing or wrong recorded | "file that as a canon gap" | `canon gap`, or an Orbit friction through the plugin |
| Which repositories are behind | "canon status" | `canon status --clones <dir>` |
| How many findings a repository has, per rule | "audit orbit" | `canon audit` |
| Whether the canon still earns its keep | "canon health and upkeep" | `canon health`, `canon upkeep` |

## Where decisions come back to you

**Changing the canon.** A standard you state in a session, which Scribe records as a `standard` entry, reaches canon's inbox. So do the gaps and misses agents file. In an Orbit workspace, `canon.intake` runs only in the canon's own checkout, where it refuses any other workspace with `workspace_not_canon` before anything is imported or filed. It handles open corrections, not gaps or misses. For each correction it files two tasks; the decision task goes to the crew named by `decision_crew`. `Canon correction <item>: decide` asks you to answer `approve` (with any wording notes), `covered` (naming the existing rule as `STD-nn §Rn`) or `reject` (with a reason). The decision task carries no drafted change. `Canon correction <item>: amend` is blocked by the decision task and waits for your answer: after `approve`, it drafts the change and writes it with `canon amend`; after `covered` or `reject`, it records the item with no diff. A new version is pinned nowhere until a repository syncs to it.

**Keeping or retiring a rule.** `canon upkeep` lists the rules due for review. A rule can be unused (no signal since the last pass), unproven (no signal ever), contested (deviated from in two or more repositories, or with two or more open gaps), or overlapping another rule. You decide each one, and the agent records it:

```sh
canon upkeep
```

Then `canon upkeep keep '<rule>' --reason '<why>'`, or a retirement through `canon amend`.

**Deviating in one repository.** A repository that cannot follow a rule records a deviation, a short design decision citing the rule, in its own `canon.toml`. Ask for one when a rule doesn't fit there; don't edit the vendored standards.

## Looking for yourself

```sh
canon status --clones ..
canon health
canon audit
canon inbox list --all
```

- `status` shows each adopting repository: which standards it pins, at which version, and whether it is behind. It fetches nothing and asks no URL: it reads your local clones as of their last fetch, and `--json` gives each adopter's `ref` and `fetched`, the time the clone last moved that ref by a fetch (`null` when unknown).
- `health` shows whether the canon is governing: each standard's rule count against its budget, how many rules a script checks, and the inbox and adopter readings.
- `audit` runs the repository's checks and counts the findings per rule: how many, in how many files, and how many the baseline tolerates. Findings never make it fail; `--json` lists them.
- `inbox list` shows the gaps, misses and corrections waiting to become changes.

Add `--json` to any of them for a script, or to paste into an agent.

## Install

```sh
sh install.sh vX.Y.Z
canon setup
```

Download `install.sh` from a [GitHub release](https://github.com/constellation-works/canon/releases). It verifies the binary and installs it to `~/.local/bin`. It runs on macOS, and on Linux with glibc; on a musl system such as Alpine, build from source with `cargo install --git https://github.com/constellation-works/canon --locked canon`.

`canon setup` installs the canon skill for Claude Code, Codex and Antigravity. For Claude Code and Codex it prints the command that registers canon's MCP server; for Antigravity it writes the canon plugin, MCP configuration included, to `~/.gemini/config/plugins/canon/` and prints only a restart. Open a new chat afterwards. In an Orbit workspace, the canon Orbit plugin adds the intake and the inbox; its [README](../orbit-plugin/README.md) covers installing it.

## When something goes wrong

| You see | What to do |
| --- | --- |
| `canon check` fails in a repository | The repository breaks a rule it adopted. Have the agent fix the code, or record a deviation if the rule doesn't fit |
| A sync changes nothing you expected | `canon sync` pins the fetched mirror's `origin/HEAD` by default (`HEAD` with `--canon`), and only `canon fetch` moves the mirror's refs. Run `canon fetch` to bring the mirror up to date; to target another branch or commit, pass `--to <rev>` |
| `canon sync` refuses with `canon_commit_unpublished` or `canon_source_unreadable` | Before it writes, sync asks the canon's URL, with your git credentials, whether a branch or tag there reaches the pinned commit. For `canon_commit_unpublished`, land the change in the canon; for `canon_source_unreadable`, restore read access to the URL, which sync needs even with `--canon`. The adopter is unchanged either way. The check may add objects to the mirror or `--canon` clone, never a ref, tag or `FETCH_HEAD`; then run `canon sync` again |
| `status` says a repository is current, but it isn't | Its clone hasn't fetched since the remote moved. `status` fetches nothing; check the adopter's `fetched` time in `canon status --json`, then run `git fetch` in that clone |
| A permission refusal on a file | Follow the remedy in the error. canon keeps its own files owner-only |
| The skill or MCP tools don't show up | Run `canon setup` again and open a new chat |

The data directory is `~/.canon`, or `CANON_ROOT`. Exit status is 0 on success, 1 on a failure and 2 on a usage error.
