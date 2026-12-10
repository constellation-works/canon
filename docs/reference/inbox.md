---
type: guide
summary: Command reference for canon gap, canon inbox, importing corrections from Scribe and configuring a command backend.
created_date: 2026-12-10
updated_date: 2026-12-10
---

# Inbox

```sh
canon gap --rule 'STD-01@1 §R2' --text 'the rule says nothing of size' --at src/lib.rs:7
canon inbox list --all
canon inbox draft 5 --input change.json
canon inbox resolve 5 --rejected 'review covers it'
```

The inbox is the one record of what the canon should learn: a `gap` (no
rule covers a case, or a rule proved wrong, ambiguous or impractical), a
`miss` (a rule was violated and the change had not been pointed at it) or
a `correction` (the owner said something that amounts to a rule). Filing
one never licenses working around a rule: until it is resolved, follow the
rule or record a deviation.

`gap [DIR] --rule <RULE> --text <TEXT>` files an item, a gap by default,
a miss with `--miss`, a correction with `--correction`, which also needs
`--quote` (the owner's words) and `--source` (where they were said).
`--rule` is `STD-nn@version §Rn` (`Rn` without the `§` also reads), `STD-nn@version
new` for a rule the standard lacks, or `new` when no standard fits; a miss
names a rule; `--miss` and `--correction` together, or a correction
without its quote and source, are `invalid_input`, on the command line and
through the tool alike. `--repo` and `--at` (a task, a PR or `file:line`)
say where it surfaced; `--repo` defaults to DIR's name when DIR is a git
checkout's root. The item is for the canon DIR (default `.`) names: the `[canon]
name` of its `canon.toml`, or for an adopter the canon its `canon.lock`
names; `--canon <NAME>` names it instead, and with neither it is refused as
`canon_unknown`. A `canon.toml` the reader rejects gives `lint`'s code
(`config_invalid` or `format_unsupported`); an invalid `canon.lock` gives
`lock_invalid` or `format_unsupported`. `inbox list` fails closed on the same
errors. When resolving a name from DIR, `gap`, `inbox list` and `inbox import`
accept format 1 or format 2 declarations and adopter locks. This lookup
happens before the inbox backend is opened, so it works with either the
built-in SQLite store or a command backend. A format the reader does not
support is refused as `format_unsupported`. An explicit `--canon <NAME>`
supplies the name directly and skips declaration and lock lookup. The
built-in store assigns decimal ids in order and never reuses them; a command
backend assigns its own ids, which may be decimal or tokens.

Before an item is stored or sent to a command backend, every free-text
field of it (text, quote, source, repository, place, a rejection's reason
and a draft's strings) passes one redactor. `amend --item` redacts a stored
draft again before writing it into the canon. It replaces with `***`
the live values of the credential variables in the environment (such as
`GITHUB_TOKEN`, `GH_TOKEN`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` and the
AWS credentials; a value under 8 characters, a common word such as
`credential`, or inside a longer word is left), `Bearer` tokens and provider
key shapes (`ghp_`, `github_pat_`, `sk-ant-`, `AKIA` and the like). A secret
under another variable name is masked only when it has such a shape, so do
not file one. A `Bearer` token of one or two characters after `Authorization:`
is replaced with as many `*` instead, so the field does not grow.

`inbox list [DIR]` lists the open and drafted items of the canon DIR names,
or of every canon when it names none; `--canon`, `--kind`, `--state` and
`--all` (resolved items too) select. `inbox show <ID>` shows one. `inbox
draft <ID> --input <FILE>` attaches a change, an [amend](amend.md) input
checked as `amend` checks it before any canon is read; a drafted item can
be drafted again. `inbox resolve <ID>` records the outcome, exactly one of
`--applied STD-nn@version` (the drafted change landed), `--rejected
<REASON>` and `--covered 'STD-nn §Rn'` (a rule already says it).

A correction's quote stays in the built-in store and never reaches a canon
file. With a command backend, canon sends the quote in the item on `add`,
`draft` and `resolve`, but it still never reaches a canon file. `inbox draft`
and `amend --item` refuse a draft any of whose strings holds the item's quote,
case and spacing aside, as `item_quote_in_draft`.
Restate the rule in the draft in your own words.

```
open ─► drafted ─► applied (STD-nn@version)
   └──────────────► rejected (reason) | covered (STD-nn §Rn)
```

Applied needs a draft (`item_not_drafted`); rejected and covered work from
open or drafted; a resolved item never changes again (`item_closed`). An
unknown id is `item_not_found`.

