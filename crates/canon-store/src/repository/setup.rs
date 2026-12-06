//! The setup repository: the receipt `canon setup` keeps, as rows of the
//! `setup` table. It holds the SQL and the row mapping, and decides nothing.

use crate::contract::Installed;
use crate::error::{Error, Result};
use cw_sqlite::rusqlite::{Connection, Row, params};
use std::path::Path;

/// The schema version that added the `setup` table.
pub(crate) const SINCE: u32 = 2;

/// Every column of a row, in the order [`installed`] reads them.
const COLUMNS: &str = "provider, root, path, digest, version";

/// The receipt as one read saw it. A store that does not exist yet has no
/// connection and reads as empty.
#[derive(Clone, Copy, Debug)]
pub struct Setup<'a> {
    conn: Option<&'a Connection>,
    path: &'a Path,
}

impl<'a> Setup<'a> {
    pub(crate) fn new(conn: Option<&'a Connection>, path: &'a Path) -> Self {
        Self { conn, path }
    }

    /// Every row, by provider, root and path.
    ///
    /// # Errors
    ///
    /// The store's typed `Error` when the query fails, translated into
    /// `cw_base::Error`.
    pub fn all(&self) -> std::result::Result<Vec<Installed>, cw_base::Error> {
        let Some(conn) = self.conn else {
            return Ok(Vec::new());
        };
        Ok(all_rows(conn, self.path)?)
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
        Ok(replace(self.conn, self.path, provider, root, rows)?)
    }
}

/// Every row of the table.
fn all_rows(conn: &Connection, path: &Path) -> Result<Vec<Installed>> {
    let action = "read the setup receipt in";
    let sql = format!("SELECT {COLUMNS} FROM setup ORDER BY provider, root, path");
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
