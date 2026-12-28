//! Where a deployment's items live: the built-in store, or the command its
//! `config.toml` names (design §7). One of the two, never both: with a
//! command configured, no item is read from or written to the store.
//!
//! The command speaks protocol 1: one JSON request on stdin, one JSON
//! answer on stdout, exit 0. canon owns every rule; the command only
//! stores. A write carries the state canon read (`expect_state`), so a
//! command shared by several hosts refuses a write another host overtook
//! (`item_changed`). An `add` carries a `key` the command may recognise, so
//! a retry after a lost reply is not filed twice (STD-03 R31).
//! docs/reference.md documents the protocol.

use canon_store::contract::{Item, ItemId, StateName, WireItem};
use canon_store::{BadRecord, BadRecordReason, RecordLocator, Store, Stored};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use super::Error;
use super::host::{self, Backend};
use super::rule;
use crate::composition::State;
use crate::format::vendor::digest;
use crate::redact::Redactor;
use crate::script::{CALL_VARS, Call, CallError, DiagnosticSource, Diagnostics, Why};

/// The protocol version canon speaks.
pub(super) const PROTOCOL: u64 = 1;

/// The codes a command may answer with that keep their meaning: an
/// answer with any other code is `inbox_backend_refused`.
const PASSED_CODES: [&str; 4] = [
    "item_not_found",
    "item_closed",
    "item_not_drafted",
    "item_changed",
];

/// What the command opening the inbox does, which decides whether a failed
/// backend call may save its stderr.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// It only reads, so it writes nothing, on failure too (STD-01 R31).
    Read,
    /// It writes, so it saves diagnostics, those of its reads included.
    Write,
}

/// Every row an inbox holds, with the bad rows an import may pass over apart.
#[derive(Debug)]
pub(super) struct Rows {
    /// The items, and the bad rows whose source is unknown.
    pub(super) stored: Vec<Stored>,
    /// Bad rows that hold a readable gap the command says its own record
    /// closed ([`rule::sourceless_gap`]).
    pub(super) closed_gaps: Vec<BadRecord>,
}

/// The deployment's inbox.
#[derive(Clone, Debug)]
pub(super) enum Inbox<'a> {
    /// The built-in store.
    Store(&'a Store),
    /// The configured command.
    Command(Call),
}

impl<'a> Inbox<'a> {
    /// The inbox `state`'s deployment names: the command in the data
    /// directory's `config.toml`, else the store, opened for `access`.
    pub(super) fn open(state: &'a State, access: Access) -> Result<Self, Error> {
        let store = state.store();
        let Some(bytes) = store.host_config()? else {
            return Ok(Self::Store(store));
        };
        let host = host::parse(&bytes).map_err(|reason| Error::HostConfig {
            path: store.host_config_path(),
            reason,
        })?;
        Ok(match host.inbox {
            Some(backend) => {
                Self::Command(
                    call(state, backend, access).ok_or_else(|| Error::HostConfig {
                        path: store.host_config_path(),
                        reason: String::from("[inbox] command must name a program"),
                    })?,
                )
            }
            None => Self::Store(store),
        })
    }

    /// Every item, each checked through the contract; one it refuses is a
    /// bad record, beside the others.
    pub(super) fn all(&self) -> Result<Vec<Stored>, Error> {
        let Rows {
            mut stored,
            closed_gaps,
        } = self.rows()?;
        stored.extend(closed_gaps.into_iter().map(Err));
        Ok(stored)
    }

    /// [`Self::all`], with the closed gaps apart. The built-in store has
    /// none: only a command keeps a record of its own beside the item.
    pub(super) fn rows(&self) -> Result<Rows, Error> {
        match self {
            Self::Store(store) => Ok(Rows {
                stored: store.read()?.inbox().all()?,
                closed_gaps: Vec::new(),
            }),
            Self::Command(call) => listed(call),
        }
    }

    /// The item with `id`, or `None` when there is none.
    pub(super) fn get(&self, id: &ItemId) -> Result<Option<Stored>, Error> {
        match self {
            Self::Store(store) => Ok(store.read()?.inbox().get(id)?),
            Self::Command(call) => shown(call, id),
        }
    }

    /// Where the items are, for a message: the database, or the command.
    pub(super) fn path(&self) -> PathBuf {
        match self {
            Self::Store(store) => store.path(),
            Self::Command(call) => PathBuf::from(call.program()),
        }
    }

