//! The inbox repository: inbox items by id, as rows of the `inbox` table.
//!
//! This module holds the inbox's SQL and the mapping between a row and the
//! contract shapes; the database itself (its file, schema and connections)
//! is the driver's (`crate::driver::sqlite`). It runs on the reader that
//! [`crate::Store::read`] opened or the write transaction that
//! [`crate::Store::write`] began, and returns owned values: nothing borrowed
//! from a connection or a row leaves it.
//!
//! Every row is read as raw values and then checked through the contract
//! types, so a row a contract refuses becomes a [`BadRecord`] beside the
//! valid items instead of failing the read (STD-02 R32).

use crate::contract::{Draft, Item, ItemId, Kind, Line, RuleRef, Said, State, StateName, Text};
use crate::error::{BadRecord, BadRecordReason, Error, RecordLocator, Result};
use cw_sqlite::rusqlite::types::ValueRef;
use cw_sqlite::rusqlite::{Connection, OptionalExtension as _, Row, params};
use std::path::Path;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

/// Every column of an item, in the order [`StoredRow::read`] reads them.
const COLUMNS: &str =
    "id, canon, kind, rule, repo, at, text, quote, source, draft, state, outcome, filed, updated";

/// A stored row: the item it holds, or the bad record it was isolated as.
pub type Stored = std::result::Result<Item, BadRecord>;

/// Inbox items as one read saw them. A store that does not exist yet has
/// no connection and reads as empty.
#[derive(Clone, Copy, Debug)]
pub struct Inbox<'a> {
    conn: Option<&'a Connection>,
    path: &'a Path,
}

impl<'a> Inbox<'a> {
    pub(crate) fn new(conn: Option<&'a Connection>, path: &'a Path) -> Self {
        Self { conn, path }
    }

    /// Every row, lowest id first, each an item or the bad record it was
    /// isolated as.
    ///
    /// # Errors
    ///
    /// The store's typed `Error` when the query fails, translated into
    /// `cw_base::Error`.
    pub fn all(&self) -> std::result::Result<Vec<Stored>, cw_base::Error> {
        let Some(conn) = self.conn else {
            return Ok(Vec::new());
        };
        Ok(all_rows(conn, self.path)?)
    }

    /// The row with this id, if there is one.
    ///
    /// # Errors
    ///
    /// As for [`Inbox::all`].
    pub fn get(&self, id: &ItemId) -> std::result::Result<Option<Stored>, cw_base::Error> {
        let Some(conn) = self.conn else {
            return Ok(None);
        };
        Ok(one_row(conn, self.path, id)?)
    }
}

/// Inbox items inside one write.
#[derive(Debug)]
pub struct InboxMut<'a> {
    conn: &'a Connection,
    path: &'a Path,
}

impl<'a> InboxMut<'a> {
    pub(crate) fn new(conn: &'a Connection, path: &'a Path) -> Self {
        Self { conn, path }
    }

    /// The row with this id, as this write sees it.
    ///
    /// # Errors
    ///
    /// As for [`Inbox::all`].
    pub fn get(&self, id: &ItemId) -> std::result::Result<Option<Stored>, cw_base::Error> {
        Ok(one_row(self.conn, self.path, id)?)
    }

    /// The highest row id stored, bad rows included, or `None` when the
    /// table is empty. Counting bad rows keeps an id from being reused.
    ///
    /// # Errors
    ///
    /// As for [`Inbox::all`].
    pub fn last_row(&self) -> std::result::Result<Option<i64>, cw_base::Error> {
        let action = "read the last item id in";
        let last: Option<i64> = self
            .conn
            .prepare_cached("SELECT MAX(id) FROM inbox")
            .and_then(|mut statement| statement.query_row([], |row| row.get(0)))
            .map_err(|err| sqlite(action, self.path, err))?;
        Ok(last)
    }

    /// Store `item`: replace the item with its id, or add it when the id is
    /// new.
    ///
    /// # Errors
    ///
    /// The store's typed `Error` when the item cannot be encoded or the
    /// statement fails, translated into `cw_base::Error`.
    pub fn put(&mut self, item: &Item) -> std::result::Result<(), cw_base::Error> {
        Ok(put(self.conn, self.path, item)?)
    }
}

/// One row as SQLite holds it, before decoding and the contract types
/// check it. Each text column is read as a raw value, so a wrong type or
/// malformed UTF-8 in one row becomes a [`BadRecord`] rather than aborting
/// the query (STD-02 R32), whether or not the table is `STRICT`.
struct StoredRow {
    id: i64,
    canon: Raw,
    kind: Raw,
    rule: Raw,
    repo: Raw,
    at: Raw,
    text: Raw,
    quote: Raw,
    source: Raw,
    draft: Raw,
    state: Raw,
    outcome: Raw,
    filed: Raw,
    updated: Raw,
}

