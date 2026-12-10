---
type: guide
summary: Command reference for canon setup, the agent plugin for Claude Code, Codex and Antigravity, and the Orbit plugin.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Plugins

## Agent plugin

The `canon` skill and the MCP server entry ship as one plugin for Claude
Code, Codex and Antigravity, in `plugin/`. The skill's source is
`skills/canon/`; `make plugin-sync` mirrors it into the plugin, and
`make plugin-check` (in `make ci-fast`) fails when the mirror, a manifest's
version or a provider's MCP entry drifts. Every manifest carries the
workspace version, and the binary embeds the same files.

The MCP entry runs `canon mcp` from `PATH`, and nothing installs the binary
for you: install the CLI first ([Install](install.md)). The server uses the
default data directory, `CANON_ROOT` or `~/.canon`. Pick one way to install
per provider.

**From the binary.** `canon setup` writes the skill the binary embeds, at
user scope, for each provider whose directory exists, or for each
`--provider claude|codex|antigravity` named (repeatable):

| Provider | Directory that must exist | What setup writes |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR`, else `~/.claude` | `skills/canon/` there |
| Codex | `CODEX_HOME`, else `~/.codex` | `~/.agents/skills/canon/` |
| Antigravity | `~/.gemini` | `config/plugins/canon/`: `plugin.json`, `mcp.json` and `skills/canon/` |

It never edits another program's configuration, so it does not add the MCP
entry for Claude Code or Codex: its result lists the commands that do and a
restart of each harness.

```text
claude mcp add --scope user canon -- canon mcp
codex mcp add canon -- canon mcp
```

Setup marks no hook as trusted; the plugin has none.

A provider is skipped, with the reason, when its directory is missing (a
named one); when that directory, the directory setup writes under or one
between them is a link or writable by group or other users (`chmod go-w` on
it lets setup install; for Codex that includes `HOME`, `~/.agents` and
`~/.agents/skills`); or when it holds canon through its own plugin manager
(uninstall the plugin there first). A provider directory that is a symbolic
link is refused too, since setup never writes through a link: point
`CLAUDE_CONFIG_DIR` or `CODEX_HOME` at the real directory, or replace the
link with it. Directories setup creates are never writable by group or other
users, whatever the umask (`0755` at most). With no provider directory at all,
setup refuses with
`no_provider`; when every provider is skipped, with `setup_conflict`. Either
way it writes nothing.

Setup records each file it wrote, with its SHA-256, in the data directory's
store, and takes the `setup.lock` there, so two setups run one at a time
(`concurrent_edit`). Each provider is recorded once its files are written,
so a provider that fails is reported `skipped` with its error code while the
others install; setup fails only when every provider did. A file that
already holds what ships is recorded as setup's own. A rerun handles each
file by what is there:

| Found | Status |
|---|---|
| Nothing | `created` |
| What ships | `unchanged` |
| What setup wrote last | `updated` |
| Anything else, a link or a directory | `preserved`, with the reason |

A file setup wrote that the binary no longer ships is `removed`, unless it
changed since. `canon setup --remove` removes every file setup recorded
that still holds what it wrote, prunes the directories it empties within
the plugin's own directory, preserves the rest and leaves any file it did
not record. It skips a provider whose directory became a link or writable
by others, keeping its record, and fails with `setup_conflict` when it
skips every provider, as an install does; its result lists `claude mcp remove --scope user canon`
and `codex mcp remove canon`. Both are audited. With `--json`, the result is
`{"action", "providers", "next"}`, each provider `{"provider", "root",
"state", "reason", "files"}` (`state` is `installed`, `removed` or
`skipped`) and each file `{"path", "status", "reason"}`. Setup is not an MCP
tool.

**From a checkout.** Install from the checkout's local marketplace,
`canon-local`:

```sh
claude plugin marketplace add /absolute/path/to/canon
claude plugin install canon@canon-local
codex plugin marketplace add /absolute/path/to/canon --json
codex plugin add canon@canon-local --json
agy plugin install /absolute/path/to/canon/plugin
```

The plugin carries the MCP entry. Restart the harness afterwards. To try the
plugin in one Claude Code session without installing it, run
`claude --plugin-dir ./plugin` from the checkout.

## Orbit plugin

`orbit-plugin/` holds canon's Orbit adapter, the plugin `canon`. Its tools,
`canon.status`, `.resolve`, `.amend`, `.sync`, `.drift`, `.bind`, `.misses`,
`.gap` and `.intake`, run the commands above with `--json` inside an Orbit
workspace. Around them the adapter files and notes Orbit tasks, and it keeps
canon's inbox as Orbit frictions through a [command backend](inbox.md#a-command-backend).
Its [README](../../orbit-plugin/README.md) covers the config, the grants, the
routines and how to export one commit's adapter and binary together.
`make orbit-plugin-check` (in `make ci-fast`) and `make orbit-plugin-test` (in
`make ci`) run its tests.
