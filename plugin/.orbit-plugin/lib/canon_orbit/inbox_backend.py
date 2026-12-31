"""canon's inbox backend command, protocol 1: each inbox item kept as an Orbit friction.

canon runs `bin/canon-orbit inbox-backend` with one JSON request on stdin and reads one JSON answer
on stdout (docs/reference/inbox.md, "A command backend"). canon owns every rule, the quote guard included;
this command only stores. An item is one friction: a readable title and body, and the item itself
in a fenced JSON block after a marker line. Its id is the friction's canonical id (`FR-NNNN`),
a token canon accepts. `draft` and `resolve` replace the block only while the stored item is
still in `expect_state` with `updated` equal to `expect_updated`; otherwise `item_changed`.

Plugin callbacks bind `orbit.search` to the calling workspace even when the legacy
`CANON_ORBIT_INBOX_SCOPE` is `shared`. The
compare-and-write is guarded by a lock on this host only: two hosts writing one item in the same
moment can both pass the compare, a limit the friction store sets.

`add` carries canon's idempotency `key`. `orbit.friction` has no such field, so the key is kept in
the friction's body, on the line before the marker, and an `add` first looks for a friction that
holds the key (under the same host lock) and answers with the first one stored instead of filing a
second. A request without a key, and a friction stored without one, stay readable and supported.

A friction someone resolved in Orbit with notes after its item block is a bad row, never an item:
what the block says is no longer true. When nothing in it is ambiguous (`parse_annotated`), the row
also carries the item as `closed_item`, and canon decides whether an import may pass over it.
"""

import fcntl
import json
import os
import re
import sys
import tempfile

from .errors import ToolError
from .orbit_cli import Orbit

PROTOCOL = 1
MARKER = "canoninbox v1"
QUERY = "canoninbox"
TITLE_LIMIT = 120
TAG = "standards"
FALLBACK_TAG = "docs"
SEARCH_LIMIT = 1000
STATUS = {"open": "open", "drafted": "triaged", "applied": "resolved", "rejected": "resolved",
          "covered": "resolved"}
RESOLVED = "resolved"
# How canon names a scribe entry in an item's `source`.
SCRIBE_SOURCE = "scribe:"
# The authoritative block ends the body, and `body` writes it after the text, which may quote a
# marker-like fence. So a match may not have a later marker block after it.
KEY_LABEL = "Add key: "
_KEY = re.compile(r"^[0-9a-f]{64}\Z")
_ITEM_ID = re.compile(r"[A-Za-z0-9._:][A-Za-z0-9._:-]{0,63}")
_BLOCK = re.compile(r"^(?:" + re.escape(KEY_LABEL) + r"([0-9a-f]{64})\n)?" + re.escape(MARKER)
                    + r"\n```json\n(?!.*^" + re.escape(MARKER) + r"\n```json\n)(.*)\n```\s*\Z",
                    re.S | re.M)
# A one-line block that text follows; `parse_annotated` says when it is trusted.
_ANNOTATED = re.compile(r"^(?:" + re.escape(KEY_LABEL) + r"([0-9a-f]{64})\n)?" + re.escape(MARKER)
                        + r"\n```json\n(.*)\n```\n", re.M)
UNREAD = "the friction's item block does not read"


def main():
    """Read one request, answer it, exit 0; a failed callback exits 1 so canon names it."""
    try:
        request = json.load(sys.stdin)
        if not isinstance(request, dict) or request.get("protocol") != PROTOCOL:
            raise ToolError("protocol_unsupported", "this backend speaks inbox protocol 1")
        answer = Backend(Orbit(os.getcwd())).handle(request)
    except ToolError as error:
        if error.code.startswith("orbit_") or error.code.startswith("program_"):
            print("canon-orbit inbox-backend: %s: %s" % (error.code, error.message),
                  file=sys.stderr)
            return 1
        answer = {"error": {"code": error.code, "message": error.message}}
    except ValueError as error:
        print("canon-orbit inbox-backend: the request is not JSON: %s" % error, file=sys.stderr)
        return 1
    json.dump(answer, sys.stdout)
    sys.stdout.write("\n")
    return 0