    /// With a command configured, the unresolved items the built-in store
    /// still holds, which the command never sees: a deployment that moved
    /// to a backend is told what it left behind. Fails open: a store that
    /// cannot be read counts none.
    pub(super) fn shadowed(&self, state: &State) -> usize {
        if matches!(self, Self::Store(_)) {
            return 0;
        }
        let Ok(snapshot) = state.store().read() else {
            return 0;
        };
        snapshot.inbox().all().map_or(0, |rows| {
            rows.iter()
                .filter(|row| matches!(row, Ok(item) if !item.state.is_end()))
                .count()
        })
    }

    /// The command, when the deployment names one.
    pub(super) fn command(&self) -> Option<&Call> {
        match self {
            Self::Store(_) => None,
            Self::Command(call) => Some(call),
        }
    }
}

/// The item as canon read it, which a write names: the command refuses
/// with `item_changed` when its item has another state or another
/// `updated`, so a write another host made in between is never
/// overwritten. `updated` is the command's own string, echoed byte for
/// byte: canon never re-formats it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Expect {
    state: StateName,
    updated: String,
}

/// A refusal or failure of the command, naming it.
#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    /// It gave no usable answer.
    #[error("inbox backend {0}")]
    Call(CallError),
    /// A request that stores something was sent and no usable reply came
    /// back: the item may or may not be stored.
    #[error(
        "inbox backend {op}: outcome unknown, the item may or may not be stored: {cause}; \
         run `canon inbox list` before filing it again"
    )]
    OutcomeUnknown {
        /// The request.
        op: &'static str,
        /// How the reply was lost.
        cause: CallError,
    },
    /// It answered with a refusal.
    #[error("inbox backend {program} refused: {message} ({code})")]
    Refused {
        /// The command.
        program: String,
        /// The code it gave.
        code: String,
        /// Its one line.
        message: String,
    },
}

impl BackendError {
    /// A stable code: a refusal's own when canon knows it.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::OutcomeUnknown { .. } => "inbox_backend_outcome_unknown",
            Self::Call(err) if err.timed_out() => "inbox_backend_timeout",
            Self::Call(_) => "inbox_backend_failed",
            Self::Refused { code, .. } => PASSED_CODES
                .into_iter()
                .find(|known| known == code)
                .unwrap_or("inbox_backend_refused"),
        }
    }
}

/// `list`'s answer.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listing {
    items: Vec<Value>,
    #[serde(default)]
    bad: Vec<Bad>,
}

/// A record the command holds and cannot give as an item.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bad {
    id: String,
    reason: String,
    /// The item, when the command's own record of it is closed and the item
    /// still reads without ambiguity. canon never lists it as an item.
    #[serde(default)]
    closed_item: Option<Value>,
}

impl Bad {
    /// Whether the closed item it carries passes the contract, has the
    /// row's id and is a gap no scribe entry can be the source of.
    fn is_closed_gap(&self) -> bool {
        self.closed_item
            .as_ref()
            .and_then(|value| WireItem::deserialize(value).ok())
            .and_then(|wire| wire.into_item().ok())
            .is_some_and(|item| item.id.to_string() == self.id && rule::sourceless_gap(&item))
    }
}

/// A refusal the command answers with.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refusal {
    code: String,
    message: String,
}

/// What a write sent, which decides what its answer may differ in.
#[derive(Clone, Copy)]
enum Sent {
    /// An `add`: the command assigns the id, and answers the item already
    /// stored under the key when the add is a retry, which another caller may
    /// have drafted or resolved since: any state is the item's own.
    Add,
    /// A `draft` or `resolve`: the answer is the item sent, id and state.
    Replace,
}

/// The command's call: its argv, its deadline, and `PATH`, `HOME` and the
/// names `[inbox] env` allows; `None` for an empty command.
fn call(state: &State, backend: Backend, access: Access) -> Option<Call> {
    let deadline = backend.deadline();
    let names: Vec<&str> = CALL_VARS
        .into_iter()
        .chain(backend.env.iter().map(String::as_str))
        .collect();
    let vars = state.vars(names);
    let source = DiagnosticSource::InboxBackend;
    let redactor = Redactor::from_env(state.env());
    let diagnostics = match access {
        Access::Read => Diagnostics::unsaved(source, redactor),
        Access::Write => Diagnostics::new(source, state.store().clone(), redactor),
    };
    Call::new(backend.command, deadline, vars, diagnostics)
}

