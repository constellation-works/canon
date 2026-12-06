//! The `setup` table's schema steps, one named item per step. Each is listed
//! once, in order, in `super::MIGRATIONS`; a step defined here is never
//! edited after it ships.

use cw_sqlite::Step;

/// Version 2: the `setup` table, the receipt of `canon setup`.
///
/// One row per file `canon setup` wrote for a provider: the provider's
/// directory it wrote under (`root`, absolute), the file beneath it
/// (`path`), the SHA-256 of the bytes written, as 64 lowercase hex digits,
/// and the version of canon that wrote it.
pub(crate) const CREATE_SETUP: Step = Step::sql(
    "CREATE TABLE setup (
        provider TEXT NOT NULL,
        root     TEXT NOT NULL,
        path     TEXT NOT NULL,
        digest   TEXT NOT NULL CHECK (length(digest) = 64),
        version  TEXT NOT NULL,
        PRIMARY KEY (provider, root, path)
    ) STRICT;",
);
