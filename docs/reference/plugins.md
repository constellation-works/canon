---
type: guide
reader: Developers installing canon's agent skill and MCP server for Claude Code, Codex, Antigravity or Orbit.
question: How do you install or remove the canon agent plugin and connect the Orbit plugin?
summary: Command reference for canon setup, the agent plugin for Claude Code, Codex and Antigravity, and the Orbit plugin.
created_date: 2026-12-10
updated_date: 2027-01-01
---

# Plugins

Install or remove the `canon` skill with `canon setup` (or install from a checkout's marketplace) for Claude Code, Codex, or Antigravity, or connect an Orbit workspace with the Orbit adapter in `plugin/.orbit-plugin/`. Setup writes the skill files, including Antigravity's bundled MCP entry; for Claude Code and Codex, finish MCP registration yourself with the `claude mcp add` / `codex mcp add` commands setup lists (and the matching `mcp remove` commands after `canon setup --remove`).

## Contents

- [Agent plugin](#agent-plugin)
- [Orbit plugin](#orbit-plugin)

## Agent plugin

The `canon` skill and MCP entry ship as one plugin for Claude Code, Codex, and Antigravity in `plugin/`.

Install the `canon` CLI first ([Install](install.md)): the MCP entry runs `canon mcp` from `PATH`, and nothing installs the binary for you. The server uses `CANON_ROOT`, else `~/.canon`.

Pick one installation method per provider: either from the binary or from a checkout.

### Install from the binary

```sh
canon setup
canon setup --provider claude --provider codex
canon setup --remove
```

`canon setup` writes the embedded skill at user scope for every provider whose directory exists. Pass `--provider claude|codex|antigravity` (repeatable) to install or remove only those. Without it, `canon setup --remove` covers each provider setup installed for.

| Provider | Directory that must exist | What setup writes |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR`, else `~/.claude` | `skills/canon/` there |
| Codex | `CODEX_HOME`, else `~/.codex` | `~/.agents/skills/canon/` |
| Antigravity | `~/.gemini` | `config/plugins/canon/`: `plugin.json`, `mcp.json`, `assets/logo.svg`, and `skills/canon/` |

Setup never edits another program's configuration, so it does not add the MCP entry for Claude Code or Codex. Its output lists these commands and tells you to restart each harness:

```text
claude mcp add --scope user canon -- canon mcp
codex mcp add canon -- canon mcp
```

Setup marks no hook as trusted; the plugin has none.

### Install from a checkout

To install from a local checkout instead, add its `canon-local` marketplace and install the plugin:

```sh
claude plugin marketplace add /absolute/path/to/canon
claude plugin install canon@canon-local
codex plugin marketplace add /absolute/path/to/canon --json
codex plugin add canon@canon-local --json
agy plugin install /absolute/path/to/canon/plugin
```

This marketplace install carries the MCP entry; restart the harness afterwards. To try the plugin in one Claude Code session without installing it, run `claude --plugin-dir ./plugin` from the checkout.

### Reruns and removal

Setup records each file it writes, with its SHA-256, in the data directory's store (`store.db`). A file that already matches what ships is recorded as setup's own.

On a rerun, setup handles each shipped file according to what is on disk:

| Found on disk | Status |
|---|---|
| Nothing | `created` |
| What ships | `unchanged` |
| What setup wrote last | `updated` |
| Anything else, a link, or a directory | `preserved`, with the reason |

A file setup previously wrote that the binary no longer ships is `removed`, unless it changed since setup wrote it.

`canon setup --remove` removes every recorded file that still matches its stored SHA-256 and prunes empty directories up to the plugin's own directory. Modified files are `preserved`, already-missing files are `absent`, and unrecorded files are untouched.

When removing, setup skips any provider whose directory became a link or writable by others, keeping its receipt. Its output lists `claude mcp remove --scope user canon` and `codex mcp remove canon` as next steps.

### Locks, skips, refusals and output

Before reading receipts or writing files, both `canon setup` and `canon setup --remove` take `<root>/setup.lock` without waiting. A concurrent run fails with `concurrent_edit`.

Before changing files, setup saves the operation and original install bytes in the private store. After either command is interrupted, setup finishes the saved operation under the lock before applying your current request, even after an upgrade. Edits and links are preserved. A differing file left without a receipt by an older release stays unowned.

- **An interrupted install:** rerun `canon setup` with the same provider directories. Replay requires each provider's current target to match the saved decision.
- **An interrupted `canon setup --remove`:** replay uses the root recorded in the saved decision instead of resolving a current provider target. Removal can resume with a different or unset provider home, provided the recorded root passes its identity and path guards.

If recovery cannot verify the decision or the directories required by that operation, setup keeps that provider pending and skips it. Restore the required install target or recorded removal root, and make the guarded directories safe before retrying. Keep the store intact, since deleting it loses ownership records for every provider.

Directories setup creates are at most mode `0755` on Unix, whatever the umask. Each provider's receipt commits once its files finish, so one failing provider is reported `skipped` with its error code while others install.

A provider is skipped with its reason in these cases:

| Cause | What happens and how to fix it |
|---|---|
| Named provider's directory is missing | Skipped; create or point the provider directory before rerunning. |
| `HOME` is unset | Skipped (for Claude Code, only if `CLAUDE_CONFIG_DIR` is also unset). |
| Guarded directory is writable by group or others | Skipped; run `chmod go-w` on it. |
| Guarded directory, or a directory above it, is a symbolic link | Skipped, unless it is a [link above them that setup follows](#links-setup-follows); point `CLAUDE_CONFIG_DIR` or `CODEX_HOME` at the real directory, or replace the link. |
| Provider's own plugin manager holds `canon` | Skipped; uninstall the plugin in that harness first. |

Guarded directories include the provider directory, the target directory, and every directory between them. For Codex this includes `HOME`, `~/.agents`, and `~/.agents/skills`; for Antigravity, `~/.gemini`, `~/.gemini/config`, and `~/.gemini/config/plugins`; for Claude Code, its config directory and `skills/`.

#### Links setup follows

A link above the guarded directories, such as `/var` on macOS, is followed only when all of these hold:

- it points straight at a directory, with no further link or `..` in its target or on the way to it;
- the superuser owns the link, the directory holding it and every directory its target names;
- none of those directories is writable by group or others unless sticky.

#### Refusals and output

| Refusal code | When it happens |
|---|---|
| `no_provider` | No provider directory exists and no `--provider` was named (install). Writes nothing. |
| `setup_conflict` | Every considered provider was skipped (install or `--remove`). |
| `concurrent_edit` | Another `canon setup` holds `setup.lock`. Writes nothing. |

Setup fails only when every considered provider fails or is skipped. Both `canon setup` (audited as `setup`) and `canon setup --remove` (audited as `setup remove`) are audited. Setup is not an MCP tool.

With `--json`, the result is `{"action", "providers", "next"}`. Each provider is `{"provider", "root", "state", "reason", "files"}` (`state` is `installed`, `removed`, or `skipped`). Each file is `{"path", "status", "reason"}`.

### Maintaining the plugin mirror

The skill's single source is `skills/canon/`. Run `make plugin-sync` to mirror it into `plugin/skills/canon/`.

`make plugin-check` (in `make ci-fast`) fails when the mirror, a manifest's version, or a provider's MCP entry drifts. Every manifest carries the workspace version, and the binary embeds the same files.

## Orbit plugin

`plugin/.orbit-plugin/` holds canon's Orbit adapter, the plugin `canon`. Its tools run `canon` with `--json` inside an Orbit workspace: `canon.status`, `canon.amend`, `canon.sync`, `canon.drift`, `canon.misses`, `canon.gap`, and `canon.intake`. `canon.drift` also runs `git` in the local canon clone to [compare two canon commits](../../plugin/.orbit-plugin/README.md#order-of-two-reads).

Around those calls, the adapter files and notes Orbit tasks, and keeps canon's inbox as Orbit frictions through a [command backend](inbox.md#a-command-backend).

See the adapter's [README](../../plugin/.orbit-plugin/README.md) for configuration, grants, routines, and how to export one commit's adapter and binary together. Run `make orbit-plugin-check` (in `make ci-fast`) and `make orbit-plugin-test` (in `make ci`) for its tests.