/// `add`: store `item` under an id the command assigns. The item goes without
/// its id and with its `filed` and `updated`, which the command stores and
/// echoes. The request carries
/// a `key` that is the same for the same item, so a command can recognise a
/// retry of an `add` whose reply was lost. A deadline stop or a reply that
/// cannot be read is an unknown outcome, not a failure (STD-03 R31).
pub(super) fn add(call: &Call, item: &Item) -> Result<Item, Error> {
    let mut wire =
        serde_json::to_value(WireItem::from(item)).map_err(|err| internal(call, &err))?;
    let mut keyed = wire.clone();
    for (value, fields) in [
        (&mut wire, &["id"][..]),
        (&mut keyed, &["id", "filed", "updated"][..]),
    ] {
        if let Value::Object(map) = value {
            for field in fields {
                map.remove(*field);
            }
        }
    }
    let key = key(&keyed).map_err(|err| internal(call, &err))?;
    let request = json!({"protocol": PROTOCOL, "op": "add", "key": key, "item": wire});
    let stored = one(call, &request)
        .and_then(|stored| same(call, item, &stored, Sent::Add).map(|()| stored))
        .map_err(unknown_outcome)?;
    Ok(stored)
}

/// `err`, as an unknown outcome when it is a lost reply to `add`.
fn unknown_outcome(err: Error) -> Error {
    if let Error::Backend(BackendError::Call(cause)) = err {
        if cause.reply_lost() {
            return Error::Backend(BackendError::OutcomeUnknown { op: "add", cause });
        }
        return Error::Backend(BackendError::Call(cause));
    }
    err
}

/// The idempotency key of an `add`: the SHA-256 of the item's fields as
/// sent, so the retry of one filing carries the key of the first. It leaves
/// out the id, which the command assigns, and the filing times, which differ
/// between attempts (the request still carries them: a command stores and
/// echoes the item whole).
fn key(wire: &Value) -> Result<String, serde_json::Error> {
    let bytes = serde_json::to_vec(wire)?;
    Ok(digest(&bytes))
}

/// `list`: every item the command holds, each checked through the
/// contract; one it refuses is a bad record, beside the others.
fn listed(call: &Call) -> Result<Rows, Error> {
    let answer = send(call, &json!({"protocol": PROTOCOL, "op": "list"}))?;
    let listing: Listing =
        serde_json::from_value(answer).map_err(|err| malformed(call, &err.to_string()))?;
    let path = PathBuf::from(call.program());
    let mut stored: Vec<Stored> = listing
        .items
        .into_iter()
        .map(|value| checked(value, &path))
        .collect();
    let mut closed_gaps = Vec::new();
    for bad in listing.bad {
        let closed = bad.is_closed_gap();
        let record = BadRecord {
            path: path.clone(),
            locator: locator(&bad.id),
            reason: BadRecordReason::InvalidField {
                field: "item",
                detail: bad.reason,
            },
        };
        if closed {
            closed_gaps.push(record);
        } else {
            stored.push(Err(record));
        }
    }
    Ok(Rows {
        stored,
        closed_gaps,
    })
}

/// `show`: the item with `id`, or `None` when the command holds none.
fn shown(call: &Call, id: &ItemId) -> Result<Option<Stored>, Error> {
    Ok(read(call, id)?.map(|(stored, _)| stored))
}

/// The item with `id` for a write, as `found` reads it, and what the write
/// expects of it: its state, and its `updated` exactly as the command gave
/// it.
pub(super) fn for_write(call: &Call, id: &ItemId, path: PathBuf) -> Result<(Item, Expect), Error> {
    let (stored, updated) = match read(call, id)? {
        Some((stored, updated)) => (Some(stored), updated),
        None => (None, String::new()),
    };
    let item = rule::found(stored, id, path)?;
    let expect = Expect {
        state: item.state.name(),
        updated,
    };
    Ok((item, expect))
}

/// `show`'s item and its `updated` as the command spelled it.
fn read(call: &Call, id: &ItemId) -> Result<Option<(Stored, String)>, Error> {
    let request = json!({"protocol": PROTOCOL, "op": "show", "id": id.to_string()});
    let value = match request_item(call, &request) {
        Ok(value) => value,
        Err(Error::Backend(refused)) if refused.code() == "item_not_found" => return Ok(None),
        Err(err) => return Err(err),
    };
    let updated = value
        .get("updated")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    match checked(value, &PathBuf::from(call.program())) {
        Ok(item) if item.id != *id => Err(malformed(
            call,
            &format!("asked for item {id}, it answered with item {}", item.id),
        )),
        stored => Ok(Some((stored, updated))),
    }
}

