//! The setup repository: the receipt `canon setup` keeps, as rows of the
//! `setup` table. It holds the SQL and the row mapping, and decides nothing.

use cw_sqlite::rusqlite::{Connection, Row, params};
use std::path::Path;

use crate::contract::{Installed, PendingSetup};
use crate::error::{Error, Result};

/// The schema version that added the `setup` table.
pub(crate) const SINCE: u32 = 2;

/// Every column of a row, in the order [`installed`] reads them.
const COLUMNS: &str = "provider, root, path, digest, version";

/// The receipt as one read saw it. A store that does not exist yet has no
/// connection and reads as empty.
#[derive(Clone, Copy, Debug)]
pub struct Setup<'a> {
    journal: bool,
    conn: Option<&'a Connection>,
    path: &'a Path,
}

impl<'a> Setup<'a> {
    pub(crate) fn new(conn: Option<&'a Connection>, path: &'a Path, format: u32) -> Self {
        Self {
            journal: format >= 3,
            conn,
            path,
        }
    }

    /// Decisions requiring recovery, empty before schema step 3.
    ///
    /// # Errors
    /// Returns the store error if the journal cannot be read.
    pub fn pending(&self) -> std::result::Result<Vec<PendingSetup>, cw_base::Error> {
        let Some(conn) = self.conn.filter(|_| self.journal) else {
            return Ok(Vec::new());
        };
        let failed = |err| sqlite("read pending setup in", self.path, err);
        let mut query = conn
            .prepare_cached(
                "SELECT provider, decision, digest FROM setup_pending ORDER BY provider",
            )
            .map_err(failed)?;
        let rows = query
            .query_map([], |row| {
                Ok(PendingSetup {
                    provider: row.get(0)?,
                    decision: row.get(1)?,
                    digest: row.get(2)?,
                })
            })
            .map_err(failed)?;
        Ok(rows
            .collect::<cw_sqlite::rusqlite::Result<Vec<_>>>()
            .map_err(failed)?)
    }

    /// Published rows only, by provider, root and path.
    ///
    /// # Errors
    ///
    /// The store's typed `Error` when the query fails, translated into
    /// `cw_base::Error`.
    pub fn all(&self) -> std::result::Result<Vec<Installed>, cw_base::Error> {
        let Some(conn) = self.conn else {
            return Ok(Vec::new());
        };
        Ok(all_rows(conn, self.path, self.journal)?)
    }
}

/// The receipt inside one write.
#[derive(Debug)]
pub struct SetupMut<'a> {
    conn: &'a Connection,
    path: &'a Path,
}

impl<'a> SetupMut<'a> {
    pub(crate) fn new(conn: &'a Connection, path: &'a Path) -> Self {
        Self { conn, path }
    }

    /// Record a decision without displacing any unfinished operation.
    ///
    /// # Errors
    /// Returns the store error on conflict or write failure.
    pub fn decide(&mut self, pending: &PendingSetup) -> std::result::Result<(), cw_base::Error> {
        self.conn
            .execute(
                "INSERT INTO setup_pending (provider, decision, digest) VALUES (?1, ?2, ?3)",
                params![pending.provider, pending.decision, pending.digest],
            )
            .map_err(|err| sqlite("record pending setup in", self.path, err))?;
        Ok(())
    }

    /// Publish the receipt and retire the decision in the same transaction.
    /// Replace every row of `provider` under `root` with `rows`; rows of
    /// another provider or root are left as they are.
    ///
    /// # Errors
    ///
    /// The store's typed `Error` when a statement fails, translated into
    /// `cw_base::Error`.
    pub fn replace(
        &mut self,
        provider: &str,
        root: &str,
        rows: &[Installed],
    ) -> std::result::Result<(), cw_base::Error> {
        replace(self.conn, self.path, provider, root, rows)?;
        self.conn
            .execute("DELETE FROM setup_pending WHERE provider = ?1", [provider])
            .map_err(|err| sqlite("finish pending setup in", self.path, err))?;
        Ok(())
    }
}

/// Every row of the table.
fn all_rows(conn: &Connection, path: &Path, journal: bool) -> Result<Vec<Installed>> {
    let action = "read the setup receipt in";
    let visible = if journal {
        "WHERE provider NOT IN (SELECT provider FROM setup_pending)"
    } else {
        ""
    };
    let sql = format!("SELECT {COLUMNS} FROM setup {visible} ORDER BY provider, root, path");
    let mut statement = conn
        .prepare_cached(&sql)
        .map_err(|err| sqlite(action, path, err))?;
    let rows = statement
        .query_map([], installed)
        .map_err(|err| sqlite(action, path, err))?;
    rows.collect::<cw_sqlite::rusqlite::Result<Vec<_>>>()
        .map_err(|err| sqlite(action, path, err))
}

/// Delete `provider`'s rows under `root`, then insert `rows`.
fn replace(
    conn: &Connection,
    path: &Path,
    provider: &str,
    root: &str,
    rows: &[Installed],
) -> Result<()> {
    let action = "write the setup receipt in";
    conn.prepare_cached("DELETE FROM setup WHERE provider = ?1 AND root = ?2")
        .and_then(|mut statement| statement.execute(params![provider, root]))
        .map_err(|err| sqlite(action, path, err))?;
    let sql = format!("INSERT INTO setup ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5)");
    for row in rows {
        conn.prepare_cached(&sql)
            .and_then(|mut statement| {
                statement.execute(params![
                    row.provider,
                    row.root,
                    row.path,
                    row.digest,
                    row.version
                ])
            })
            .map_err(|err| sqlite(action, path, err))?;
    }
    Ok(())
}

/// One row as an [`Installed`].
fn installed(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<Installed> {
    Ok(Installed {
        provider: row.get(0)?,
        root: row.get(1)?,
        path: row.get(2)?,
        digest: row.get(3)?,
        version: row.get(4)?,
    })
}

/// A failed statement as the store's error.
fn sqlite(action: &'static str, path: &Path, err: cw_sqlite::rusqlite::Error) -> Error {
    Error::Sqlite(cw_sqlite::Error::sqlite(action, path, err))
}
