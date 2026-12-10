# canon's Orbit adapter

An Orbit plugin, namespace `canon`, that puts canon's rules to work in an Orbit workspace
([design, section 12.1](../docs/design/0-canon/2_design.md#121-orbit)). Every reading about
standards is a `canon --json` call; the adapter adds only the Orbit half: the sandbox grants, the
task worktree a sync writes into, the tasks it files and notes, and an inbox kept as Orbit
frictions. Orbit keeps dispatch and worktree authority: no tool starts a run, picks a worktree or
names another workspace, and every callback is bound to the workspace the call runs in.

The plugin itself is [`.orbit-plugin/`](.orbit-plugin/plugin.yaml): Python 3 standard library
(3.9 or later) behind `bin/canon-orbit`, no network. `canon` itself must be on the backend's
`PATH`. The plugin's version is the workspace version in `Cargo.toml`, so one commit names both
the adapter and the binary it was tested with.

## Tools

| Tool | Kind | Does |
|---|---|---|
| `canon.status` | read-only | `canon status` of `canon_root` at `canon_ref` (adopters under `clones` when set), plus each adopter's last `canon.bind` report and `unpublished`: each adopter whose `canon.lock` pins a commit not reachable from the canon's locally stored origin-tracking refs, as `{name, commit}`; this offline audit does not check tags or the current remote |
| `canon.resolve` | read-only | `canon resolve` in the workspace: which adopted standards bind the given tags, paths and text. A path outside the workspace is refused with `path_outside_workspace` |
| `canon.due` | read-only | `canon due` in the workspace, with standard, batch and skip filters |
| `canon.certify` | mutating | `canon certify` records rows in the workspace ledger; paths outside the workspace are refused |
| `canon.amend` | mutating | `canon amend` in the calling canon checkout: a `change` object or an inbox `item`'s drafted change |
| `canon.sync` | mutating, agent-callable | Re-vendors `docs/standards/` and the `AGENTS.md` block at a canon commit, then runs `canon check` |
| `canon.drift` | mutating | Keeps the workspace's one sync task (tag `standards-sync`, requires `canon.sync`) matched to the canon |
| `canon.bind` | mutating | Writes the fixed-form standards note and `standards` tag on one task, or sweeps the open ones |
| `canon.misses` | mutating | Files each `STD-nn §Rn (not cited)` finding of a review report as a miss and binds the rule with source `review` |
| `canon.gap` | mutating | `canon gap`: a gap, a correction (`correction: {quote, source}`) or a miss (`miss: {task_id}`) |
| `canon.intake` | mutating | In the canon's own workspace, imports scribe corrections, then files a decision task and an amend task for each open correction; any other workspace is refused `workspace_not_canon` |

Each tool's input and output are in `.orbit-plugin/schemas/`. A refusal keeps canon's own code
(`adopt_not_declared`, `format_unsupported`, `concurrent_edit` and the rest of
[the user guide](../docs/reference/README.md)); the adapter's own codes are `not_configured`,
`canon_unavailable`, `path_outside_workspace`, `not_synced`, `layout_not_granted`,
`declaration_not_granted`,
`workspace_not_an_adopter`, `workspace_not_canon`, `task_terminal`, `already_recorded`, `bind_incomplete`,
`misses_incomplete` and `orbit_callback_failed`.

## Config

Under `[plugins.canon]`:

| Key | Default | Meaning |
|---|---|---|
| `canon_root` | `""` | The canon's git checkout on this host. Unset, `status`, `drift`, `sync` and `intake` answer `not_configured` |
| `canon_ref` | `origin/agent-main` | The ref the canon is read at |
| `clones` | `/var/tmp` (unset) | The directory holding each adopter's clone at `<clones>/<name>`; `drift` needs it |
| `decision_crew` | `""` | The human crew a correction's decision task is filed on; `intake` needs it |
| `scribe_source` | `cli` | `cli` runs local scribe. `relay` reads the local scribe relay spool |
| `scribe_root` | `/var/tmp` (unset) | Absolute path of the scribe store in `cli` mode or the spool in `relay` mode. An unset root in `cli` mode processes existing inbox corrections only |
| `scribe_program` | `scribe` | The executable canon runs in `cli` mode |
| `inbox_scope` | `shared` | Where the inbox's frictions are searched: `shared` or `workspace` |

`/var/tmp` stands for unset because a grant must name an existing directory.

For a relay host, set `scribe_source = "relay"` and point `scribe_root` to the relay spool.
Canon reads its `relay.json` and `lists/standard.json`, skips entries whose pickups are
in the list, `outbox/` or `sent/`, and publishes new pickup notes atomically in `outbox/`.
The relay forwards those notes to scribe. Relay mode requires a configured root. A
configured source that fails to provide a readable, complete list stops intake with an
error. A relay list whose `pulled_at` is more than ten minutes before this host's clock is stale:
the relay has published no fresh list in that time. A powered-off relay is one possible cause,
expected when its owner is away. A live relay whose list publishing has stalled gives the same
result, and canon reads only the timestamp, so it cannot tell the two apart. Staleness is checked
last: a missing, unreadable, malformed or truncated list still fails, even when it is also old.
For a stale list, `canon.intake` then succeeds with a one-line `skipped` naming the list's age,
imports and files nothing, and does not count as a failure of the routine.

## Grants

`orbit plugin enable canon --grant fs,orbit_tools,agent_tools`. The manifest's comments say what
each grant is for. In short, it reads the canon, the clones, the workspace and the scribe store
or relay spool. It writes the workspace's `docs/standards/`, `canon.certified/`, its own state, the scribe store
or relay spool, and the single file `AGENTS.md`. It calls `orbit.task.list`, `.show`,
`.add`, `.update`, `.artifact` (get),
`orbit.friction` and `orbit.search`; and `canon.sync` is agent-callable, because the sync task
`canon.drift` files requires it. The workspace owner must create `canon.certified/` before enabling the plugin: Orbit requires each granted directory to exist. `canon.certify` is not agent-callable. Its ledger files and temporary siblings are inside that directory; canon takes its normal workspace lock and writes there directly.

## Sync

canon writes a file by renaming a temporary sibling over it, and Orbit cannot grant the workspace
root, which holds `.git`, so canon cannot write `AGENTS.md` in place under the sandbox.
`canon.sync` copies `canon.toml`, `AGENTS.md` and `docs/standards/` into a staging directory under
plugin state and runs `canon sync` there. It then copies back only the files that changed: each
file under `docs/standards/` is replaced atomically with its mode kept, and `AGENTS.md` is
rewritten in place through its single-file grant. It refuses `layout_not_granted` when
`canon.toml` names a vendoring path other than `docs/standards` or an instruction file other than
`AGENTS.md`. A refusal from canon, such as a lock or adopter file of a later format
(`format_unsupported`), comes back before anything is copied, so the workspace is unchanged.
If sync needs to update the adopter's `canon.toml`, for example when a format 2 standard
retires, the adapter returns `declaration_not_granted` before copying anything. The workspace
owner can run native `canon sync` to apply the declaration and managed files together.

## The inbox

The adapter's canon data directory, under plugin state, names `bin/canon-orbit inbox-backend` as
its inbox command ([A command backend](../docs/reference/inbox.md#a-command-backend)), so every item canon
files is an Orbit friction. Each friction's title is `[canon] <kind> <rule>: <text>`, at most 120
characters (Orbit's limit): a longer one is cut on a word and ends in `…`. A header that is longer
than the limit by itself (a long rule reference) is cut the same way, so the title may lose all or
part of the rule reference. Its body is a readable account of the whole text and the whole rule
reference, then the marker line `canoninbox v1` and the item as JSON, which ends the body. A marker
line quoted in the text is read as text, so only the final block is the item. The friction's id
(`FR-nnnn`) is the item's id. An `add` carries canon's idempotency `key`; Orbit's friction tool has
no such field, so the adapter writes `Add key: <key>` on the line before the marker, and an `add`
with a key first looks for a friction holding it, under the same lock on this host, and answers
with the lowest-numbered one instead of filing another. A request without a key files every time,
and a friction stored without a key still reads. A draft or resolve compares the item's state and
`updated` before it writes, under a lock on this host.

## Routines

The plugin ships the jobs `canon_drift`, `canon_bind` (bind, then misses) and `canon_intake`.
Routine names are unique on a host, so the routines in `.orbit-plugin/definitions/routines/` are
templates. To use one, copy it into an adopting workspace's `.orbit/routines/` as
`canon-<job>-<workspace>.yaml`, set `name` to match, and enable it there. `intake` is the
exception: copy it as `canon-intake.yaml` into the canon's own workspace (the checkout
`canon_root` names), not an adopter. Its amend task runs the `canon amend` command in the
workspace it is filed in, as ordinary agent work that requires no plugin tool. canon amends only
a canon checkout, so `canon.intake` refuses any other workspace with `workspace_not_canon` before
it imports or files anything.

## Limits

- `canon.resolve` and `canon.bind` read the workspace's vendored copy in its working tree, not
  `origin/<branch>`. `canon.drift` and `canon.status` read each adopter's clone at its remote
  branch through `canon status --clones`.
- The inbox's compare-and-write is atomic on one host only. Two hosts drafting the same item at
  once can both write, and the later write wins. The same holds for a keyed `add`: two hosts
  filing one key at once can both file, and the lookup reads the same search results as `list`
  (at most 1000 frictions, in the workspace or the shared scope).
- The tests run the inbox command through canon with a fake `orbit`. Whether Orbit's callback
  descriptor reaches the inbox command through canon is first exercised by an installed adapter.
- The umbrella owns the scribe relay job and its other intakes, including `work-intake`.

## Tests

- `make orbit-plugin-check` runs the unit tests: schemas, config, scope checks, the note, the
  friction form, the envelope and the export. It needs `python3`, `git` and a compatible system
  `ps` (procps on Linux, BSD `ps` on macOS) in `/usr/bin` or `/bin`, the directories its process
  probe searches. It runs in `make ci-fast`.
- The `ps` requirement belongs to the test fixtures, not to the shipped adapter. The native-child
  tests (`NativeChild` in `tests/test_unit.py`) start real child processes and read the process
  table through `tests/support.py`, which runs `ps -A -o pid=,ppid=,pgid=,stat=,lstart=`. Without a
  compatible `ps` the tests that read the process table fail; none of them skips. The shipped adapter in `.orbit-plugin/`
  runs on Python 3.9 or later and starts only `canon` and `orbit`, so it needs no `ps`.
- `make orbit-plugin-test` builds canon and runs every tool against fixture repositories, with a
  fake `orbit` that keeps tasks, frictions and artifacts in a file. It runs in `make ci`.
- `make orbit-plugin-conformance` runs `orbit plugin validate` and `orbit plugin test` on the
  goldens in `.orbit-plugin/tests/conformance/` with the built canon on `PATH`. It needs an
  installed `orbit`, so it stays local.

## Export a revision

`make orbit-plugin-export REV=<commit> OUT=<dir>` writes `canon-adapter-export.tar.gz` and
`canon-adapter-export.json` from git objects, so one commit always gives the same bytes and
no local output reaches the archive. The archive holds the runnable plugin,
`orbit-plugin/.orbit-plugin/` without its `tests/`, and this README under the prefix
`canon-adapter/`. It leaves out every test and fixture file: the conformance goldens in
`.orbit-plugin/tests/conformance/` and the suite in `orbit-plugin/tests/`. The export refuses
a commit whose exported files name a private task id. The JSON manifest names the commit, the
adapter's git tree id (`git rev-parse <commit>:orbit-plugin`), the binary revision (the same
commit) and how to build it, the archive's SHA-256, the excluded paths, where `orbit plugin
test` expects goldens, and every exported file with its blob id. Two commits with the same tree
id ship the same adapter. The digest that `orbit plugin validate` prints covers `plugin.yaml`
alone, not the backend.

To check and install an export:

```sh
tar -xzf canon-adapter-export.tar.gz -C <an empty directory outside any git checkout>
cargo install --git https://github.com/constellation-works/canon --rev <commit> --locked canon
orbit plugin validate canon-adapter/orbit-plugin
# goldens of your own in canon-adapter/orbit-plugin/.orbit-plugin/tests/conformance/, then:
orbit plugin test canon-adapter/orbit-plugin --grant fs,orbit_tools,agent_tools
orbit plugin add canon-adapter/orbit-plugin
```

Without goldens `orbit plugin validate` passes with a warning and `orbit plugin test` refuses;
copying this commit's `.orbit-plugin/tests/conformance/canon.yaml` in gives the checks
`make orbit-plugin-conformance` runs.

Orbit refuses to install from inside a workspace's repository, hence the directory outside any
checkout.