impl StoredRow {
    fn read(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            canon: raw(row, 1)?,
            kind: raw(row, 2)?,
            rule: raw(row, 3)?,
            repo: raw(row, 4)?,
            at: raw(row, 5)?,
            text: raw(row, 6)?,
            quote: raw(row, 7)?,
            source: raw(row, 8)?,
            draft: raw(row, 9)?,
            state: raw(row, 10)?,
            outcome: raw(row, 11)?,
            filed: raw(row, 12)?,
            updated: raw(row, 13)?,
        })
    }

    /// The item this row holds, or the bad record it is isolated as: each
    /// field is decoded and validated at the construction boundary, with no
    /// default (STD-02 R32).
    fn into_item(self, path: &Path) -> Stored {
        let id = match u64::try_from(self.id).ok().map(ItemId::try_from) {
            Some(Ok(id)) => id,
            Some(Err(_)) | None => {
                return Err(BadRecord {
                    path: path.to_path_buf(),
                    locator: RecordLocator::Row(self.id),
                    reason: BadRecordReason::InvalidField {
                        field: "id",
                        detail: format!("{} is not a positive item id", self.id),
                    },
                });
            }
        };
        self.fields(id.clone()).map_err(|reason| BadRecord {
            path: path.to_path_buf(),
            locator: RecordLocator::Id(id),
            reason,
        })
    }

    fn fields(self, id: ItemId) -> std::result::Result<Item, BadRecordReason> {
        let canon = Line::new("canon", &utf8("canon", self.canon)?)?;
        let kind: Kind = utf8("kind", self.kind)?.parse()?;
        let rule: RuleRef = utf8("rule", self.rule)?.parse()?;
        let repo = opt_utf8("repo", self.repo)?
            .map(|text| Line::new("repo", &text))
            .transpose()?;
        let at = opt_utf8("at", self.at)?
            .map(|text| Line::new("at", &text))
            .transpose()?;
        let text = Text::new("text", utf8("text", self.text)?)?;
        let said = match (
            opt_utf8("quote", self.quote)?,
            opt_utf8("source", self.source)?,
        ) {
            (Some(quote), Some(source)) => Some(Said {
                quote: Text::new("quote", quote)?,
                source: Line::new("source", &source)?,
            }),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                return Err(BadRecordReason::InvalidField {
                    field: "quote",
                    detail: String::from("a quote and its source are stored together"),
                });
            }
        };
        let draft = opt_utf8("draft", self.draft)?
            .map(|text| parse_draft(&text))
            .transpose()?;
        let state: StateName = utf8("state", self.state)?.parse()?;
        let state = State::from_parts(state, opt_utf8("outcome", self.outcome)?)?;
        // Applied needs a drafted change, so both states hold the draft they
        // name: a row without one is isolated, never read as a valid item.
        if draft.is_none() && matches!(state, State::Drafted | State::Applied(_)) {
            return Err(BadRecordReason::InvalidField {
                field: "draft",
                detail: format!("a {} item holds its draft", state.name().as_str()),
            });
        }
        let filed = timestamp("filed", &utf8("filed", self.filed)?)?;
        let updated = timestamp("updated", &utf8("updated", self.updated)?)?;
        Ok(Item {
            id,
            canon,
            kind,
            rule,
            repo,
            at,
            text,
            said,
            draft,
            state,
            filed,
            updated,
        })
    }
}