class Backend:
    """The five operations over `orbit.friction` and `orbit.search`."""

    def __init__(self, orbit, scope=None):
        self.orbit = orbit
        self.scope = scope or os.environ.get("CANON_ORBIT_INBOX_SCOPE") or "shared"

    def handle(self, request):
        op = request.get("op")
        if op == "add":
            return {"item": self.add(_item(request), _key(request.get("key")))}
        if op == "list":
            items, bad = self.list()
            return {"items": items, "bad": bad}
        if op == "show":
            return {"item": self.show(_id(request.get("id")))}
        if op in ("draft", "resolve"):
            with _lock():
                return {"item": self.replace(request, op)}
        raise ToolError("op_unknown", "inbox protocol 1 has no op %r" % op)

    def add(self, item, key=None):
        """File the item, or answer with the one already stored under `key`.

        A keyed add reads before it writes, under this host's lock, so a retry after a lost reply
        (or a second caller on this host) finds the first friction. Two hosts filing one key in the
        same moment can both write, the limit the friction store sets.
        """
        if key is None:
            return self._file(item, None)
        with _lock():
            keyed = [found for found in self._entries() if found["key"] == key]
            for found in keyed:
                if found["item"] is not None:
                    return dict(found["item"], id=found["id"])
            if keyed:
                # Answering with its item would present it as open; filing would duplicate it.
                raise ToolError("item_closed", "friction %s already holds this item: %s"
                                % (keyed[0]["id"], keyed[0]["reason"]))
            return self._file(item, key)

    def _file(self, item, key):
        stored = {key_: value for key_, value in item.items() if key_ != "id"}
        payload = {"action": "add", "title": title(stored), "body": body(stored, key),
                   "tags": [TAG]}
        try:
            created = self.orbit.call("orbit.friction", payload)
        except ToolError as error:
            if "tag" not in json.dumps(error.detail or {}).lower():
                raise
            created = self.orbit.call("orbit.friction", dict(payload, tags=[FALLBACK_TAG]))
        record = created.get("record") if isinstance(created.get("record"), dict) else created
        friction_id = record.get("canonical_id") or record.get("id")
        if not friction_id:
            raise ToolError("orbit_callback_failed", "orbit.friction add answered without an id")
        return dict(stored, id=friction_id)

    def _entries(self):
        """Each friction this backend stored, lowest id first.

        `item` is None for a bad row, and `reason` then says why. A bad row has a `closed_item`,
        and a `key` if it was filed with one, only when `parse_annotated` reads it.
        """
        query = {"kind": "friction", "query": QUERY, "all": True, "limit": SEARCH_LIMIT}
        if self.scope == "shared":
            query["scope"] = "shared"
        found = self.orbit.call("orbit.search", query)
        entries, seen = [], set()
        for result in found.get("results") or ():
            record, text = hit(result)
            if record is None or MARKER not in text:
                continue
            friction_id = record.get("canonical_id") or record.get("id")
            if not friction_id or friction_id in seen:
                continue
            seen.add(friction_id)
            item, key = parse_keyed(text)
            closed, reason = None, None
            if item is None:
                reason = UNREAD
                if record.get("status") == RESOLVED:
                    closed, key = parse_annotated(text)
                if closed is not None:
                    reason = ("the friction is resolved in Orbit and notes follow its item block, "
                              "which says %s" % closed["state"])
            entries.append({"id": friction_id, "item": item, "key": key, "closed_item": closed,
                            "reason": reason})
        return sorted(entries, key=lambda entry: _order(entry["id"]))

    def list(self):
        """Every item this backend stored, and a bad row for each friction that is not one."""
        items, bad = [], []
        for entry in self._entries():
            if entry["item"] is None:
                row = {"id": entry["id"], "reason": entry["reason"]}
                if entry["closed_item"] is not None:
                    row["closed_item"] = dict(entry["closed_item"], id=entry["id"])
                bad.append(row)
            else:
                items.append(dict(entry["item"], id=entry["id"]))
        return items, bad

    def show(self, item_id):
        item, _ = self._lookup(item_id)
        return dict(item, id=item_id)

    def _lookup(self, item_id):
        """The current item and its stored add key, or the same refusals `show` gives."""
        for entry in self._entries():
            if entry["id"] == item_id:
                if entry["item"] is None:
                    raise ToolError("item_bad", "item %s is bad: %s" % (item_id, entry["reason"]))
                return entry["item"], entry["key"]
        raise ToolError("item_not_found", "no inbox item %s" % item_id)

    def replace(self, request, op):
        item = _item(request)
        item_id = _id(item.get("id"))
        current, key = self._lookup(item_id)
        if current.get("state") in ("applied", "rejected", "covered"):
            raise ToolError("item_closed", "item %s is %s" % (item_id, current.get("state")))
        if (current.get("state") != request.get("expect_state")
                or current.get("updated") != request.get("expect_updated")):
            raise ToolError("item_changed", "item %s changed since canon read it" % item_id)
        stored = {key_: value for key_, value in item.items() if key_ != "id"}
        self.orbit.call("orbit.friction", {
            "action": "update", "id": item_id, "title": title(stored), "body": body(stored, key),
            "status": STATUS.get(stored.get("state"), "open"),
        })
        return dict(stored, id=item_id)


def _item(request):
    item = request.get("item")
    if not isinstance(item, dict):
        raise ToolError("invalid_request", "the request carries no item object")
    return item


def _key(value):
    """The add's idempotency key: 64 lowercase hex digits, or None when the request has none."""
    if value is None:
        return None
    if not isinstance(value, str) or not _KEY.match(value):
        raise ToolError("invalid_request", "the add key is not 64 lowercase hex digits")
    return value


def _order(friction_id):
    """Sort ids by their number (`FR-0002` before `FR-0010`), then as text."""
    digits = re.search(r"(\d+)\D*$", friction_id)
    return (int(digits.group(1)) if digits else 0, friction_id)


