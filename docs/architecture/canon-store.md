---
type: architecture
summary: "The canon-store library as it is: the data directory, the SQLite database and its schema steps, one repository per record, and the record shapes."
reader: "Someone adding a persisted record, schema migration or store query in canon-store"
question: "What does canon-store own, how are its driver, repositories and contracts separated, and how do reads and writes stay safe?"
created_date: 2026-11-25
updated_date: 2027-01-01
---

# canon-store

The `canon-store` library owns the SQLite database, its append-only schema migrations, one private repository per record, and the validated contract types that callers access through `Store`.

The [shared rules](../../ARCHITECTURE.md#module-rules) and [dependency table](../../ARCHITECTURE.md#crates) apply here, and the crate's module tree is [below](#canon-store-library). For design intent, see the [feature board](../design/FEATURES.md).

The store holds two records: the inbox item (schema step 1) and the row of `canon setup`'s installation receipt (schema step 2) with pending decisions (step 3). The template's example `note` record was removed before release.

## What it owns

- The data directory's database file (`store.db`), its owner-only permission checks, and named advisory locks (`try_hold`).
- The deployment's host configuration file (`<root>/config.toml`), read-only with owner-only checks.
- Private truncated subprocess diagnostics (`<root>/diagnostics/`), created owner-only (`0700`/`0600`) with bounded retention (20 recorded files, verified by SHA-256 in `<root>/.diagnostics.manifest` before removal, with concurrent edits kept) under `<root>/.diagnostics.lock`.
- The schema: one module per table and the single append-only `MIGRATIONS` list.
- One private repository per record holding its SQL queries and row mappings.
- The record shapes (`contract`) and the invariants each type enforces on itself.
- Stable store error codes for `cw-fs` and `cw-sqlite` failures, plus the `BadRecord` report returned on reads.

## Main modules

| Module | Role |
|---|---|
| [store.rs](../../crates/canon-store/src/store.rs) | `Store::open`, `read` (strict snapshot), `read_before_write` (ordinary snapshot), `write` (one transaction), `try_hold` (`Hold`), `host_config`, `host_config_path`, and `save_diagnostic` |
| [diagnostic.rs](../../crates/canon-store/src/diagnostic.rs) | Private owner-only durable storage for truncated subprocess diagnostics (`DIAGNOSTICS_DIR`, `DIAGNOSTIC_RETENTION`) |
| [prune.rs](../../crates/canon-store/src/prune.rs) | Removes one recorded file only while it holds what canon wrote: renames it aside, verifies it there, then unlinks it or puts it back; the crate's one `std::fs` module |
| [driver/sqlite/](../../crates/canon-store/src/driver/sqlite/) | Database file name (`store.db`), `open()`, immutable damage probe (`damage.rs`), and `schema/` with `MIGRATIONS` |
| [repository/](../../crates/canon-store/src/repository/) | Private module holding `Snapshot`, `Tx`, and one repository per record (`inbox`, `setup`), re-exported from the crate root |
| [contract/](../../crates/canon-store/src/contract/) | Validated persisted record shapes (`inbox`, `setup`) and JSON wire shape (`wire`) |
| [error.rs](../../crates/canon-store/src/error.rs) | Store error enum (`Error`), stable `snake_case` codes, `From<Error> for cw_base::Error`, and `BadRecord` types |
| [test_support.rs](../../crates/canon-store/src/test_support.rs) | Feature-gated (`test-support`) raw SQL (`execute`) and WAL truncation (`checkpoint`) for other crates' tests |

## Dependencies

`canon-store` depends on the kit's `cw-base`, `cw-fs` (production file operations except in `prune.rs`; that module uses `std::fs` for its plain cross-platform rename, occupancy metadata, restoration links and unlinks, and held descriptor reads), and `cw-sqlite` (the database, with `rusqlite` named only through `cw_sqlite::rusqlite`). It holds no app rules; see [ARCHITECTURE.md](../../ARCHITECTURE.md#crates) for the full allowed and banned lists.

## Entry points

| Entry point | Purpose |
|---|---|
| `Store::open(root)` | Creates a `Store` handle for `root` without doing I/O |
| `store.read()` | Opens a strict read-only `Snapshot` (creates and changes no file, STD-01 R31) |
| `store.read_before_write()` | Opens an ordinary read-only `Snapshot` for pre-write checks (may create missing `-wal`/`-shm` or rebuild `-shm`) |
| `store.write(\|tx\| …)` | Creates the directory/database if needed, runs `IMMEDIATE` transaction `tx`, and commits or rolls back |
| `store.try_hold(name)` | Acquires a non-blocking exclusive advisory lock (`<root>/<name>.lock`), released when `Hold` drops |
| `store.host_config()` | Reads `<root>/config.toml` (up to 64 KiB, owner-only) without creating anything |
| `store.save_diagnostic(source, bytes)` | Saves a redacted diagnostic capture as `0600` inside verified `0700` `<root>/diagnostics/` under `<root>/.diagnostics.lock` records it in `<root>/.diagnostics.manifest`, and prunes older recorded files past 20 whose contents still match; returns the path and any retention problems (`SavedDiagnostic`) |
| `snapshot.<record>()` / `tx.<record>()` | The only way callers reach a record's repository (`inbox()`, `setup()`) |
| `test_support::{execute, checkpoint}` | Raw SQL and WAL checkpoint behind the `test-support` feature for tests |

## `canon-store` (library)

```
lib.rs               Exports store types; imports contract, diagnostic, driver, error, prune, repository and store.
store.rs             Opens store and coordinates I/O; imports diagnostic, driver, error and repository.
diagnostic.rs        Saves private diagnostic files with bounded retention; imports error and prune.
prune.rs             Removes a recorded file only while it holds what canon wrote; imports no sibling modules.
driver/              Sets up each storage mechanism; imports no sibling modules.
  mod.rs             one module per storage mechanism
  sqlite/mod.rs      the database: STORE_FILE (store.db), open() -> cw_sqlite::Db; no record query, no schema statement
  sqlite/damage.rs   the one probe: is a main file without its -wal and -shm a damaged database (immutable, read-only)
  sqlite/schema/
    mod.rs           MIGRATIONS: the one append-only ordered list of every table's steps, each named
    inbox.rs         CREATE_INBOX (step 1): the inbox table
    setup.rs         CREATE_SETUP (step 2): the setup receipt, one row per installed file
    pending.rs       CREATE_PENDING (step 3): unpublished provider decisions
repository/          Holds record queries and row mappings; imports contract and error.
  mod.rs             Snapshot (one reader; path(), format(), inbox(), setup()), Tx (one write transaction; inbox(), setup())
  inbox.rs           Inbox (all, get), InboxMut (get, last_row, put): each row an Item or the BadRecord it is isolated as
  setup.rs           Setup (pending decisions and installed rows), SetupMut (decide and replace)
  tests/             mod.rs and inbox.rs: round trip, an empty store, a bad row beside valid ones
contract/            Defines persisted record shapes; imports no sibling modules.
  mod.rs             re-exports the inbox and setup shapes
  inbox.rs           Item, ItemId, Kind, RuleRef, Pin, Cite, State, StateName, StdId, Said, Draft, Text, Line, InboxError
  setup.rs           Installed and PendingSetup: receipt rows and unpublished decisions
  wire.rs            WireItem: an item as JSON, the shape inbox show prints and a command backend speaks; item_time: an item's time as RFC 3339 UTC text; parse_item_time: an item's time read from RFC 3339 and converted to UTC, refused outside UTC years 0 to 9999
  tests/             mod.rs and inbox.rs: the parsers and the state's outcome rule
error.rs             Defines store errors and bad-record reports; imports contract.
test_support.rs      Provides raw SQL for tests behind a feature; imports driver, error and store.
```

### Drivers, schema migrations, and repositories

A driver sets up one storage mechanism and returns its handle; a repository is one record's use of it. `driver/sqlite/` holds only canon's SQLite configuration (`STORE_FILE` and `open()`, returning `cw_sqlite::Db`), with no record queries and no schema statements; `cw-sqlite` owns the mechanism.

`driver/sqlite/schema/` holds one module per table exporting named steps, while `schema/mod.rs` holds the single append-only `MIGRATIONS` list in order. A later step for an earlier table goes at the end of `MIGRATIONS`; per-table lists are never concatenated, so no shipped step is ever renumbered (STD-03 R23).

A step touching two tables lives in the file of the table it creates or alters, with `schema/mod.rs` setting its order. In production code, schema-changing statements appear only under `driver/sqlite/schema/`; tests run their own raw SQL to change the schema.

Each record has one repository (`repository/<record>.rs`), never one per command, holding its SQL and row-to-contract mapping over the reader from `Store::read` or the transaction from `Store::write`. There is no file-system driver and no audit repository; `cw-app` owns the audit log.

### Record-access seam and contracts

`Store` is one concrete type. Callers reach records only through `snapshot.<record>()` during reads and `tx.<record>()` during writes; the `repository` module itself is private, and its public handles (`Snapshot`, `Tx`, `Inbox`, `InboxMut`, `Setup`, `SetupMut`, `Stored`) are re-exported from the crate root.

`Snapshot::path()` and `Snapshot::format()` expose the database path and schema version; `Store::root()` and `Store::path()` expose store paths to apps. `Error::Sqlite` wraps `cw_sqlite::Error`, but no `rusqlite` type or connection borrow escapes, and repository calls return owned values.

Checks a flow needs before creating the data directory or database run on a read first (`read()` or `read_before_write()`). The store holds no app rules: no next-id assignment, no list filtering, and no cross-record validation.

`contract/` holds persisted shapes only: type definitions, constructors or parsers enforcing each type's own invariants, serde derives, and `Display`. It contains no cross-record decisions, no `check_*` functions, no clock reads, no file I/O, and no SQLite imports.

The SQLite row and command reply decoders share the inbox contract's quote/source pairing and draft presence rules. Each decoder applies those rules in its own validation order and reports failures in its own error format.

### Bad-record isolation

To satisfy bad-record isolation (STD-02 R32), `repository/inbox.rs` reads every column as raw SQLite values and validates them through contract types. Any row rejected by a contract becomes a `BadRecord` carrying its `RecordLocator` (valid item id or raw row id) and `BadRecordReason`, returned beside valid items rather than failing the read or substituting defaults.

The store never refuses a write solely because a bad row exists; whether a command may act on a bad item is the app's rule.

### Adding a second driver

There is no trait per repository and no runtime driver selection. When a second storage mechanism is added, `driver/<other>/` sets up its handle and `repository/<record>.rs` splits into `repository/<record>/mod.rs` (keeping the public surface unchanged for `canon-core`), `<record>/sqlite.rs`, and `<record>/<other>.rs`.