/// A text column's raw value.
enum Raw {
    /// `NULL`.
    Null,
    /// Text, as bytes.
    Text(Vec<u8>),
    /// Any other type, by its name.
    Other(&'static str),
}

/// Every row, each an item or the bad record it was isolated as.
fn all_rows(conn: &Connection, path: &Path) -> Result<Vec<Stored>> {
    let action = "read the inbox in";
    let mut statement = conn
        .prepare_cached(&format!("SELECT {COLUMNS} FROM inbox ORDER BY id"))
        .map_err(|err| sqlite(action, path, err))?;
    let rows = statement
        .query_map([], StoredRow::read)
        .map_err(|err| sqlite(action, path, err))?;
    rows.map(|row| {
        row.map(|row| row.into_item(path))
            .map_err(|err| sqlite(action, path, err))
    })
    .collect()
}

/// The row with this id, if any.
fn one_row(conn: &Connection, path: &Path, id: &ItemId) -> Result<Option<Stored>> {
    let action = "read an inbox item from";
    // The store issues numeric ids only: a backend's token is no row here.
    if id.number().is_none() {
        return Ok(None);
    }
    let id = sql_id(id).map_err(|err| sqlite(action, path, err))?;
    let mut statement = conn
        .prepare_cached(&format!("SELECT {COLUMNS} FROM inbox WHERE id = ?1"))
        .map_err(|err| sqlite(action, path, err))?;
    let row = statement
        .query_row(params![id], StoredRow::read)
        .optional()
        .map_err(|err| sqlite(action, path, err))?;
    Ok(row.map(|row| row.into_item(path)))
}

fn put(conn: &Connection, path: &Path, item: &Item) -> Result<()> {
    let draft = item
        .draft
        .as_ref()
        .map(|draft| serde_json::to_string(draft.as_map()))
        .transpose()
        .map_err(|source| Error::Encode {
            what: "an item's draft",
            source,
        })?;
    let filed = format_time(item.filed)?;
    let updated = format_time(item.updated)?;
    let action = "store an inbox item in";
    conn.prepare_cached(&format!(
        "INSERT INTO inbox ({COLUMNS})
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT (id) DO UPDATE SET
            canon = excluded.canon,
            kind = excluded.kind,
            rule = excluded.rule,
            repo = excluded.repo,
            at = excluded.at,
            text = excluded.text,
            quote = excluded.quote,
            source = excluded.source,
            draft = excluded.draft,
            state = excluded.state,
            outcome = excluded.outcome,
            filed = excluded.filed,
            updated = excluded.updated"
    ))
    .and_then(|mut statement| {
        statement.execute(params![
            sql_id(&item.id)?,
            item.canon.as_str(),
            item.kind.as_str(),
            item.rule.to_string(),
            item.repo.as_ref().map(Line::as_str),
            item.at.as_ref().map(Line::as_str),
            item.text.as_str(),
            item.said.as_ref().map(|said| said.quote.as_str()),
            item.said.as_ref().map(|said| said.source.as_str()),
            draft,
            item.state.name().as_str(),
            item.state.outcome(),
            filed,
            updated,
        ])
    })
    .map_err(|err| sqlite(action, path, err))?;
    Ok(())
}

fn format_time(at: OffsetDateTime) -> Result<String> {
    at.to_offset(UtcOffset::UTC)
        .format(&Rfc3339)
        .map_err(|source| Error::Timestamp { source })
}

/// An item id as SQLite's integer. [`ItemId`] never exceeds `i64::MAX`, so
/// this conversion always succeeds.
/// The row id of a numeric id; the store issues no other kind.
fn sql_id(id: &ItemId) -> cw_sqlite::rusqlite::Result<i64> {
    let number = id.number().ok_or_else(|| {
        cw_sqlite::rusqlite::Error::ToSqlConversionFailure(
            format!("item id {id} is not a number: the built-in store holds numeric ids only")
                .into(),
        )
    })?;
    i64::try_from(number)
        .map_err(|err| cw_sqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
}

fn sqlite(action: &'static str, path: &Path, err: cw_sqlite::rusqlite::Error) -> Error {
    Error::Sqlite(cw_sqlite::Error::sqlite(action, path, err))
}

/// Column `index` as a [`Raw`] value; fails only when the column is not
/// there.
fn raw(row: &Row<'_>, index: usize) -> cw_sqlite::rusqlite::Result<Raw> {
    Ok(match row.get_ref(index)? {
        ValueRef::Null => Raw::Null,
        ValueRef::Text(bytes) => Raw::Text(bytes.to_vec()),
        ValueRef::Integer(_) => Raw::Other("an integer"),
        ValueRef::Real(_) => Raw::Other("a real"),
        ValueRef::Blob(_) => Raw::Other("a blob"),
    })
}

/// A required text column, decoded.
fn utf8(field: &'static str, value: Raw) -> std::result::Result<String, BadRecordReason> {
    opt_utf8(field, value)?.ok_or(BadRecordReason::InvalidField {
        field,
        detail: String::from("is null"),
    })
}

/// An optional text column, decoded.
fn opt_utf8(
    field: &'static str,
    value: Raw,
) -> std::result::Result<Option<String>, BadRecordReason> {
    match value {
        Raw::Null => Ok(None),
        Raw::Text(bytes) => {
            String::from_utf8(bytes)
                .map(Some)
                .map_err(|err| BadRecordReason::InvalidField {
                    field,
                    detail: format!("invalid UTF-8: {}", err.utf8_error()),
                })
        }
        Raw::Other(kind) => Err(BadRecordReason::InvalidField {
            field,
            detail: format!("is {kind}, not text"),
        }),
    }
}

fn timestamp(
    field: &'static str,
    text: &str,
) -> std::result::Result<OffsetDateTime, BadRecordReason> {
    OffsetDateTime::parse(text, &Rfc3339).map_err(|err| BadRecordReason::InvalidField {
        field,
        detail: err.to_string(),
    })
}

fn parse_draft(text: &str) -> std::result::Result<Draft, BadRecordReason> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| BadRecordReason::InvalidField {
            field: "draft",
            detail: err.to_string(),
        })?;
    Ok(Draft::try_from(value)?)
}