def is_item_id(value):
    """Whether `value` is an item id canon accepts: never one a command line reads as an option."""
    return isinstance(value, str) and _ITEM_ID.fullmatch(value) is not None


def _id(value):
    if not is_item_id(value):
        raise ToolError("item_not_found", "no inbox item %r" % (value,))
    return value


def hit(result):
    """A search hit's record and body text, or (None, "").

    Orbit answers flat hits that carry the friction's whole body in `snippet`; a hit with a
    nested `record` is read the same way.
    """
    if not isinstance(result, dict):
        return None, ""
    record = result.get("record") if isinstance(result.get("record"), dict) else result
    text = record.get("body") or record.get("snippet") or ""
    return record, text if isinstance(text, str) else ""


def title(item):
    """`[canon] gap STD-01@1 §R2: <text>`, at most TITLE_LIMIT characters.

    A longer title is cut on the last word that fits and ends in an ellipsis. If the first text
    word does not fit, the title keeps its header and marks the omitted text. A header that is
    longer than the limit by itself (a long rule reference) is cut the same way, inside the
    header: the title keeps the header's words that fit, such as `[canon] gap…`, so it may lose
    all or part of the rule reference, and it never carries the text. The body keeps the whole
    rule reference and the whole text.
    """
    text = " ".join(str(item.get("text") or "").split())
    head = "[canon] %s %s: " % (item.get("kind"), item.get("rule"))
    full = head + text
    if len(full) <= TITLE_LIMIT:
        return full
    # The ellipsis takes one character of the limit. Cut only at a word boundary; when no text
    # word fits, retain the header and mark that its text was omitted.
    space = full.rfind(" ", 0, TITLE_LIMIT)
    if space < len(head):
        if len(head) < TITLE_LIMIT:
            return head + "…"
        space = head.rfind(" ", 0, TITLE_LIMIT)
        if space <= 0:
            return "…"
    return full[:space] + "…"


def body(item, key=None):
    """A readable account, then the item as canon gave it after the marker line.

    A keyed add writes `Add key: <key>` on the line before the marker; only that position, at the
    final block, is read as the key, so a quoted line in the text cannot claim one.
    """
    lines = [
        "A canon inbox item (%s, %s) for the canon %s, filed %s by canon."
        % (item.get("kind"), item.get("rule"), item.get("canon"), item.get("filed")),
        "State: %s%s." % (item.get("state"),
                          ": %s" % item["outcome"] if item.get("outcome") else ""),
        "Where: %s %s." % (item.get("repo") or "an unnamed repository", item.get("at") or ""),
        "",
        str(item.get("text") or ""),
        "",
        "Kept by the canon Orbit adapter; change it through canon inbox, not by hand.",
        "",
        *(["%s%s" % (KEY_LABEL, key)] if key else []),
        MARKER,
        "```json",
        json.dumps(item, sort_keys=True, ensure_ascii=False),
        "```",
    ]
    return "\n".join(lines) + "\n"


def parse_keyed(text):
    """(item, add key) of a friction body's final block; (None, None) when it does not read.

    The key is None for a friction stored without one.
    """
    match = _BLOCK.search(text or "")
    if not match:
        return None, None
    try:
        item = json.loads(match.group(2))
    except ValueError:
        return None, None
    return (item, match.group(1)) if isinstance(item, dict) else (None, None)


def parse_annotated(text):
    """(item, add key) of a friction body whose block is followed by notes, or (None, None).

    Text after the block means someone edited the body by hand, so the block is trusted only when
    nothing else could be the item or name its source:

    - the marker appears once in the whole body, so no quoted or later block competes with it;
    - the body up to the end of the block is byte for byte what `body` writes for that item, so
      neither the block nor the account above it was cut, changed or quoted from another item;
    - the notes name neither this record format nor a scribe entry.
    """
    text = text or ""
    match = _ANNOTATED.search(text)
    if not match or text.count(MARKER) != 1:
        return None, None
    try:
        item = json.loads(match.group(2))
    except ValueError:
        return None, None
    if not isinstance(item, dict) or item.get("state") not in tuple(STATUS):
        return None, None
    notes = text[match.end():].lower()
    if (text[:match.end()] != body(item, match.group(1)) or QUERY in notes
            or SCRIBE_SOURCE in notes):
        return None, None
    return item, match.group(1)


class _lock:
    """This host's lock around a compare-and-write."""

    def __enter__(self):
        state = os.environ.get("ORBIT_PLUGIN_STATE")
        base = state if state and os.path.isdir(state) else tempfile.gettempdir()
        directory = os.path.join(base, "locks")
        os.makedirs(directory, mode=0o700, exist_ok=True)
        self.handle = open(os.path.join(directory, "inbox.lock"), "a+")
        fcntl.flock(self.handle, fcntl.LOCK_EX)
        return self

    def __exit__(self, *_):
        self.handle.close()