/// `draft`: replace the item the command holds as `expect` with `item`,
/// drafted.
pub(super) fn draft(call: &Call, item: &Item, expect: &Expect) -> Result<Item, Error> {
    replace(call, "draft", item, expect)
}

/// `resolve`: replace the item the command holds as `expect` with `item`,
/// resolved.
pub(super) fn resolve(call: &Call, item: &Item, expect: &Expect) -> Result<Item, Error> {
    replace(call, "resolve", item, expect)
}

/// A write of `op`: the command replaces the item it holds as `expect`
/// with `item`, or refuses with `item_changed`.
fn replace(call: &Call, op: &str, item: &Item, expect: &Expect) -> Result<Item, Error> {
    let request = json!({
        "protocol": PROTOCOL,
        "op": op,
        "expect_state": expect.state.as_str(),
        "expect_updated": expect.updated,
        "item": WireItem::from(item),
    });
    let stored = one(call, &request)?;
    same(call, item, &stored, Sent::Replace)?;
    Ok(stored)
}

/// Refuse a write's answer that is not the item sent: another id (when
/// the request named one), another quote or, for a replacement, another state.
fn same(call: &Call, sent: &Item, stored: &Item, write: Sent) -> Result<(), Error> {
    let field = if matches!(write, Sent::Replace) && stored.id != sent.id {
        "id"
    } else if stored.said != sent.said {
        "quote"
    } else if matches!(write, Sent::Replace) && stored.state != sent.state {
        "state"
    } else {
        return Ok(());
    };
    Err(malformed(
        call,
        &format!(
            "it stored item {} with another {field} than sent",
            stored.id
        ),
    ))
}

/// The one item a write answers with, checked through the contract.
fn one(call: &Call, request: &Value) -> Result<Item, Error> {
    let value = request_item(call, request)?;
    WireItem::deserialize(value)
        .map_err(|err| malformed(call, &err.to_string()))?
        .into_item()
        .map_err(|err| malformed(call, &format!("its item: {err}")))
}

/// The `item` an answer carries.
fn request_item(call: &Call, request: &Value) -> Result<Value, Error> {
    match send(call, request)? {
        Value::Object(mut map) if map.len() == 1 && map.contains_key("item") => {
            Ok(map.remove("item").unwrap_or(Value::Null))
        }
        Value::Object(_)
        | Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Array(_) => Err(malformed(call, "expected {\"item\": {...}}")),
    }
}

/// Send `request` and read the answer: a refusal is an error.
fn send(call: &Call, request: &Value) -> Result<Value, Error> {
    let input = serde_json::to_vec(request).map_err(|err| internal(call, &err))?;
    let answer = call
        .run(&[], &input)
        .map_err(|err| Error::Backend(BackendError::Call(err)))?;
    let answer: Value =
        serde_json::from_slice(&answer).map_err(|err| malformed(call, &err.to_string()))?;
    if let Some(refusal) = answer.get("error") {
        let refusal = Refusal::deserialize(refusal)
            .map_err(|err| malformed(call, &format!("its error: {err}")))?;
        return Err(Error::Backend(BackendError::Refused {
            program: call.program().to_owned(),
            code: refusal.code,
            message: refusal.message,
        }));
    }
    Ok(answer)
}

/// One listed item, or the bad record it is.
fn checked(value: Value, path: &Path) -> Stored {
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let bad = |detail: String| BadRecord {
        path: path.to_path_buf(),
        locator: locator(&id),
        reason: BadRecordReason::InvalidField {
            field: "item",
            detail,
        },
    };
    let wire = WireItem::deserialize(value).map_err(|err| bad(err.to_string()))?;
    wire.into_item().map_err(|err| BadRecord {
        path: path.to_path_buf(),
        locator: locator(&id),
        reason: BadRecordReason::Validation(err),
    })
}

/// A bad record's locator: its id when it is one.
fn locator(id: &str) -> RecordLocator {
    id.parse::<ItemId>()
        .map_or(RecordLocator::Row(0), RecordLocator::Id)
}

/// The command answered with something canon cannot read.
fn malformed(call: &Call, detail: &str) -> Error {
    Error::Backend(BackendError::Call(CallError {
        program: call.program().to_owned(),
        why: Why::Malformed(detail.to_owned()),
    }))
}

/// A request canon could not encode, which no item reaches.
fn internal(call: &Call, err: &serde_json::Error) -> Error {
    malformed(call, &format!("the request could not be encoded: {err}"))
}
