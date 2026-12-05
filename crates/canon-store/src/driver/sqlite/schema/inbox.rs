//! The `inbox` table's schema steps, one named item per step. Each is listed
//! once, in order, in `super::MIGRATIONS`; a step defined here is never
//! edited after it ships.

use cw_sqlite::Step;

/// Version 1: the `inbox` table.
///
/// Each column holds what the contract types hold; a value a contract
/// refuses (an unknown kind or state, an unparseable rule or timestamp, an
/// outcome on the wrong state) is isolated as a bad record when it is read,
/// never defaulted. `quote` and `source` are a correction's; `draft` is a
/// JSON object; `outcome` is an end state's.
pub(crate) const CREATE_INBOX: Step = Step::sql(
    "CREATE TABLE inbox (
        id       INTEGER PRIMARY KEY CHECK (id > 0),
        canon    TEXT NOT NULL,
        kind     TEXT NOT NULL,
        rule     TEXT NOT NULL,
        repo     TEXT,
        at       TEXT,
        text     TEXT NOT NULL,
        quote    TEXT,
        source   TEXT,
        draft    TEXT CHECK (draft IS NULL OR (json_valid(draft) AND json_type(draft) = 'object')),
        state    TEXT NOT NULL,
        outcome  TEXT,
        filed    TEXT NOT NULL,
        updated  TEXT NOT NULL
    ) STRICT;",
);
