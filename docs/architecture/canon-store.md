---
type: architecture
summary: "The canon-store library as it is: the data directory, the SQLite database and its schema steps, one repository per record, and the record shapes."
created_date: 2026-11-25
updated_date: 2026-12-05
---

# canon-store

The library that keeps the data. The [shared rules](../../ARCHITECTURE.md#module-rules) and [dependency table](../../ARCHITECTURE.md#crates)
apply to this component; its module tree is [below](#canon-store-library).
Why it is shaped this way is in the feature design docs listed on the
[feature board](../design/FEATURES.md).
It holds two records: the inbox item, and the row of `canon setup`'s receipt.
The template's example `note` record was removed, so the inbox took schema
step 1 and the receipt step 2.

## What it owns

- The data directory's database file and its owner-only check.
- The schema: one module per table and the one ordered list of steps.
- One repository per record: its SQL and its row mapping.
- The record shapes (`contract`) and the invariants each type keeps on
  itself.
- The store's stable code for each of the kit's file and database errors,
  and the `BadRecord` report a read carries.

## Main modules

- [store.rs](../../crates/canon-store/src/store.rs): `Store::open`,
  `read` (a snapshot) and `write` (one transaction), `try_hold`, a named lock
  in the data directory held by the `Hold` it returns, and `host_config`, the
  operator's config.toml there, read and never written.
- [driver/sqlite/](../../crates/canon-store/src/driver/sqlite/): the
  database file, `open`, and `schema/` with its `MIGRATIONS`.
- [repository/](../../crates/canon-store/src/repository/): `Snapshot`,
  `Tx`, and one module per record. The module is private: `Snapshot` and
  `Tx` reach callers through the crate root's re-exports.
- [contract/](../../crates/canon-store/src/contract/): the record
  shapes.
- [error.rs](../../crates/canon-store/src/error.rs): the store's error
  codes.

## Dependencies

The kit's `cw-base`, `cw-fs` (every file access) and `cw-sqlite` (the
database, and `rusqlite` only through its re-export). It holds no rule of
any app; the full list is the table in
[ARCHITECTURE.md](../../ARCHITECTURE.md#crates).

## Entry points

- `Store::open(root)`, then `read()` and `write(|tx| …)`.
- `snapshot.<record>()` and `tx.<record>()`: the only way to a record.
- The `test-support` feature: raw SQL for other crates' tests.

## `canon-store` (library)

```
lib.rs               Exports store types; imports contract, driver, error, repository and store.
store.rs             Opens the store and coordinates reads and writes; imports driver, error and repository.
driver/              Sets up each storage mechanism; imports no sibling modules.
  mod.rs             one module per storage mechanism
  sqlite/mod.rs      the database: STORE_FILE (store.db), open() -> cw_sqlite::Db; no record query, no schema statement
  sqlite/damage.rs   the one probe: is a main file without its -wal and -shm a damaged database (immutable, read-only)
  sqlite/schema/
    mod.rs           MIGRATIONS: the one append-only ordered list of every table's steps, each named
    inbox.rs         CREATE_INBOX (step 1): the inbox table
    setup.rs         CREATE_SETUP (step 2): the setup receipt, one row per installed file
repository/          Holds record queries and row mappings; imports contract and error.
  mod.rs             Snapshot (one reader; path(), format(), inbox(), setup()), Tx (one write transaction; inbox(), setup())
  inbox.rs           Inbox (all, get), InboxMut (get, last_row, put): each row an Item or the BadRecord it is isolated as
  setup.rs           Setup (all), SetupMut (replace one provider's rows under one root)
  tests/             mod.rs and inbox.rs: round trip, an empty store, a bad row beside valid ones
contract/            Defines persisted record shapes; imports no sibling modules.
  mod.rs             re-exports the inbox and setup shapes
  inbox.rs           Item, ItemId, Kind, RuleRef, Pin, Cite, State, Said, Draft, Text, Line, InboxError
  setup.rs           Installed: one file setup wrote, with its provider, root, digest and version
  wire.rs            WireItem: an item as JSON, the shape inbox show prints and a command backend speaks
  tests/             mod.rs and inbox.rs: the parsers and the state's outcome rule
error.rs             Defines store errors and bad-record reports; imports contract.
test_support.rs      Provides raw SQL for tests behind a feature; imports driver, error and store.
```

- **A driver sets one storage mechanism up once and returns a handle; a
  repository is one record's use of it.** `driver/sqlite/` holds only this
  project's part of SQLite and returns the kit's `cw_sqlite::Db`; the kit is
  the mechanism. Its `mod.rs` holds the file name and `open()`, with no
  query and no schema statement. Its `schema/` holds one module per table,
  each exporting that table's steps as named items, and in `schema/mod.rs`
  the one append-only `MIGRATIONS` list naming every step in order. A step
  added later to an earlier table goes at the end of that list; per-table
  lists are never concatenated, so no shipped step is renumbered (STD-03
  R23). A step that changes two tables lives in the file of the table it
  creates or alters, and `schema/mod.rs` still sets its place in the order.
  A statement that changes the schema appears only under `schema/`.
  A record's repository (`repository/<record>.rs`) holds its SQL and the
  mapping between a row and the contract types, run on the reader `Store::read` opened or the
  transaction `Store::write` began. There is no file-system driver, and no audit
  repository: the audit log is `cw-app`'s.
- **The record-access seam.** A caller reaches a record only through
  `snapshot.<record>()` in a read and `tx.<record>()` in a write. The
  `repository` module is private: its types reach a caller only through the
  crate root's re-exports.
  `Snapshot::path()` exposes the database path, and `Snapshot::format()` its
  format; `Store::root()` and `Store::path()` expose the store paths to apps.
  The public store error's `Sqlite` variant carries `cw_sqlite::Error`, but no
  `rusqlite` type or connection/document borrow escapes. Repository calls
  return owned values.
- **A second driver.** There is no trait per repository and no driver chosen
  at run time. When a second storage mechanism is added, `driver/<other>/`
  sets it up, and `repository/<record>.rs` becomes
  `repository/<record>/mod.rs` (the record's public surface, unchanged for
  the core), `<record>/sqlite.rs` and `<record>/<other>.rs`.
- One repository per record, never per command. The store holds no rule of
  any app: no next-id rule, no list selection, no validation beyond what a
  contract type enforces on itself.
- `contract/` holds shapes only: type definitions, the constructor or
  parser that enforces the type's own invariant, serde and `Display`. No
  function that decides across records, no `check_*`, no clock, no file and
  no SQLite.
- Checks a flow wants before the data directory or the database exists run
  on its own read first.
- **Bad-record isolation** (STD-02 R32). A repository reads each row as raw
  values and checks it through the contract types: a row they refuse is a
  `BadRecord` (its id, or the raw row id, and why) returned beside the valid
  items, never a failed read and never a default. The store refuses no
  write because of one; whether a command touches a bad item is the app's
  rule.
- `Store` is one concrete type.
