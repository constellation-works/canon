---
type: guide
reader: Maintainers, reviewers and agents filing canon feedback, triaging inbox items, importing Scribe corrections or configuring a command backend.
question: How do you file, draft, resolve and import canon inbox items, and how do you configure a command backend?
summary: Command reference for canon gap, canon inbox, importing corrections from Scribe and configuring a command backend.
created_date: 2026-12-10
updated_date: 2027-01-01
---

# Inbox

Use `canon gap` and `canon inbox` to record gaps, misses, and owner corrections for a canon, attach drafted amendments, import entries from Scribe, or store items in a command backend instead of the built-in SQLite database.

## Contents

- [Filing and managing items](#filing-and-managing-items)
- [Redaction and quote isolation](#redaction-and-quote-isolation)
- [Importing from scribe](#importing-from-scribe)
- [A command backend](#a-command-backend)
- [Storage, output and refusal codes](#storage-output-and-refusal-codes)

## Filing and managing items

```sh
canon gap --rule 'STD-01@1 §R2' --text 'the rule says nothing of size' --at src/lib.rs:7
canon inbox list --all
canon inbox draft 5 --input change.json
canon inbox resolve 5 --rejected 'review covers it'
```

The inbox is the single record of what a canon should learn. Filing an item never licenses working around a rule: until the item is resolved, follow the rule or record a deviation.

### Item kinds

| Kind | Flag on `canon gap` | Meaning |
|---|---|---|
| `gap` | Default (no kind flag) | No rule covers a case, or a rule proved wrong, ambiguous, or impractical. |
| `miss` | `--miss` | A rule was violated and the change had not been pointed at it. |
| `correction` | `--correction` | The owner said something that amounts to a rule (requires `--quote` and `--source`). |

### Filing with `canon gap`

Run `canon gap [DIR] --rule <RULE> --text <TEXT>` to file an item.

| Flag | Meaning | Rules and defaults |
|---|---|---|
| `--rule <RULE>` | Rule reference: `STD-nn@version §Rn` (`Rn` without `§` also parses), `STD-nn@version new` (a rule the standard lacks), or `new` (no standard fits). | Required. A `--miss` must name a specific rule (`STD-nn@version §Rn`), not `new`. |
| `--text <TEXT>` | What happened: the case no rule covers, or how the rule failed. | Required; non-blank, at most 8,000 characters. |
| `--miss`, `--correction` | Select item kind instead of `gap`. | Passing both is `invalid_input` on CLI and MCP alike. |
| `--quote <TEXT>`, `--source <WHERE>` | The owner's verbatim words (at most 8,000 characters) and where they were said (single line, at most 500 characters). | Required together for `--correction`; refused on `gap` or `miss` (`invalid_input`). |
| `--repo <NAME>` | Repository where the item surfaced (single line, at most 500 characters). | Defaults to `DIR`'s directory name when `DIR` is a git checkout root. |
| `--at <WHERE>` | Place in that repository: a task, a PR, or `file:line`. | Optional single line, at most 500 characters, no control characters. |
| `--canon <NAME>` | Target canon name (single line, at most 500 characters). | Overrides `DIR` lookup (see below). |

### How `DIR` resolves the canon name

When `--canon <NAME>` is omitted, `gap`, `inbox list`, and `inbox import` look up the canon name from `DIR` (default `.`) before opening the inbox backend.

They read `[canon] name` from `canon.toml`, or for an adopter, the canon named in its `canon.lock`. Both format 1 and format 2 declarations and adopter locks are accepted; any unsupported format is refused as `format_unsupported`.

Passing `--canon <NAME>` skips declaration and lock lookup. If neither `--canon` nor `DIR` names a canon, `gap` and `inbox import` fail with `canon_unknown`, while `inbox list` lists every canon.

Invalid `canon.toml` files fail closed with `canon lint`'s code (`config_invalid` or `format_unsupported`), and invalid `canon.lock` files fail with `lock_invalid` or `format_unsupported` on `gap`, `inbox list`, and `inbox import` alike.

### Listing, drafting and resolving

```
open ─► drafted ─► applied (STD-nn@version)
   └──────────────► rejected (reason) | covered (STD-nn §Rn)
```

| Command | What it does | Notes |
|---|---|---|
| `canon inbox list [DIR]` | Lists open and drafted items for `DIR`'s canon (or all canons if `DIR` names none). | Filters: `--canon`, `--kind`, `--state`, `--all` (adds resolved items). Writes nothing. |
| `canon inbox show <ID>` | Shows one item regardless of its canon. | Writes nothing. |
| `canon inbox draft <ID> --input <FILE>` | Attaches an [amend](amend.md) JSON change to an open or drafted item (`-` reads stdin). | Checked like `amend` before reading any canon. Can be re-drafted until resolved. |
| `canon inbox resolve <ID>` | Records an end state: `--applied STD-nn@version` (the version the drafted change landed as), `--rejected <REASON>`, or `--covered 'STD-nn §Rn'`. | Pass exactly one outcome flag. |

`--applied` requires a drafted item (`item_not_drafted`). `--rejected` and `--covered` work from `open` or `drafted`. A resolved item never changes again (`item_closed`), and an unknown id is `item_not_found`.

Use `canon amend --item <ID>` to apply a drafted item to its canon ([Amend](amend.md)); the item stays `drafted` until you run `canon inbox resolve <ID> --applied`.

`gap`, `inbox draft`, `inbox resolve`, `inbox import`, and `amend --item` are audited; `inbox list` and `inbox show` write nothing. The MCP tools are `gap`, `inbox_list`, `inbox_show`, `inbox_draft` (taking `change` inline), `inbox_resolve`, and `inbox_import`.

## Redaction and quote isolation

Before an item is stored or sent to a command backend, every free-text field passes one redactor: `canon`, `text`, `quote`, `source`, `repo`, `at`, a rejection's `reason`, and every string in `draft`. `amend --item` redacts a stored draft again before writing it into the canon. Captured stderr from configured inbox backends and local Scribe calls passes through the same redactor before appearing in an error message or being written to diagnostic storage.

The redactor replaces matched secrets with `***`:

| Secret source | Matching rule |
|---|---|
| Credential environment variables | Live values of known credential variables (such as `GITHUB_TOKEN`, `GH_TOKEN`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, and AWS credentials). Values under 8 characters, common words such as `credential`, or matches glued inside a longer word are left alone. |
| `Authorization` header | The token in the header's value, in any letter case and also as `Proxy-Authorization` ([which tokens](#tokens-in-an-authorization-header)) |
| `Bearer` tokens elsewhere | After `Bearer` (any letter case) and one or more spaces or tabs, a token is masked when it has at least 8 characters and holds a digit. |
| Provider key shapes | Whole tokens matching shapes such as `ghp_`, `github_pat_`, `sk-ant-`, and `AKIA`. |

A token is a run of ASCII letters, digits and `._~+/=-`, so `[REDACTED]` or `<token>` is left alone. A 1- or 2-character token becomes `*` or `**`, so masking never makes a field longer.

A secret stored under an unlisted variable name is masked only if it matches a known shape or stands in one of the places above, so never file secrets in inbox text.

A correction's `quote` stays in the built-in store. With a command backend, `canon` sends the quote in the item on `add`, `draft`, and `resolve`. In both cases `draft` is the only item field `amend --item` writes from, so a draft is the only way `canon` could carry the quote into a canon file.

Both `inbox draft` and `amend --item` refuse any draft whose strings hold the item's quote, ignoring case and whitespace runs, with `item_quote_in_draft`. Restate the rule in your own words. The guard looks for the whole quote within one string at a time: part of the quote, a rewording, or a quote split across two strings passes it.

### Tokens in an `Authorization` header

A token is masked whatever quotes, spaces, `:`, `=`, line breaks or repeated scheme words stand between the header's name and the token. The name is followed by `:` or `=`, or by a comma when it is quoted, and the value starts with `Bearer`, `Basic`, `Token` or `ApiKey`.

- **After `Bearer`,** any token is masked.
- **After another scheme, a comma, a blank line or a line break with no indent after it** (on either side of the scheme word), a token is masked only when it has at least 8 characters and holds a digit or a capital after its first letter, so prose stays readable.
- **The name of a header on the next line,** such as `User-Agent:`, stays readable too, unless it holds a digit.

## Importing from scribe

`canon inbox import --from scribe [DIR]` files each active Scribe `standard` entry that no consumer has picked up yet, once, as a `correction` for the canon `DIR` names (or `--canon`).

Each imported item is mapped as follows:

| Item field | Value from Scribe entry |
|---|---|
| `rule` | `new` |
| `text` | Entry's `content` |
| `quote` | Entry's `quote` when kept apart from its statement; else `content` for an owner-written entry (never the `#scribe` line) |
| `source` | `scribe:<entry id>` |
| `repo` | Entry's `project` (unset for `global`) |
| `at` | `session:<id>` from the citation, or from the sole related session when the entry has an explicit quote; unset when absent or ambiguous |

### Skipped, deferred and retried entries

- **Skipped:** an agent or non-owner entry with no quote, an approved assistant claim (`author.kind == "agent"` and `author.name == "assistant"`), an entry whose fields fail inbox validation, or an entry whose `add` a command backend refuses is skipped and reported with its reason; the import reads the next one. Because it is never picked up, a later import reads it again.
- **Deferred:** an entry not yet filed that the owner can still cancel (or one whose cancel window status is missing) is neither filed nor picked up until its cancel window passes.
- **Already filed:** an entry whose `scribe:<entry id>` source is already in the inbox is not filed again; only its pickup is noted or queued, so an interrupted import never files duplicates.

If a pickup cannot be noted or queued, `canon` emits a warning and keeps the filed item. A later import retries the pickup while the entry stays active and unpicked up:

- With `--scribe-source cli`: still active with no pickup in `scribe entry list`.
- With `--scribe-source relay`: still active in the fresh relay list with no note in `outbox/` or `sent/`.

A persistent refusal warns again on each import; entries that become inactive or picked up get no retry and no warning.

### A failed store or backend

A refusal is the backend's `{"error": ...}` answer to an `add`, whatever its code, and skips that entry only. Any other failure to file an entry stops the import at that entry: the built-in store fails or has no id left, or the backend `add` fails (`inbox_backend_failed`) or has an unknown outcome (`inbox_backend_outcome_unknown`, which covers a deadline). No later entry is read.

A stopped import still prints what it did before (`filed`, `already`, `skipped`, `deferred`, `bad`) and names the entry in `stopped`, then exits non-zero with the failure's code. The error names that entry and counts the entries filed. The MCP tool `inbox_import` returns the same payload as a result, so check its `stopped`.

The stopped entry is in neither `filed` nor `skipped`, and its pickup is not noted. With `inbox_backend_outcome_unknown` the backend may have stored its item. A later import finds a stored item by its source and does not file it again.

A failure before the import takes up its first entry (reading Scribe, opening or listing the inbox, or a [bad row](#bad-rows)) files nothing and prints only the error.

### Bad rows

While the inbox holds a bad row, its source cannot be read, so import refuses before filing anything with `inbox_import_blocked`. The one exception is a [closed gap](#closed-gaps), which the import passes over and reports. Do not run two imports concurrently: they can each file the same entry.

#### Closed gaps

A command backend can keep its own record of an item, and someone can close that record without going through `canon`. The item then still says `open`, so the backend reports it as a bad row, and may add the item it read as `closed_item` (see [Protocol 1](#process-isolation-and-protocol-1)).

`inbox import` passes over a bad row only when its `closed_item` passes every item check, has the row's `id`, is a `gap`, and has no `quote` or `source`. No Scribe entry can have been filed as such an item, so nothing is filed twice. Every other bad row still refuses the import, including a closed `miss` or `correction`. The built-in store has no closed gaps: each of its bad rows refuses the import.

A closed gap stays a bad row everywhere else:

- `inbox import` lists it in `bad` and warns `inbox row <id> is bad: <reason>`.
- `inbox list` shows it in `bad` with the same warning, never in `items`, whatever the filter. `status` counts it in `bad`.
- With the Orbit adapter, `inbox show`, `inbox draft`, `inbox resolve` and `amend --item` refuse it.

It needs no action for imports to run. To clear it, repair the backend's record, then record the outcome with `canon inbox resolve <ID>`. The [adapter's README](../../plugin/.orbit-plugin/README.md#a-friction-closed-in-orbit) gives the steps for the Orbit backend.

### Local Scribe CLI mode (`--scribe-source cli`)

With the default `--scribe-source cli`, `canon` runs `--scribe-program` (default `scribe`; found on `PATH` unless the value is a path) with `--root=DIR` when `--scribe-root` is given, `--json`, no stdin, a 60-second deadline, and only `PATH`, `HOME`, and `SCRIBE_ROOT` in its environment.

Each filed entry's pickup is noted directly with `scribe entry pickup <id> --author canon`.

If listing fails, times out, or returns a truncated or malformed answer, import fails with `scribe_failed` or `scribe_timeout` and files nothing.

If a pickup times out, is interrupted, exits by signal, answers with more than 16 MiB, or returns unreadable JSON, it is reported in `unnoted` as `outcome unknown` rather than a failure: Scribe may have noted it, and the next import lists it again only if Scribe did not.

Truncated or overflowing Scribe stderr follows the same redaction, durable capture, and retention rules as command backends (see [Backend and Scribe diagnostics](#backend-and-scribe-diagnostics)).

### Relay spool mode (`--scribe-source relay`)

With `--scribe-source relay`, `--scribe-root` is required and must name the local relay spool. No local `scribe` binary is needed.

`canon` reads `relay.json`, `outbox/`, `sent/`, and `lists/standard.json`, skips entries whose pickup is already in the list, `outbox/`, or `sent/`, and queues new pickup notes atomically in `outbox/` for the relay to forward asynchronously.

If queuing links a note, a later step fails, and the cleanup fails too (removing the note or its temporary file, or syncing the directory), the note may remain in `outbox/`: that pickup is reported in `unnoted` as `outcome unknown`, and the next import queues it again only if neither `outbox/` nor `sent/` holds it. Any other queue error leaves no note and reports it as not noted.

A missing, unreadable, malformed, wrong-tag, wrong-format, or truncated list or manifest, or an unreadable or malformed pickup queue, fails with `scribe_relay_unavailable` before any entry is filed. A missing `outbox/` or `sent/` is not an error: it reads as empty.

A list whose `pulled_at` is more than 10 minutes old fails with `scribe_relay_stale`, naming its age (for example, `the snapshot is 3h 2m old, past the 10m limit`). Staleness is checked last, after reading and validating the manifest, queue, and list, so a broken old list still reports `scribe_relay_unavailable`.

A stale list means the relay has published no fresh snapshot—either its host is off (an expected state) or list publishing stalled, which the timestamp cannot distinguish. Callers can skip on `scribe_relay_stale` where they cannot skip a broken spool.

### Import JSON output

With `--json`, `inbox import` returns:

`{"canon", "filed": [{"entry", "item", "unnoted"}], "already": [{"entry", "id", "unnoted"}], "skipped": [{"entry", "reason"}], "deferred": [{"entry", "until"}], "bad": [{"id", "reason"}], "stopped": {"entry", "code", "reason"}}`

`stopped` is `null` unless the import [stopped part-way](#a-failed-store-or-backend).

`bad` holds the [closed gaps](#closed-gaps) the import passed over, and is empty when there are none.

With the built-in store, an imported correction's quote stays local; with a command backend, `canon` sends it in the `add` request. In either case, a draft holding it is refused (`item_quote_in_draft`).

## A command backend

To keep inbox items outside `store.db`, configure `[inbox]` in the data directory's `config.toml`:

```toml
[inbox]
command = ["/usr/local/bin/my-inbox", "--queue", "canon"]
timeout = 30            # seconds per call [default: 30; 1 to 3600]
env = ["MY_INBOX_TOKEN"] # passed through beside PATH and HOME [default: none]
```

There is one backend per deployment: once `[inbox]` is set, items are filed, listed and changed only through the command. `canon` still reads `store.db` to count unresolved items left there; `inbox list` and `status` warn about them and leave them unmoved.

`config.toml` is the operator's file: `canon` never writes it, caps reads at 64 KiB, and refuses it if it is a symbolic link, owned by another user, or open to group or others. A file that fails to parse, contains unknown keys, has an empty `command`, has `timeout` outside 1 to 3600, or has an invalid variable name in `env` fails with `host_config_invalid`.

### Process isolation and protocol 1

`canon` runs the command with no shell, the given argv, its own process group, the JSON request on stdin, stdout capped at 16 MiB, the configured deadline, and an environment holding only `PATH`, `HOME`, and the names in `env`.

`canon` owns every inbox rule and state transition; the backend only stores. Protocol 1 exchanges one JSON request on stdin for one JSON answer on stdout with exit 0:

| Request | Answer |
|---|---|
| `{"protocol": 1, "op": "add", "key": KEY, "item": ITEM}` (`ITEM` without `id`, with `filed` and `updated`) | `{"item": ITEM}`, the stored item with the id the command assigned |
| `{"protocol": 1, "op": "list"}` | `{"items": [ITEM, ...], "bad": [{"id", "reason", "closed_item"}]}` in any order (`canon` sorts lowest id first); `bad` and `closed_item` optional |
| `{"protocol": 1, "op": "show", "id": ID}` | `{"item": ITEM}` |
| `{"protocol": 1, "op": "draft", "expect_state": STATE, "expect_updated": TIME, "item": ITEM}` | `{"item": ITEM}`, as stored |
| `{"protocol": 1, "op": "resolve", "expect_state": STATE, "expect_updated": TIME, "item": ITEM}` | `{"item": ITEM}`, as stored |

### Protocol rules: `ITEM`, `KEY`, `ID` and optimistic locking

- **`ITEM`:** matches `canon inbox show --json`.
- **`KEY`:** 64 hex digits, the SHA-256 of the sent `ITEM` without `id`, `filed`, or `updated`. Retries of the same filing send the same `KEY`. A backend that may be retried after a lost reply should be idempotent on `key`, returning the existing item instead of creating a duplicate.
- **`ID`:** a positive decimal up to `2^63 - 1`, or a token of 1 to 64 ASCII letters, digits, `.`, `_`, `:`, or `-`, not starting with `-`. Digits with a leading zero, `0`, or numbers past `2^63 - 1` are tokens.
- **`closed_item`:** the `ITEM`, `id` included, of a bad row whose own record in the backend is closed. Send it only when the item reads without ambiguity; otherwise leave it out, and the row blocks imports.
- **`closed_item` use:** `canon` uses it only to decide whether an import may pass over the row ([Closed gaps](#closed-gaps)). A `canon` without this field refuses a `list` answer that carries it as `inbox_backend_failed`, so upgrade `canon` before or with the backend.
- **`expect_state` and `expect_updated`:** `draft` and `resolve` must replace the item only if its state and `updated` still match; otherwise refuse with `item_changed`. `expect_updated` is opaque—`canon` echoes `show`'s `updated` string byte for byte. Backends should change `updated` on every write (1-second timestamps let two writes in one second collide).

### Answer validation and backend errors

`canon` checks every backend answer against its request:

- `show` must return the requested `id`.
- `draft` and `resolve` must return the sent `id`, `quote`/`source`, and `state`; mismatch is `inbox_backend_failed`.
- `add` must return the sent `quote`/`source` (any `id` and any `state` are accepted, because a retried `key` may already have been drafted or resolved). A mismatched quote/source on `add` is `inbox_backend_outcome_unknown`.

A backend signals a refusal by returning `{"error": {"code", "message"}}` with exit 0. The codes `item_not_found`, `item_closed`, `item_not_drafted`, and `item_changed` keep their meaning; any other error code becomes `inbox_backend_refused`.

A listed item that fails `canon`'s contract (including a `drafted` or `applied` item with `draft: null`) becomes a bad row. `show`, `draft`, `resolve`, and `amend --item` refuse it as `item_bad` without sending a write call.

For `list`, `show`, `draft`, and `resolve`, a command that cannot start, exits non-zero or by a signal, is interrupted, or returns malformed or oversized output is `inbox_backend_failed`; hitting the deadline is `inbox_backend_timeout`. Every backend error names the command.

For `add`, inability to start or an explicit non-zero exit is `inbox_backend_failed`. Hitting the deadline, interruption, exit by signal, exceeding the 16 MiB cap, or an unreadable answer is `inbox_backend_outcome_unknown`: the item may or may not be stored, so check `canon inbox list` before retrying with the same `key`.

### Backend and Scribe diagnostics

Both configured `[inbox]` command backends and local Scribe CLI calls drain stdout and stderr concurrently under the supervisor: stdout is capped at 16 MiB (stopping the child on overflow), and stderr is capped at 64 KiB (draining and discarding bytes beyond 64 KiB).

What `canon` saves depends on the command that made the call:

- **A command that writes** (`gap`, `inbox draft`, `inbox resolve`, `inbox import`, `amend --item`) saves the stderr it shortens, including from the backend reads it makes along the way.
- **A command that only reads** (`inbox list`, `inbox show`, `status`, and their MCP tools) saves no diagnostic. It creates, changes and locks nothing in the data directory, on failure too, and works when that directory is read-only (STD-01 R31). To see the whole output, run the backend command yourself.

When a command exits non-zero or ends by signal:

- **Decoding and redaction:** Captured stderr is decoded lossily as UTF-8 (replacing invalid byte sequences with U+FFFD) and passed through canon's single redactor before shortening or persistence, masking live `SECRET_VARS` values, `Authorization` header credentials, standalone `Bearer` tokens, and provider key shapes while keeping ordinary words and identifier substrings.
- **Short single-line stderr:** Empty stderr or a complete single non-empty line up to 256 characters (with no capture overflow or incomplete pipe) is returned inline without a truncation marker and writes no diagnostic file.
- **Shortened, overflowing, or incomplete stderr:** `canon` keeps a bounded first-line preview (at most 256 characters) and appends an explicit marker ([below](#shortened-stderr)). `status` reports only the error's code.
- **Retrieval and permissions:** Saved diagnostics are written atomically to `<root>/diagnostics/<YYYYMMDD>T<HHMMSS>-<nanos>Z-<source>-<pid>-<seq>.log` (where `<source>` is `inbox-backend` or `scribe`), with `0700` directory and `0600` file permissions verified through `cw-fs`.
- **File contents:** Each file opens with capture metadata (`source`, `program`, `outcome`, `captured_bytes`, `capture_cap_bytes`, `capture_overflow`, `capture_complete`, and an explicit cap-overflow note when bytes beyond 64 KiB were discarded). The entire redacted capture within the 64 KiB cap follows.
- **Unsafe destinations and persistence failures:** Symlinks, non-directories, foreign owners, unsafe ancestors, or group/world-accessible modes on `<root>` or `<root>/diagnostics` are refused without writing. If saving fails, `canon` preserves the original command failure and error code and reports the persistence failure inline without claiming a saved copy.
- **Retention:** `canon` keeps the 20 newest files it recorded and never removes one it did not record ([below](#retention-of-saved-diagnostics)).

#### Shortened stderr

The marker is added when stderr has multiple non-empty lines, has a first line longer than 256 characters, exceeds the 64 KiB capture cap, or ends before EOF. It distinguishes display shortening from 64 KiB capture overflow.

- From a command that writes, the marker names the saved file path for retrieval and never implies bytes beyond the 64 KiB capture cap were saved.
- From a command that only reads, it says `the rest was not saved because this command only reads` and names no saved path.

#### Retention of saved diagnostics

Writes are serialized on `<root>/.diagnostics.lock`. Each save is recorded with its SHA-256 in `<root>/.diagnostics.manifest`.

After each save, `canon` removes the oldest recorded files whose contents still match their record, in order, until the record is back to 20 files. A recorded file it cannot verify or remove stays in the record, and retention moves on to the next-oldest file, which can be among the 20 newest saves. The file just saved is never removed, even after a clock rollback.

Each removal renames the file to `<name>.log.pruning` in the same directory, checks it there, and only then deletes it. The next save finishes a removal that was interrupted.

#### Files `canon` keeps

- **A file it did not record** is never removed, even one with a diagnostic name.
- **A recorded file edited or replaced since it was saved** is never removed either, even while retention is removing it; it leaves the record. It keeps its name, unless another file took that name meanwhile: then it stays as `<name>.log.pruning`, and the report gives that path.
- **Every file** is kept when the record cannot be read.

`canon` cannot keep three things ([why](../design/0-canon/4_decisions.md#pruning-an-old-diagnostic-trusts-its-private-name)), and it does not report these losses:

- a write by a program that still holds the file open after `canon` has deleted it;
- an edit made during the removal, if `canon` crashes after the delete and before it writes that edit back;
- a file that another program puts at `<name>.log.pruning` during the removal.

#### What retention reports

A report comes after the saved path as `retention: …` (one line of at most 256 characters), beside the command's own failure. It covers a recorded file that changed since `canon` saved it, and any failure to verify or remove a recorded file, to read or update the record, or to list the directory.

Retention checks a recorded file, and reports it if it changed, only when its oldest-first walk reaches that file. The walk goes past a recorded file it cannot verify or remove, so a file among the 20 newest saves is checked only then: removed if unchanged, or reported and dropped from the record if changed. Otherwise, a changed file among the 20 newest is neither checked nor reported.

Unrecorded files are reported only as one count of the files with a diagnostic name that `canon` did not record and kept. An unrecorded file without a diagnostic name, such as `notes.txt` in `<root>/diagnostics/`, is kept silently and never reported.

## Storage, output and refusal codes

Without `[inbox]` in `config.toml`, items live in `store.db` inside the data directory, local to the host. The built-in store gives a new item the id after the highest one stored, starting at `1`. `canon` deletes no item, so it gives no id twice, but removing the highest row by hand frees its id; command backends assign their own decimal or token ids.

### JSON shapes and bad rows

With `--json`, one item is:

`{"id", "canon", "kind", "rule", "repo", "at", "text", "quote", "source", "state", "outcome", "draft", "filed", "updated"}`

- `id` is always a string.
- `outcome` is an end state's `STD-nn@version`, rejection reason, or `STD-nn §Rn` (`null` while open or drafted).
- `draft` is the attached change object (`null` when none).
- `filed` and `updated` are RFC 3339 UTC timestamps. A stored row or a command backend's item may carry any offset from UTC; `canon` reads it as the same instant in UTC.
- A time whose UTC year is outside 0 to 9999 (such as `9999-12-31T23:59:59-01:00`, year 10000 in UTC) is not a valid time: its row is a bad row, and the bad-row reason names the field.

A listing (`inbox list --json`) is `{"canon", "items", "bad"}`.

A stored row that fails contract checks (such as one edited by hand, or a `drafted` or `applied` row with no draft) is isolated as a **bad row**: listed in `bad` as `{"id", "reason"}` and warned regardless of filters, and refused as `item_bad` by every command that names it while other items keep working. The exception is `inbox import`, which refuses while any row is bad, apart from [closed gaps](#closed-gaps).

### Refusal codes

| Code | Cause |
|---|---|
| `invalid_input` | Bad flags or field values (`--miss` with `--correction`, missing or unexpected `--quote`/`--source`, `new` on a miss, blank or over-long field, invalid rule/pin/cite). |
| `canon_unknown` | Neither `--canon` nor `DIR` names a canon (`gap`, `inbox import`). |
| `config_invalid`, `lock_invalid`, `format_unsupported` | Unreadable or unsupported `canon.toml` or `canon.lock` in `DIR`. |
| `path_not_directory` | `DIR`, or for an adopter a directory on the way to its `canon.lock`, is a file (`gap`, `inbox list`, `inbox import`). |
| `item_not_found` | No item has the given id. |
| `item_bad` | The named item's stored row fails contract validation. |
| `item_not_drafted` | `--applied` or `amend --item` used on an item with no draft. |
| `item_closed` | Attempt to draft, resolve, or apply an already resolved item; or a command backend refusing a keyed `add` for an item closed in its own record (`inbox import` lists that entry in `skipped` instead of failing). |
| `item_quote_in_draft` | A draft contains the correction's quote (case and spacing ignored). |
| `item_other_canon` | `amend --item` run in a canon other than the item's canon. |
| `item_id_exhausted` | Built-in store reached the maximum decimal id (`2^63 - 1`). |
| `inbox_import_blocked` | Inbox contains one or more bad rows other than [closed gaps](#closed-gaps), so import cannot check existing sources. |
| `scribe_failed`, `scribe_timeout` | Local `scribe` failed, returned malformed/truncated JSON, or exceeded its 60-second deadline. |
| `scribe_relay_unavailable` | Relay manifest or list is missing, unreadable, malformed, wrong-tag, wrong-format, or truncated, or a pickup queue is unreadable or malformed. |
| `scribe_relay_stale` | Valid relay list is older than 10 minutes. |
| `host_config_invalid` | Data directory `config.toml` failed parsing or `[inbox]` validation. |
| `item_changed` | Command backend refused `draft` or `resolve` because `expect_state` or `expect_updated` changed. |
| `inbox_backend_refused` | Command backend returned an unrecognized error code. On `inbox import`, a refused `add` is listed in `skipped` and does not fail the command. |
| `inbox_backend_failed` | Command backend failed to start or exited non-zero; on `list`, `show`, `draft`, or `resolve` also ended by a signal, was interrupted, or returned an invalid answer. |
| `inbox_backend_timeout` | Command backend exceeded `[inbox] timeout` (on `list`, `show`, `draft`, or `resolve`). |
| `inbox_backend_outcome_unknown` | Command backend `add` timed out, was interrupted or signaled, answered more than 16 MiB, returned unreadable output, or echoed another quote or source. |

`inbox draft` can also refuse a change with the codes [`amend`](amend.md) gives its shape, such as `rule_incomplete`.
