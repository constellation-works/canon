# canon plugin

This plugin brings canon's versioned engineering rules into an agent session. canon keeps a canon of rules and vendors a pinned copy into each repository that adopts it. The plugin adds the canon skill and canon's MCP tools, so an agent can resolve and cite the rules that bind a change, file gaps when no rule covers a case, and amend, adopt and maintain a canon. The plugin is by constellation-works and is MIT licensed; the manifests in this folder carry its name, version and homepage.

## What you need

You need the `canon` program on your PATH. The plugin starts no copy of its own: its MCP server is the command `canon` with the argument `mcp`, looked up on PATH when your host starts it. The skill likewise checks that `canon --version` runs before doing anything else, and stops to ask you to install canon when it does not. To install canon 0.2.0 with Node.js 18 or newer on macOS or glibc Linux, use a trusted npm registry. The package verifies the release's signed checksums before installing the binary.

```sh
npm install -g @orbit-tools/canon@0.2.0
```

Without npm, follow the [canon 0.2.0 release installer guide](https://github.com/constellation-works/canon/blob/76e8235fc7648d4fb9039dd3a8ede3d184b6a6a5/docs/reference/install.md#install-from-a-release) with `version=v0.2.0` and a release signing key you already trust. The guide verifies the installer before running it. To build from the same release's source with Cargo, use its full Git commit.

```sh
cargo install --git https://github.com/constellation-works/canon --rev 76e8235fc7648d4fb9039dd3a8ede3d184b6a6a5 --locked canon
```

Contributors working in a trusted local canon checkout can run `cargo install --path crates/canon --locked`.

The commands above are for the canon skill and MCP server. The Orbit adapter under `.orbit-plugin/` requires a `canon` build with `canon status --adopter` and inbox `closed_item` support, which `0.2.0` lacks (it fails on `canon.drift` with `usage_error`). To use the Orbit adapter, build from its pinned compatible commit (`cargo install --git https://github.com/constellation-works/canon --rev 45fec1b4645cf039b8f769c131efa2d481d786a5 --locked canon`) or from a trusted canon checkout matching the adapter (`cargo install --path crates/canon --locked`); see [.orbit-plugin/README.md](.orbit-plugin/README.md).

## What it adds

- **The canon skill**, in `skills/canon/SKILL.md` with its guides under `skills/canon/references/`. It tells the agent how to apply adopted rules to a change, adopt and sync standards, amend a rule with the owner's approval, go through the canon inbox, and offer one timely suggestion when ordinary work reveals a recurring rule problem.
- **One MCP server, named `canon`.** It runs over stdio as `canon mcp`. Each canon command the skill uses is also an MCP tool named after the command, with words joined by underscores, taking the same arguments as JSON fields.

This plugin defines **no hooks**. Nothing in its manifests runs on session events or file edits; the server runs only while your host keeps it for tool calls, and the skill is guidance the agent follows when it works.

## Programs it starts, and when

- `canon mcp` — your host starts this MCP server while a session using the plugin runs, and the session speaks to it over stdin and stdout whenever it calls a canon tool.
- `canon` itself, through the skill — the agent runs canon commands such as `canon resolve` to find the rules binding a change, and `canon lint`, `canon check`, `canon sync`, `canon fetch`, `canon adopt`, `canon gap`, `canon amend` and `canon inbox` when the work calls for them. The same operations are available as MCP tools, so the agent uses whichever route the session offers.
- This same folder also carries canon's Orbit adapter under `.orbit-plugin/`. Orbit, not an agent host, runs its `bin/canon-orbit` backend — a Python 3 program using only the standard library — when an Orbit session calls one of its `canon.*` tools, and that backend in turn calls `canon` and `git`. Its own [README](.orbit-plugin/README.md) describes its tools, grants and setup.

## What it reads and writes

The skill reads the adopted rules from the vendored copy in the repository being changed — the path its `canon.toml` names, `docs/standards` by default — not from the canon itself, whose copy may be another version. It reads the repository's declaration in `canon.toml` and, for a canon held at a remote URL, the local mirror that `canon fetch` fills in canon's data directory.

Writes happen only through canon commands, never by editing the vendored copy by hand. `canon sync` writes the vendored standards, `canon.lock` and the managed block in the repository's instruction file. `canon amend` writes a rule change into the working tree and commits nothing, so the owner sees the diff and approves before any commit. Filing a gap, miss or correction records it in the canon's inbox through `canon gap`.

## Whether it sends anything

The plugin's own files send nothing. Some canon commands the skill directs can still reach the network through git, always with your own git credentials: `canon fetch` updates the mirror, `canon sync` may ask the canon's URL whether the commit to pin is published (fetching objects into the mirror, never a ref, and writing nothing to the repository), and `canon adopt` fetches only for a supported URL with no mirror yet. The Orbit adapter in this folder has no network access at all; its manifest grants it none.

## Removing it

Remove the plugin from your host's plugin list — with Claude Code:

```sh
claude plugin uninstall canon
```

— or delete this folder where your host allows only that. Removing the plugin does not uninstall the `canon` program, and standards already vendored into a repository stay there until you run `canon adopt --remove` and `canon sync` in that repository.