Without a configured command backend, items live in the built-in data
directory SQLite store, `store.db`, local to the host. With `[inbox]` set, canon
reads and writes items through that command instead of `store.db`. With
`--json`, an item is `{"id", "canon", "kind", "rule", "repo",
"at", "text", "quote", "source", "state", "outcome", "draft", "filed",
"updated"}`: `id` is a string, `outcome` is an end state's `STD-nn@version`,
reason or `STD-nn §Rn`, `draft` the change, and the times RFC 3339 UTC. A
listing is `{"canon", "items", "bad"}`. A stored row the store's checks
refuse (written by hand or by another tool, including a `drafted` or
`applied` row with no draft) is a bad row: listed in `bad`
as `{"id", "reason"}` and as a warning, whatever the filter, and refused by
every command that names it (`item_bad`); the other items work as before.
`gap`, `inbox draft`, `inbox resolve`, `inbox import` and `amend --item`
are audited; `list` and `show` write nothing. The MCP tools are `gap`,
`inbox_list`, `inbox_show`, `inbox_draft` (the change inline as `change`),
`inbox_resolve` and `inbox_import`.

## Importing from scribe

`inbox import --from scribe [DIR]` files each active scribe `standard`
entry that no consumer has picked up yet, once, as a correction for
the canon DIR names (or `--canon`). The item's rule is `new`, its text the
entry's content, its quote the verbatim words the entry holds (scribe's
`quote` when it keeps a quoted turn apart from its statement, else, for
an entry the owner wrote, the content itself; never the `#scribe` line),
its source `scribe:<entry id>`, its repo the entry's project (none for
`global`) and its `at` `session:<id>`. An agent's entry with no quote is
skipped and reported, and is reported again on every import, as it is
never picked up: a correction carries the owner's words. An entry the
owner can still cancel is deferred, neither filed nor picked up, until
its cancel window has passed. With the default `--scribe-source cli`,
each filed entry's pickup is then noted directly on it, `scribe entry
pickup <id> --author canon`. With `--scribe-source relay`, each pickup
is instead queued as a note in `outbox/` for the relay to forward later,
so the source entry is not updated synchronously and no local scribe is
needed. An entry an item already holds the source of is not filed again,
only noted or queued, so an import that stopped between the two files
nothing twice. A pickup that cannot be noted or queued is a warning, and
the entry stays filed. A later import retries that pickup while the entry
is still in the listing it reads and not yet picked up: with
`--scribe-source cli`, an active entry with no pickup recorded in the
`scribe entry list` answer; with `--scribe-source relay`, an active entry
in the fresh relay list with no note in `outbox/` or `sent/`. A refusal
that persists is warned again by each import. An entry no longer active,
or already picked up, gets no retry and no warning. While the inbox holds
a bad row, whose source cannot be read, the import is refused
(`inbox_import_blocked`): it could file that row's entry again. Two
imports run at once can each file the same entry; run one at a time.

With the default `--scribe-source cli`, scribe runs as `--scribe-program`
(default `scribe`, found on `PATH`), with `--root=DIR` when
`--scribe-root` names its store, `--json` and no stdin,
under a 60 s deadline, with only `PATH`, `HOME` and `SCRIBE_ROOT` of the
environment. A scribe that fails, stalls or answers a cut or malformed
list is `scribe_failed` or `scribe_timeout`, and nothing is imported. A pickup
that runs past the deadline, is interrupted, exits by signal or returns no
readable JSON is reported in `unnoted` as `outcome unknown`, not as a failure:
scribe may have noted it. The next import lists the entry again only if it did
not, and notes it then.

With `--scribe-source relay`, `--scribe-root` must name the local relay spool.
Canon reads `relay.json` and `lists/standard.json` and queues pickup notes atomically
in `outbox/`. It skips active entries whose pickup is already in the list, `outbox/`,
or `sent/`. A queue write that links its note and then fails, when undoing that link also
fails, may leave the note in `outbox/`: that pickup is reported in `unnoted` as
`outcome unknown`, and the next import queues it again only if neither `outbox/` nor `sent/` holds it.
Any other queue failure is reported in `unnoted` as not noted and leaves no note.
A missing, unreadable, malformed or truncated relay list is refused as
`scribe_relay_unavailable` before any entry is filed. The same code covers an
unreadable manifest or pickup queue. A list whose `pulled_at` is more than ten minutes
before the current time is refused as `scribe_relay_stale`, its message naming its age
(`the snapshot is 3h 2m old, past the 10m limit`). Staleness is checked last, after the
manifest, pickup queue and list are read and validated, so a truncated, malformed or
wrong-tag list is refused as `scribe_relay_unavailable` even when it is also old. A stale
list means the relay has published no fresh one: its host being off is an expected state,
and a live relay whose list publishing has stalled gives the same result, which the timestamp
cannot tell apart. A caller can skip on that code where it cannot skip a broken spool.

With `--json` the import is `{"canon", "filed": [{"entry", "item",
"unnoted"}], "already": [{"entry", "id", "unnoted"}], "skipped":
[{"entry", "reason"}], "deferred": [{"entry", "until"}]}`. With the
built-in store, an imported correction's quote stays in the store; with a
command backend, canon sends it in the item's `add` request. In either case,
a draft holding it is refused (`item_quote_in_draft`).

## A command backend

A deployment can keep its items in a command instead of the built-in
store, named in the data directory's `config.toml`:

```toml
[inbox]
command = ["/usr/local/bin/my-inbox", "--queue", "canon"]
timeout = 30            # seconds per call [default: 30; 1 to 3600]
env = ["MY_INBOX_TOKEN"] # passed through beside PATH and HOME [default: none]
```

There is one backend per deployment: with `[inbox]` set, no item is read
from or written to `store.db`. A store that still holds unresolved items
is reported by `inbox list` and `status` as a warning, and is not moved.
The file is the operator's: canon never writes it, and refuses it (as it
refuses its store) when it is a link, another user's, or open to group or
others. One that does not parse, or an `[inbox]` with an empty command, a
timeout out of range or an env entry that is not a variable name, is
`host_config_invalid`.

The command is run with no shell: the argv as given, its own process
group, stdin the request, stdout capped at 16 MiB, a deadline, and an
environment of only `PATH`, `HOME` and the `env` names. canon owns every
rule: it checks each item and transition itself, and the command only
stores. Protocol 1 is one JSON request on stdin and one JSON answer on
stdout, exit 0:

| Request | Answer |
|---|---|
| `{"protocol": 1, "op": "add", "key": KEY, "item": ITEM}`, the item without its `id`, with its `filed` and `updated` | `{"item": ITEM}`, the item as sent with the id the command assigns |
| `{"protocol": 1, "op": "list"}` | `{"items": [ITEM, ...], "bad": [{"id", "reason"}]}`, every item, in any order (canon lists them lowest id first); `bad` may be left out |
| `{"protocol": 1, "op": "show", "id": ID}` | `{"item": ITEM}` |
| `{"protocol": 1, "op": "draft", "expect_state": STATE, "expect_updated": TIME, "item": ITEM}` | `{"item": ITEM}`, as stored |
| `{"protocol": 1, "op": "resolve", "expect_state": STATE, "expect_updated": TIME, "item": ITEM}` | `{"item": ITEM}`, as stored |

ITEM is an item as `inbox show --json` prints it. KEY is the add's idempotency
key: 64 hex digits, the SHA-256 of the item as sent, less its `filed` and
`updated`, and the same for a retry of the same filing. A command that may be retried after a lost reply must be
idempotent on `key`: when it already stored an item under the key, it answers
with that item and stores no second one. A command that ignores `key` may file
a duplicate when a retry follows a lost reply. ID is the id the
command assigned: a decimal, or a token of 1 to 64 letters, digits and
`.`, `_`, `:` or `-` (digits with a leading zero, or past 2^63 - 1, are a
token). `draft` and `resolve` replace the item, which canon has drafted
or resolved, only while it is still in `expect_state` and its `updated`
is still `expect_updated`; otherwise the command refuses with
`item_changed`. `expect_updated` is opaque: canon echoes the `updated`
string the command's `show` gave, byte for byte, and never re-formats
it. A command should give a value that changes on every write: an
RFC 3339 time to the second lets two writes in one second pass as one. An answer is checked against its request: a shown
item must have the id asked for, and a stored `draft` or `resolve` item the id, quote and
state sent; one that does not is `inbox_backend_failed`. An `add` answer must
carry the quote sent but may carry any state and the id the command assigned:
a retry answers with the item already stored under `key`, which another caller
may have drafted or resolved since. An `add` answer with another quote is an
`inbox_backend_outcome_unknown`.
A refusal is `{"error": {"code", "message"}}`, exit 0: `item_not_found`,
`item_closed`, `item_not_drafted` and `item_changed` (another writer
overtook `expect_state` or `expect_updated`) keep their meaning, and any other code is
`inbox_backend_refused`. A listed item the contract refuses is a bad row,
including a `drafted` or `applied` item whose `draft` is `null`; `show` and
`resolve` refuse the same item as `item_bad`, and no `resolve` call is sent.
A command that cannot start or exits with an explicit non-zero status is
`inbox_backend_failed`;
one stopped at its deadline is `inbox_backend_timeout`; each names the command.
For `add`, a request that may have stored the item has an unknown outcome when
the command is stopped at its deadline, is interrupted, exits by signal,
answers past the cap or answers what canon cannot read: that is
`inbox_backend_outcome_unknown`, not a failure. The item may or may not be
stored, so check `canon inbox list` before filing it again; a retry carries
the same `key`.
