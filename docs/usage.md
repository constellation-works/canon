---
type: guide
summary: How canon is used day to day — what to ask your agents for, the few commands worth running yourself, and where each decision comes back to you.
reader: "Someone using canon day to day with coding agents"
question: "What do you ask agents to do with canon, which commands do you run yourself, and where do rule decisions come back to you?"
created_date: 2026-11-22
updated_date: 2026-12-24
---

# Using canon

Ask your agents to adopt standards, sync new versions, run checks, and file rule gaps; run `status`, `health`, and `inbox list` when you want a direct look, and decide rule changes, upkeep, and deviations when they come back to you.

Canon keeps your engineering standards in one git repository (a *canon*) and copies pinned versions into each *adopting repository* (or *adopter*). For all documentation by subject, start at [canon documentation](README.md). Every command, flag, refusal code, and output field is in the [command reference](reference/README.md), and `canon <command> --help` prints the same for one command.

## Contents

- [What you ask for, and what runs](#what-you-ask-for-and-what-runs)
- [Where decisions come back to you](#where-decisions-come-back-to-you)
- [Looking for yourself](#looking-for-yourself)
- [Install](#install)
- [When something goes wrong](#when-something-goes-wrong)

## What you ask for, and what runs

| You want | Ask an agent for | It runs |
| --- | --- | --- |
| A repository to follow a standard | "adopt STD-03 in orbit" | `canon adopt`, then `canon sync` and `canon check` |
| To see which standards a canon offers | "what can orbit adopt?" | `canon adopt --list`, after `canon fetch`; both with `--canon-url <url>` in a repository that adopts none yet |
| The new version of a standard everywhere | "sync STD-12 v10 in formation and the template" | `canon sync --to <rev>`, fixing what the new check finds |
| To see what a new version brings before it lands | "what would syncing orbit bring?" | `canon sync --dry-run`, after `canon fetch` |
| To know which rules apply to a change | Nothing: agents look this up before they edit | `canon resolve --paths <files>` |
| A missing or wrong rule recorded | "file that as a canon gap" | `canon gap`, or an Orbit friction through the plugin |
| Which repositories are behind | "canon status" | `canon status --clones <dir>` |
| How many findings a repository has, per rule | "audit orbit" | `canon check --by-rule` |
| The baseline lowered to what is left, or one deviated rule's findings recorded | "lower orbit's baseline", "baseline STD-02 §R5 in orbit" | `canon baseline`, or `canon baseline --admit 'STD-02 §R5'` |
| CI to refuse a baseline raised by a change | "ratchet the baseline in CI" | `canon check --base <rev>` |
| Whether the canon still earns its keep | "canon health and upkeep" | `canon health`, `canon upkeep` |

## Where decisions come back to you

### Changing the canon

A standard you state in a session — recorded by Scribe as a `standard` entry — reaches canon's [inbox](reference/inbox.md). Gaps and misses that agents file land in the same inbox.

In an Orbit workspace, `canon.intake` runs only in the canon's own checkout. It refuses any other workspace with `workspace_not_canon` before anything is imported or filed. When Scribe is configured, it imports new `standard` entries first, and it handles open corrections only — not gaps or misses.

For each open correction, `canon.intake` files two tasks. `Canon correction <item>: decide` goes to the crew named by `decision_crew` and carries no drafted change. `Canon correction <item>: amend` is blocked by the decision task and acts on your answer. Your answer is the approval, unless you set `amend_approval = "text"` under `[plugins.canon]`: then the amend task is filed on hold, and whoever takes it shows you the exact diff before committing it.

| Your answer | What you include | What the amend task does |
| --- | --- | --- |
| `approve` | Any wording notes | Drafts the change (`canon inbox draft`) and writes it with `canon amend` |
| `covered` | The existing rule as `STD-nn §Rn` | Records the item as covered with no diff |
| `reject` | A reason | Records the item as rejected with no diff |

A new version is pinned nowhere until an adopting repository syncs to it.

### Keeping or retiring a rule

`canon upkeep` lists rules due for review. Pass `--clones <dir>` to include checks that read your local adopter clones.

```sh
canon upkeep
```

Each candidate falls into one of five kinds:

| Kind | Rules listed |
| --- | --- |
| `unused` | `review` rules with no signal since the last upkeep pass |
| `unproven` | `seeded` or `unrecorded` rules with no signal ever |
| `contested` | Rules with deviations in two or more adopters, or two or more `open` or `drafted` gaps |
| `overlapping` | Pairs of live rules that overlap in wording or are cited together in commit messages |
| `missed` | `review` rules with one or more non-rejected misses filed since the last pass |

Decide each candidate, then have an agent record it with `canon upkeep keep '<rule>' --reason '<why>'` or retire it through `canon amend`. Close the pass with `canon upkeep close`.

### Deviating in one repository

When a repository cannot follow a rule, record a *deviation*: a short design decision in that repository's `canon.toml` citing the rule. Ask an agent to record one when a rule does not fit; never edit the vendored standards under `docs/standards/`.

## Looking for yourself

Run these commands directly (none writes to your repository; `check --by-rule` runs the repository's own check script) whenever you want to inspect the canon yourself:

```sh
canon status --clones ..
canon health
canon check --by-rule
canon inbox list --all
```

| Command | What it shows |
| --- | --- |
| `status` | Each adopter's pinned standards, versions, and drift, the check scripts that differ from the canon's, and the total its `canon.baseline` records per rule. Reads local clones offline without fetching or asking a URL; `--json` gives each adopter's `ref` and `fetched` time (`null` when unknown). |
| `health` | Each standard's rule count against its budget, how many rules a script checks, inbox readings, and (with `--clones`) adopter gate coverage. |
| `check --by-rule` | Runs the repository's checks and counts the findings per rule: how many, in how many files, and how many `canon.baseline` tolerates. Findings never make it fail; `--json` lists them. |
| `inbox list` | Gaps, misses, and corrections waiting to become canon changes. |

`canon baseline` writes `canon.baseline` and is audited. It runs the checks as `check --by-rule` does, then lowers each entry to its current count and removes an entry at zero; it never adds or raises one. `--admit <RULE>` also records that rule's current counts, and only for a rule with an `[[adopt.deviation]]`. `canon check --base <rev>` refuses (`baseline_raised`) an entry that is new or higher than at `<rev>`, unless the standard's pinned tree moved since then. See [Check](reference/check.md#writing-canonbaseline-with-canon-baseline).

`canon sync --dry-run` writes nothing in the repository and says what the sync would bring. It lists first what needs a decision: each rule that is new or changed, applies here and has no script that fully checks it; each deviation whose rule changed; and each declared standard the canon retired. Then it counts and names what comes along: standards and their changelog entries, rules a script checks, editorial changes, check scripts and files. It refuses where a sync would refuse, runs no script of the canon, and `--json` gives the same facts. See [Previewing a sync](reference/adopt.md#previewing-a-sync).

`canon sync` warns of each check script it adds, changes or removes, because a script's bytes can change with no version change and the adopter approves that code by merging the sync; a sync that changes no script says nothing about scripts. `status --clones` shows the same difference for each adopter as it stands, without running anything.

Add `--json` to any of these commands for scripting or to paste structured output into an agent chat.

The output format comes from `--format`, or from `--json` (the same as `--format json`). When neither is given it comes from `CANON_FORMAT`, and failing that it is `auto`.

- Most commands print a table. `auto` aligns it under a header row when stdout is a terminal, and prints tab-separated lines when stdout is piped. `table` prints the aligned form wherever stdout goes. A table with no records prints nothing, not even the header row.
- `check` without `--by-rule`, `sync --dry-run`, `resolve`, `due`, `health`, `upkeep`, `gap` and the `inbox` commands that print one item write text instead. It is the same under `auto` and `table`, with no header row and no tab-separated rows.
- `json` prints one JSON document for all of these.
- `canon completions <shell>` prints its script and `canon mcp` speaks the MCP protocol, whatever the format.

## Install

```sh
npm install -g @orbit-tools/canon
canon setup
```

The `@orbit-tools/canon` package needs Node.js 18 or newer. It downloads the release binary for your platform and verifies its SHA-256 checksum before installing it. Without npm, follow [Install from a release](reference/install.md#install-from-a-release), which verifies the release installer `install.sh` before running it. The installer then verifies the binary the same way (it needs `openssl`) and installs `canon` to `~/.local/bin` (or `CANON_INSTALL_DIR`). Both support macOS and Linux with glibc on arm64 or x86_64. On a musl system such as Alpine, build from source with `cargo install --git https://github.com/constellation-works/canon --locked canon`. See the [install reference](reference/install.md) for all options.

`canon setup` installs the canon skill for Claude Code, Codex, and Antigravity. For Claude Code and Codex it prints the command to register the Model Context Protocol (MCP) server and a restart: run the printed command, then restart Claude Code or Codex, before opening a new chat. For Antigravity it writes the canon plugin, MCP configuration included, to `~/.gemini/config/plugins/canon/` and prints only a restart; open a new chat afterwards.

In an Orbit workspace, the canon Orbit adapter adds intake and the inbox bridge; see its [README](../plugin/.orbit-plugin/README.md) to install and configure it.

## When something goes wrong

| You see | What to do |
| --- | --- |
| `canon check` fails in a repository | The repository breaks an adopted rule. Have an agent fix the code, or record a deviation if the rule does not fit. |
| `canon adopt` refuses with `standard_unknown` | The canon has no such standard at the commit its local mirror holds; the message names the ids it has. Pick one from `canon adopt --list`, or run `canon fetch` first if the standard is newer than the mirror. |
| `canon adopt` warns that ids were not checked | The canon is a local path or a `file://` URL, which has no mirror. The ids were added; `canon sync --canon <dir>` refuses one the canon lacks. |
| A sync changes nothing you expected | `canon sync` pins the local git mirror's `origin/HEAD` (`HEAD` with `--canon`), and only `canon fetch` moves mirror refs. Run `canon fetch`, or pass `--to <rev>`. |
| `canon sync` refuses with `canon_commit_unpublished` | No branch or tag at the canon's URL reaches the pinned commit. Land the change in the canon, then run `canon sync` again. |
| `canon sync --mirrors` or `canon.sync` refuses with `canon_not_fetched` or `canon_commit_not_fetched` | The host's mirror is missing or older than the commit. Land the change in the canon if you have not, run `canon fetch` on that host, then sync again. |
| `canon sync` refuses with `canon_source_unreadable` | Git could not read the canon's URL with your credentials (needed even with `--canon`). Restore read access to the URL, then run `canon sync` again. |
| An Orbit standards task stopped because its run could not read a private canon | Do not edit `docs/standards/` by hand or give the task credentials, a canon clone, or wider access. Run the `canon.sync` preflight from the workspace and follow its hold's route on the host, or re-pin natively yourself; see [A task already blocked on the source](../plugin/.orbit-plugin/README.md#a-task-already-blocked-on-the-source). `canon.drift` files a sync task only after that preflight is ready, and holds an unstarted one until then. |
| `canon sync` refuses with `shallow_clone` | The clone canon reads is shallow, so ancestry cannot be proved. The refusal names it: the canon clone, or with `--mirrors` the mirror in that directory. Run `git fetch --unshallow` in the canon clone; for a mirror, complete the source first if it is itself shallow, then remove that directory and run `canon fetch` on that host. Then run `canon sync` again. |
| `status` says a repository is current, but it isn't | `status` fetches nothing. Check the adopter's `fetched` time in `canon status --json`, then run `git fetch` in that clone. |
| A permission refusal on a file | Follow the remedy in the error. Canon keeps its own data directory and files owner-only. |
| The skill or MCP tools do not show up | Run `canon setup` again and open a new chat. |

### How sync checks publication

Before writing anything, `canon sync` asks the canon's URL, using your git credentials, whether a branch or tag there reaches the commit being pinned. If the check refuses, the adopting repository is left unchanged. The check may add git objects to the mirror or `--canon` clone, never a ref, tag, or `FETCH_HEAD`.

### When adopt uses the network

`canon adopt` checks each added id against the canon's mirror in the data directory. The first time, it fetches the canon with your git credentials and says so, naming the URL. After that it stays offline, and `canon fetch` brings the mirror up to date. `canon adopt --list` never uses the network: run `canon fetch` first. `canon adopt --remove` never reads the canon.

### Data directory and exit codes

The data directory is `~/.canon`, `CANON_ROOT`, or `--root`. Exit status is `0` on success, `1` on a failure, and `2` on a usage error. See [Settings](reference/settings.md) for all environment variables and audit log details.
