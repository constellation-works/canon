# canon's Orbit adapter

An Orbit plugin, namespace `canon`, that puts canon's rules to work in an Orbit workspace
([design, section 12.1](../../docs/design/0-canon/2_design.md#121-orbit)). Every reading about
standards is a `canon --json` call, and `canon.drift` also asks git which of two canon commits is
newer ([below](#order-of-two-reads)). The adapter adds only the Orbit half: the sandbox grants, the
task worktree a sync writes into, the tasks it files and notes, and an inbox kept as Orbit
frictions. Orbit keeps dispatch and worktree authority: no tool starts a run, picks a worktree or
names another workspace, and every callback is bound to the workspace the call runs in.

The plugin itself is this directory, [`plugin.yaml`](plugin.yaml): Python 3 standard library
(3.9 or later) behind `bin/canon-orbit`, no network. `canon` itself must be on the backend's
`PATH`. The plugin's version is the workspace version in `Cargo.toml`, so one commit names both
the adapter and the binary it was tested with.

The adapter passes `canon status --adopter`, which canon 0.2.0 does not have: with it,
`canon.drift` fails with `usage_error`. npm and the release installer have no matching version yet.
Build this commit, which is not a release:

```sh
cargo install --git https://github.com/constellation-works/canon --rev 45fec1b4645cf039b8f769c131efa2d481d786a5 --locked canon
```

## Tools

| Tool | Kind | Does |
|---|---|---|
| `canon.status` | read-only | `canon status` of `canon_root` at `canon_ref` (adopters under `clones` when set), plus `bind_reports`, any adopter report a former `canon.bind` sweep left in plugin state (`[]` when none; nothing writes new ones), and `unpublished`: each adopter whose `canon.lock` pins a commit not reachable from the canon's locally stored origin-tracking refs, as `{name, commit}`; this offline audit does not check tags or the current remote |
| `canon.amend` | mutating | `canon amend` in the calling canon checkout: a `change` object or an inbox `item`'s drafted change |
| `canon.sync` | mutating, agent-callable | Re-vendors `docs/standards/` and the `AGENTS.md` block at a canon commit, then runs `canon check`; with `preflight: true`, proves this adapter reads the commit from the canon's declared source and writes nothing ([Private canons](#private-canons)) |
| `canon.drift` | mutating | Keeps the workspace's one sync task (tag `standards-sync`, requires `canon.sync`) matched to the canon; files or refreshes it only after a ready preflight, holds an unstarted one on a hold, and answers `held`; keeps one written for a canon commit it cannot prove older, and answers `unordered` when the order is unknown |
| `canon.misses` | mutating | Files each `STD-nn §Rn (not cited)` finding of a review report as a miss and adds the rule to the task's standards note with source `review` |
| `canon.gap` | mutating | `canon gap`: a gap, a correction (`correction: {quote, source}`) or a miss (`miss: {task_id}`) |
| `canon.intake` | mutating | In the canon's own workspace, imports scribe corrections, then files a decision task and an amend task for each open correction; any other workspace is refused `workspace_not_canon` |

Each tool's input and output are in `schemas/`. A refusal keeps canon's own code
(`adopt_not_declared`, `format_unsupported`, `concurrent_edit` and the rest of
[the user guide](../../docs/reference/README.md)); the adapter's own codes are `not_configured`,
`canon_unavailable`, `path_outside_workspace`, `not_synced`, `layout_not_granted`,
`declaration_not_granted`, `commit_mismatch` (a preflight hold only),
`instruction_write_unfinished`, `workspace_not_an_adopter`, `workspace_not_canon`, `task_terminal`,
`already_recorded`, `misses_incomplete`, `review_report_invalid`, `io_failed` and
`orbit_callback_failed`.

## Config

Under `[plugins.canon]`:

| Key | Default | Meaning |
|---|---|---|
| `canon_root` | `""` | The canon's git checkout on this host. Unset, `status`, `drift`, `sync` and `intake` answer `not_configured` |
| `canon_ref` | `origin/agent-main` | The ref the canon is read at |
| `canon_mirrors` | `/var/tmp` (unset) | Absolute path of the `canons` directory that `canon fetch` fills on this host, such as `/home/<user>/.canon/canons`. `canon.sync` confirms commits there. Without it, `canon.sync` works only for a canon at a local path, because the plugin has no network. Leave it unset for a canon declared at a local path: once it is set, the plugin passes `--mirrors` on every `canon.sync`, and canon refuses a local path under `--mirrors` with `canon_url_unsupported`, so each sync fails until it is unset |
| `clones` | `/var/tmp` (unset) | The directory holding each adopter's clone at `<clones>/<name>`; `drift` needs it |
| `decision_crew` | `""` | The human crew a correction's decision task is filed on; `intake` needs it |
| `amend_approval` | `decision` | What the owner approves before a correction's amend task may run. `decision`: the answer on the decision task. `text`: the exact text; `intake` files each amend task on hold, tagged `no-auto-approve` and `no-drain`, so no automatic run starts it. `text` needs Orbit 0.61.0 or later |
| `scribe_source` | `cli` | `cli` runs local scribe. `relay` reads the local scribe relay spool |
| `scribe_root` | `/var/tmp` (unset) | Absolute path of the scribe store in `cli` mode or the spool in `relay` mode. An unset root in `cli` mode processes existing inbox corrections only |
| `scribe_program` | `scribe` | The executable canon runs in `cli` mode |
| `inbox_scope` | `shared` | Both `shared` (legacy default) and `workspace` search only the calling workspace through plugin callbacks |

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
each grant is for. In short, it reads the canon, the canon mirrors, the clones, the workspace and the scribe store
or relay spool. It writes the workspace's `docs/standards/`, its own state, the scribe store
or relay spool, and the single file `AGENTS.md`. It calls `orbit.task.list`, `.show`,
`.add`, `.update`, `.artifact` (get),
`orbit.friction` and `orbit.search`; and `canon.sync` is agent-callable, because the sync task
`canon.drift` files requires it.

## Sync

canon writes a file by renaming a temporary sibling over it, and Orbit cannot grant the workspace
root, which holds `.git`, so canon cannot write `AGENTS.md` in place under the sandbox.
`canon.sync` copies `canon.toml`, `AGENTS.md` and `docs/standards/` into a staging directory under
plugin state and runs `canon sync` there. When `canon.toml` may declare a `profile`, the staging
directory also gets an empty file for each other file name in the workspace, so canon detects the
same profile keys as in the workspace. No contents are copied and no link is followed. It then
copies back only the files that changed: each
file under `docs/standards/` is replaced atomically with its mode kept, and `AGENTS.md` is
rewritten in place through its single-file grant. It refuses `layout_not_granted` when
`canon.toml` names a vendoring path other than `docs/standards` or an instruction file other than
`AGENTS.md`. A refusal from canon, such as a lock or adopter file of a later format
(`format_unsupported`), comes back before anything is copied, so the workspace is unchanged.
If sync needs to update the adopter's `canon.toml`, for example when a format 2 standard
retires, the adapter returns `declaration_not_granted` before copying anything. The workspace
owner can run native `canon sync` to apply the declaration and managed files together.

## Private canons

A canon on a private host is read with git credentials. They belong to the host account Orbit
runs this plugin as, set up by its owner: a credential helper or SSH key in that account's git
configuration, and only that owner's own `canon fetch` uses them. Agent work never gets them, and the plugin never asks for them, prints them or
passes them on. Sandboxed agent work re-vendors only through `canon.sync`, never through `canon
fetch`, `git ls-remote` or a canon clone of its own.

The plugin has no network, so it cannot ask the source whether a commit is published. Set it up
once on each host that syncs:

1. In a checkout that adopts the canon, run `canon fetch` as the account Orbit runs this plugin
   as. It fills `~/.canon/canons`. A mirror fetched only by an older canon must be fetched again.
2. Set `[plugins.canon] canon_mirrors` to that directory, written in full. The plugin gets it
   read only. Orbit refuses a value that does not end in `/canons`: the data directory above it
   holds canon's config and audit log.
3. Run `canon fetch` again after each change published to the canon.

`canon.sync` then accepts a commit only if one of the source's branches or tags reached it at the
last `canon fetch`. It never trusts the refs of the `canon_root` checkout for this. A commit the
source has since withdrawn still passes until the next fetch, so the answer names that fetch's
time in `fetched`.

`canon.sync` with `preflight: true` (and `canon_commit`, or the tip of `canon_ref`) runs the same
staged `canon sync` as a real sync: the same program, data directory, environment and
publication check. It writes nothing to the workspace and runs no
check. It answers `{"preflight": {...}}`:

- `ready: true`, with `commit` (the exact commit read, equal to `canon_commit` when given),
  `url` (the declared source it was confirmed on), `fetched` (when `canon fetch` last filled the
  mirror that confirmed it, `null` when the source itself was asked), `checked_at`, `standards`, and the `changed`
  and `removed` files a sync would write.
- `ready: false`, with `hold`: `code` (canon's or the adapter's refusal code), `reason` (one
  line, at most 300 characters, with a URL's user information, credential assignments and token
  shapes replaced by `***`), `route` (what the owner does on the host) and `retryable`.

A real sync that cannot build its staging copy is refused `io_failed`, with the same replacements in
its message and detail. A full disk or quota while the staging copy is written names the adapter's
directory under plugin state. Any other error names the file or folder the system reported (for a
copy that names both sides, the one being copied), or that directory when the system named none or
one inside the staging copy. For files in `docs/standards/` that cannot be copied, the system's
error comes first in the message, then the first such file, and `detail.path` is that directory. A
preflight's `reason` is cut at 300 characters, which can cut a long path.

Every tool that cannot open its lock file is refused `io_failed` too, and so is a sync that fails
while it compares or copies back.

There is no rollback, so a copy back that fails may leave the workspace partly changed, and the
message says so:

- A file under `docs/standards/` is never half written. Clear the cause and run `canon.sync` again,
  which finishes the rest.
- `AGENTS.md` (or the file it links to) is rewritten in place, so that write can stop half way.
  Before its first byte changes, its old and its new text are saved in plugin state, in
  `instruction/<digest of the workspace's path>/` as `before` and `after`, readable by the plugin's
  account only. They are removed after a complete write.

A saved copy that is left over, after an error or a killed process, tells the next `canon.sync` what
to do before anything else:

| `AGENTS.md` holds | `canon.sync` |
|---|---|
| The old or the new text | Flushes the file, removes the copy and goes on |
| The start of the new text, then the rest of the old, then the NUL bytes that only a write in progress adds | Finishes the new text, removes the copy, goes on, and says so in `warnings`: look at `git diff` |
| Anything else, or it is gone or links elsewhere, or the copy is not as it was saved | Refuses `instruction_write_unfinished` and changes nothing |

After that refusal, compare the file with `before` and `after`, put the right text in it, delete
that folder and run `canon.sync` again. A preflight changes nothing and answers the last two rows
as a hold.

What this does not cover:

- A workspace that moves before its next sync has another path, so its copy is not found, and the
  sync can keep the damage and answer ok.
- Until the next sync, a cut-off file can end in NUL bytes, and `git diff` may call it binary.
- A whole old text padded with NUL bytes to one byte more than the longer of the two texts counts as
  cut off. Finishing it writes the new text, not the old one.
- A whole new text padded the same way counts as cut off only when it is at least as long as the old
  text; its padding is then one NUL byte, and finishing it drops only that byte. A shorter new
  text is refused with `instruction_write_unfinished` and the file is left as it is, because its
  NUL bytes stand where the rest of the old text would have to be.
- In a file that is still half written, one byte changed at the place of the stop to what the other
  saved text has there counts as part of the write. Finishing it gives the new text, with the warning.
- After a power failure the file can hold the bytes in another order. That is refused, not repaired.
- The copy of a workspace that was deleted stays until you delete it: nothing else may hold its text.

The `canon sync` child of a preflight has a 60-second deadline, inside the backend's 120-second
call budget. Some of the preflight's time is outside that deadline: the wait for the workspace's
sync lock (up to 20 seconds), the staging copy made before the child starts, the comparison and
removal of the staging copy after it, and the process runner's cleanup after a timeout or
output-limit refusal. The runner gives the child group up to 5 seconds after SIGTERM, probes
the group and sends SIGKILL if it may still have members. It then waits up to 5 seconds to reap
the leader and up to 5 seconds per pipe thread to join. So one preflight can take longer than 60 seconds.
A held worktree lock (`sync_locked`) is still a refusal: retry it.

`canon.drift` runs the preflight at the target commit whenever a pin is behind and no sync task
has started. Ready: it files the task. For an unstarted task, a changed target moves it; an
unchanged target gets the current instructions and the proof of this commit when its tags do not
record both; a held target that is ahead of the canon's keeps its text, and so does a task written
for a canon commit that this read is not proved newer than ([below](#order-of-two-reads)). A rewrite
ends with a
`Source proof:` line naming the commit, the source and the time. A ready call releases only a hold
that carries the tag `canon-preflight-hold`, so an operator's own `no-drain` hold stays. Not ready:
it files nothing. An unstarted task gets Orbit's `no-drain` hold, with a reason and that tag, which
marks the hold as this tool's; its description is left alone. A task already on `no-drain` is left as it is, so an operator's own hold is not
replaced. The call answers `action: "held"` with the
preflight record, and the next call checks again, so the hold ends when the cause does. Orbit's
automatic admission skips a held task. An explicit ship still starts it, and the sync task's first
step then repeats the preflight and stops, editing nothing, on a hold.

With the description it writes, `canon.drift` sets one `canon-target:std-nn@v` tag for each pin it
targets and one `canon-proof:<commit>:<digest of the instructions>` tag. It reads the target and
whether the text is current from those tags alone, so a line quoted in a description does not
count, and a hand edit of the description stays until the target, the commit or the instructions
change.

| Hold code | Owner's route |
|---|---|
| `canon_not_fetched` | Run `canon fetch` on this host: `canon_mirrors` holds no mirror of the canon that says when it was fetched |
| `canon_commit_not_fetched` | Land the commit on a branch or tag of the source, then run `canon fetch` on this host |
| `canon_source_unreadable` | Run `canon fetch` on this host and set `canon_mirrors`, or re-pin natively with `canon fetch` and `canon sync --to <commit>` |
| `program_timeout` | Check the host's network path and git access to the source |
| `canon_commit_unpublished` | Land the commit on a branch or tag of the source, or point `canon_ref` at a published one |
| `shallow_clone` | With `canon_mirrors` unset, `git -C <canon_root> fetch --unshallow`. With it set, canon confirms the commit in the mirror the reason names, so that mirror is the shallow clone. If the source is itself shallow, complete it there first with `git fetch --unshallow`. Then remove that directory from `canon_mirrors` and run `canon fetch` on this host |
| `rev_unknown` | `git -C <canon_root> fetch origin`, so the canon checkout holds the commit |
| `declaration_not_granted`, `layout_not_granted`, `not_synced`, `adopt_not_declared`, `instruction_file_missing` | Run `canon sync --to <commit>` natively in a checkout of the workspace and deliver the diff |
| `instruction_write_unfinished` | Run `canon.sync` once in the workspace: it finishes the interrupted write of `AGENTS.md`, or refuses and names the saved texts to compare |
| `io_failed` | By the system's error: free disk space or quota (`ENOSPC`/`EDQUOT`), check ownership and permissions for the plugin account (`EACCES`/`EPERM`) or make the filesystem writable (`EROFS`). For any other error, and when files in `docs/standards` cannot be copied, inspect the path and filesystem error named in the reason |

Each route ends by running `canon.drift` again.

### Order of two reads

A read can be older than the one a waiting task was written for, for example when `canon_ref`
names an older commit. The older canon may not have a standard the task targets, which looks the
same as a standard the canon removed. So before a rewrite, when the task's `canon-proof:` tag names
another commit than this read, `canon.drift` asks git in `canon_root` which one is an ancestor of
the other:

| This read is | The task | `action` |
|---|---|---|
| Newer | Is rewritten | `refreshed` |
| Older | Keeps its description, targets and proof | `none`; `refreshed` when the call only released this tool's hold or removed its mark |
| Neither, or git cannot say | Keeps its description, targets and proof, and is marked | `unordered` |

git cannot say when a commit is not in the clone, a shallow clone cuts off the history between
them, or git is missing, refuses or takes longer than 10 seconds.

Every call answers `unordered` while the order stays unknown. The first one also marks the task,
with the tag `canon-order-unknown` and a comment that names both commits; later calls write nothing
more. The tag holds nothing: the task is still valid work for the commit it names, and Orbit can
start it. `canon.drift` removes the tag when it rewrites the task or no longer needs the order.

When the order will never be known, as after the canon's history was rewritten, the owner removes
the `canon-proof:` tag from the task, and the next ready call rewrites it. Or the owner closes the
task, and the next ready call files a new one.

The task can change while git compares. `canon.drift` reads it again before it writes, and keeps
tags that were added. If its targets or proof are then others and would need their own comparison,
the call writes nothing and answers `none`; the next call compares again. The time between that
last reading and the write stays open, as Orbit has no guarded update that takes tags.

A task without one usable proof tag has no commit to compare, so git is not asked:

- No `canon-proof:` tag: the task is rewritten once, with the tags.
- Several, or one in another form: the task is rewritten, and its comment says that its proof tags
  named no single commit.

The call reads the local clone only, with the sealed settings `canon` uses for its own local git
calls: no system or global configuration, no hooks, no replace objects and no fetch. Those settings
also drop any `safe.directory`, so git refuses a clone that another user owns, for `canon status` as
well.

### A task already blocked on the source

When a standards task stopped because its run could not read the canon (no edits, a
`canon_source_unreadable` refusal, or an authentication failure from `canon fetch` or `git
ls-remote`), the owner:

1. Leaves `docs/standards/` and the `AGENTS.md` block alone: no hand edit, no copy from another
   checkout.
2. Gives the task no credential, token, canon clone, `env_pass` variable or wider `fs` grant, and
   grants this plugin no `network` or `unsandboxed` beyond what the owner already chose for it.
3. From the workspace, as the operator, runs
   `orbit tool run canon.sync --input '{"preflight": true, "canon_commit": "<commit>"}'` with the
   commit the task pins.
4. On `ready: true`, rewrites the task to re-vendor through `canon.sync` (its first step the
   preflight, as a `canon.drift` task's is), records the preflight's `commit`, `url` and
   `checked_at` in it, and requeues it. On a hold, follows the hold's route on the host, outside
   any task, and runs the preflight again before requeuing.
5. Or re-pins natively instead: `canon fetch` and `canon sync --to <commit>` in the owner's own
   checkout with the owner's own credentials, delivered as an ordinary change, then closes the
   blocked task as superseded by it.

`sh docs/standards/check.sh` passes on the result either way.

## The inbox

The adapter's canon data directory, under plugin state, names `bin/canon-orbit inbox-backend` as
its inbox command ([A command backend](../../docs/reference/inbox.md#a-command-backend)), so every item canon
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

### A friction closed in Orbit

Close an item with `canon inbox resolve`, which writes the outcome into the block. Someone who
instead resolves the friction in Orbit and appends notes leaves a block that no longer ends the
body and may still say `open`. The adapter never lists such a friction as an item. It is a bad row
whose reason says that the friction is resolved in Orbit, that notes follow the block, and which
state the block gives.

The row also carries the item, as `closed_item`, when all of this holds:

- the friction's Orbit status is `resolved`;
- `canoninbox v1` appears once in the whole body, so no quoted or later block competes;
- the body up to the end of the block is exactly what the adapter writes for that item;
- the notes contain neither `canoninbox` nor `scribe:`, in any letter case.

canon then lets `canon.intake` import past the row if the item is a gap with no source
([Closed gaps](../../docs/reference/inbox.md#closed-gaps)), and the answer names the row in
`imported.bad`. Any other friction with text after its block, such as an open one or a correction,
gives no such pass, and `canon.intake` answers `inbox_import_blocked`.

Whether or not a pass applies, a keyed `add` of an item read this way is refused as `item_closed`,
naming the friction, unless a readable friction holds the same key. Nothing is filed twice.

The adapter changes no stored friction by itself. To repair one, as the operator:

1. Find its id and reason in `bad` from `canon inbox list`, run against the adapter's data
   directory, or in `imported.bad`. `canon.status` gives only the count.
2. Copy the notes elsewhere, such as a comment on the task that fixed the gap. Then replace the
   friction's body with the same text cut after the block's closing fence (`orbit.friction`,
   action `update`, `id` and `body`). Do not edit the block or the text above it.
3. The block reads again, so the item lists in the state its block gives. Unless that is an end
   state, record the outcome at once with `canon inbox resolve <id>`.

These steps do not repair a damaged block: restore its JSON first. Upgrade canon with the adapter:
an older canon refuses the inbox listing when a row carries `closed_item`.

Orbit binds plugin callbacks to the calling workspace, including when `inbox_scope = "shared"`.
Consequently `canon.status` and `canon.intake` in the canon workspace cannot see an adopter's
frictions. To submit an adopter correction for intake, run `canon.gap` in the canon workspace,
carrying the original quote, source, rule and context from the adopter. Capture the new
correction's identifier from `item.id` in that `canon.gap` response, regardless of the
inbox backlog. `canon.status` there is only an aggregate check: `canon.inbox` reports the
unresolved `gap`, `miss` and `correction` counts, the `bad` count, `oldest` (`id`, `kind`
and `filed`), and `error`. The `oldest` item is the first-filed unresolved item, so an
older item can hide the correction just submitted; status cannot identify an arbitrary new
item. Then run `canon.intake` there. Existing adopter-local items remain
in that workspace; copying their details creates a separate item, so avoid submitting twice.
The `shared` value remains accepted for existing configuration but does not grant cross-workspace
visibility in a plugin callback. A direct host CLI search may have a broader scope and is not the
plugin's inbox view.

## Routines

The plugin ships the jobs `canon_drift` and `canon_intake`.
Routine names are unique on a host, so the routines in `definitions/routines/` are
templates. To use one, copy it into an adopting workspace's `.orbit/routines/` as
`canon-<job>-<workspace>.yaml`, set `name` to match, and enable it there. `intake` is the
exception: copy it as `canon-intake.yaml` into the canon's own workspace (the checkout
`canon_root` names), not an adopter. Its amend task runs the `canon amend` command in the
workspace it is filed in, as ordinary agent work that requires no plugin tool. canon amends only
a canon checkout, so `canon.intake` refuses any other workspace with `workspace_not_canon` before
it imports or files anything.

## Limits

- Intake files at most ten correction pairs per call. It looks up the exact decision and amend
  tags only for the pending items it can file (at most ten) across all task statuses, including
  terminal tasks. Later pending items stay in `waiting`; their existing-task matches are checked
  on a later call, so a lookup problem on one is reported then. Exactly two matching tasks for
  either part report `ambiguous_intake_tasks`; three or more exceed the two-task lookup limit and
  report `too_many_intake_tasks` because the listing is truncated. Other ambiguous matches also
  report `ambiguous_intake_tasks`. A lookup error stops the call before it creates tasks. Its
  `detail` names the inbox item, the part (`decide`, `amend` or `both`), the item tag (`tag`, or
  `tags` for `both`) and the matching `task_ids` read, which is not all of them when the listing
  is truncated. Closing or archiving a duplicate does not clear the error; do what its message
  says, which for a duplicate is to remove the item tag from every task but the one to keep.
  Unrelated task history does not count toward that lookup limit.
- Whether the plugin's sandbox reaches a private canon's host depends on the host and its
  grants; the preflight reports what this adapter's path can read, not why the sandbox allows
  it. Orbit's own admission does not read the preflight: only `canon.drift`'s filing does, and an
  operator admitting other standards work runs the preflight first.
- `canon.misses` and `canon.gap` read the workspace's vendored copy in its working tree, not
  `origin/<branch>`. `canon.drift` and `canon.status` read each adopter's clone at its remote
  branch through `canon status --clones`; `canon.drift` passes `--adopter` for the calling
  workspace's clone name(s) under `clones` (and omits `--clones` when none match) so it reads only
  its own clone.
- The inbox's compare-and-write is atomic on one host only. Two hosts drafting the same item at
  once can both write, and the later write wins. The same holds for a keyed `add`: two hosts
  filing one key at once can both file, and the lookup reads the same search results as `list`
  (at most 1000 frictions in the calling workspace).
- From Orbit 0.62.0 a confined backend's callbacks run on the host that started it, over a socket
  on descriptor 4 beside the callback session on descriptor 3. The adapter passes both to `orbit`
  and to the `canon` commands that can reach the inbox, and neither to any other `canon` command;
  an Orbit without the socket gets the session alone. The tests run the inbox command through
  canon with a fake `orbit` that refuses a call missing either descriptor. Only an installed
  adapter exercises Orbit's real socket.
- The umbrella owns the scribe relay job and its other intakes, including `work-intake`.

## Tests

- `make orbit-plugin-check` runs the unit tests: schemas, config, scope checks, the note, the
  friction form, the envelope, the durable file write and the export. It needs `python3`, `git`
  and a compatible system `ps` (procps on Linux, BSD `ps` on macOS) in `/usr/bin` or `/bin`, the
  directories its process probe searches. It runs in `make ci-fast`.
- The `ps` requirement belongs to the test fixtures, not to the shipped adapter. The native-child
  tests (`NativeChild` in `tests/test_unit.py`) start real child processes and read the process
  table through `tests/support.py`, which runs `ps -A -o pid=,ppid=,pgid=,stat=,lstart=`. Without a
  compatible `ps` the tests that read the process table fail; none of them skips. The shipped adapter in this directory
  runs on Python 3.9 or later. It starts `canon` and `orbit`, and `canon.drift` starts `git` for
  [the order of two reads](#order-of-two-reads), so it needs no `ps`.
- `make orbit-plugin-test` builds canon and runs every tool against fixture repositories, with a
  fake `orbit` that keeps tasks, frictions and artifacts in a file. It runs in `make ci`.
- `make orbit-plugin-conformance` runs `orbit plugin validate` and `orbit plugin test` on the
  goldens in `tests/conformance/` with the built canon on `PATH`. It needs an
  installed `orbit`, so it stays local.

## Export a revision

`make orbit-plugin-export REV=<commit> OUT=<dir>` writes `canon-adapter-export.tar.gz` and
`canon-adapter-export.json` from git objects, so one commit always gives the same bytes and
no local output reaches the archive. The archive holds the runnable plugin,
`plugin/.orbit-plugin/` without its `tests/`, this README included, under the prefix
`canon-adapter/`. It leaves out every test and fixture file: the conformance goldens in
`tests/conformance/` and the suite beside them in `tests/`. The export refuses
a commit whose exported files name a private task id, or whose `plugin.yaml` does not hold exactly
one semantic version under `metadata` (plain or quoted, with an optional comment). A refused or
failed export never leaves a manifest beside an archive it does not describe. The JSON manifest names the commit, the
adapter's git tree id (`git rev-parse <commit>:plugin/.orbit-plugin`), the binary revision (the same
commit) and how to build it, the archive's SHA-256, the excluded paths, where `orbit plugin
test` expects goldens, and every exported file with its blob id. Two commits with the same tree
id ship the same adapter. The digest that `orbit plugin validate` prints covers `plugin.yaml`
alone, not the backend.

To check and install an export:

```sh
tar -xzf canon-adapter-export.tar.gz -C <an empty directory outside any git checkout>
cargo install --git https://github.com/constellation-works/canon --rev <commit> --locked canon
orbit plugin validate canon-adapter/plugin
# goldens of your own in canon-adapter/plugin/.orbit-plugin/tests/conformance/, then:
orbit plugin test canon-adapter/plugin --grant fs,orbit_tools,agent_tools
orbit plugin add canon-adapter/plugin
```

Without goldens `orbit plugin validate` passes with a warning and `orbit plugin test` refuses;
copying this commit's `tests/conformance/canon.yaml` in gives the checks
`make orbit-plugin-conformance` runs.

Orbit refuses to install from inside a workspace's repository, hence the directory outside any
checkout.
