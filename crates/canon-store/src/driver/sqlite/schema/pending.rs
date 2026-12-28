//! Pending provider decisions, added after the original receipt.

use cw_sqlite::Step;

/// Version 3: one complete, checksummed setup decision per provider.
pub(crate) const CREATE_PENDING: Step = Step::sql(
    "CREATE TABLE setup_pending (
        provider TEXT PRIMARY KEY,
        decision TEXT NOT NULL,
        digest TEXT NOT NULL
    ) STRICT;",
);
