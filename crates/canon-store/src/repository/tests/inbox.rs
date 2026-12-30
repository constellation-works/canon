//! STD-04 R23: corrupt rows and wrong column types need direct database writes.

use time::macros::datetime;

use crate::Store;
use crate::contract::{Draft, Item, ItemId, Kind, Line, Said, State, Text};
use crate::driver::sqlite;
use crate::error::{BadRecordReason, RecordLocator};

fn item(id: u64, kind: Kind) -> Item {
    Item {
        id: ItemId::try_from(id).unwrap(),
        canon: Line::new("canon", "constellation").unwrap(),
        kind,
        rule: "STD-02@11 §R32".parse().unwrap(),
        repo: Some(Line::new("repo", "canon").unwrap()),
        at: None,
        text: Text::new("text", String::from("one bad row hid the rest")).unwrap(),
        said: (kind == Kind::Correction).then(|| Said {
            quote: Text::new("quote", String::from("isolate it")).unwrap(),
            source: Line::new("source", "session s-1").unwrap(),
        }),
        draft: None,
        state: State::Open,
        filed: datetime!(2026-12-05 10:00 UTC),
        updated: datetime!(2026-12-05 10:00 UTC),
    }
}

/// Run `sql` on the store's database, as another tool might have written it.
fn raw_sql(store: &Store, sql: &str) {
    let db = sqlite::open(store.root(), std::time::Duration::from_secs(5));
    db.write(|tx| {
        tx.execute_batch(sql)
            .map_err(|err| cw_sqlite::Error::sqlite("run test SQL on", db.path(), err))
    })
    .unwrap();
}

fn store() -> (cw_testkit::TempRoot, Store) {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let store = Store::open(temp.path().join("data"));
    (temp, store)
}

#[test]
fn an_item_written_reads_back_the_same() {
    let (_temp, store) = store();
    let mut drafted = item(2, Kind::Correction);
    drafted.draft = Some(Draft::try_from(serde_json::json!({"op": "edit"})).unwrap());
    drafted.state = State::Applied("STD-02@12".parse().unwrap());
    store
        .write(|tx| {
            tx.inbox().put(&item(1, Kind::Gap))?;
            tx.inbox().put(&drafted)
        })
        .unwrap();
    let snapshot = store.read().unwrap();
    let all: Vec<Item> = snapshot
        .inbox()
        .all()
        .unwrap()
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert_eq!(all, vec![item(1, Kind::Gap), drafted]);
}

#[test]
fn a_missing_store_reads_as_an_empty_inbox() {
    let (_temp, store) = store();
    let snapshot = store.read().unwrap();
    assert!(snapshot.inbox().all().unwrap().is_empty());
    assert!(snapshot.inbox().get(&ItemId::FIRST).unwrap().is_none());
}

#[test]
fn a_bad_row_is_isolated_beside_the_valid_items() {
    let (_temp, store) = store();
    store
        .write(|tx| tx.inbox().put(&item(1, Kind::Miss)))
        .unwrap();
    raw_sql(
        &store,
        "INSERT INTO inbox VALUES (5, 'c', 'nope', 'new', NULL, NULL, 't', NULL, NULL, NULL, 'open', NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z');",
    );
    let snapshot = store.read().unwrap();
    let all = snapshot.inbox().all().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[0].is_ok());
    let bad = all[1].as_ref().unwrap_err();
    assert_eq!(bad.locator, RecordLocator::Id(ItemId::try_from(5).unwrap()));
    assert!(matches!(bad.reason, BadRecordReason::Validation(_)));
    drop(snapshot);
    let last = store.write(|tx| tx.inbox().last_row()).unwrap();
    assert_eq!(last, Some(5), "a bad row's id is never reused");
}

#[test]
fn a_column_of_the_wrong_type_is_a_bad_row_not_a_failed_read() {
    let (_temp, store) = store();
    store
        .write(|tx| tx.inbox().put(&item(1, Kind::Gap)))
        .unwrap();
    // A table another tool rebuilt without STRICT, holding a number where
    // text belongs.
    raw_sql(
        &store,
        "CREATE TABLE loose (id INTEGER PRIMARY KEY, canon, kind, rule, repo, at, text, \
         quote, source, draft, state, outcome, filed, updated); \
         INSERT INTO loose SELECT * FROM inbox; DROP TABLE inbox; \
         ALTER TABLE loose RENAME TO inbox; \
         INSERT INTO inbox VALUES (2, 7, 'gap', 'new', NULL, NULL, 't', NULL, NULL, NULL, \
         'open', NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z');",
    );
    let snapshot = store.read().unwrap();
    let all = snapshot.inbox().all().unwrap();
    assert!(all[0].is_ok());
    let bad = all[1].as_ref().unwrap_err();
    assert_eq!(
        bad.reason,
        BadRecordReason::InvalidField {
            field: "canon",
            detail: String::from("is an integer, not text"),
        }
    );
}

#[test]
fn rows_with_unpaired_quotes_or_missing_drafts_are_isolated() {
    let (_temp, store) = store();
    store
        .write(|tx| tx.inbox().put(&item(1, Kind::Gap)))
        .unwrap();
    // The shipped schema accepts these rows. Pair validation precedes state
    // parsing, and missing drafts are reported before invalid timestamps.
    raw_sql(
        &store,
        "INSERT INTO inbox VALUES (2, 'c', 'gap', 'new', NULL, NULL, 't', NULL, NULL, NULL, \
         'drafted', NULL, 'bad time', '2026-12-05T10:00:00Z'); \
         INSERT INTO inbox VALUES (3, 'c', 'gap', 'new', NULL, NULL, 't', NULL, NULL, NULL, \
         'applied', 'STD-02@12', '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z'); \
         INSERT INTO inbox VALUES (4, 'c', 'correction', 'new', NULL, NULL, 't', '', NULL, NULL, \
         'bad state', NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z');",
    );
    let snapshot = store.read().unwrap();
    let all = snapshot.inbox().all().unwrap();
    assert_eq!(all.len(), 4);
    assert!(all[0].is_ok());
    for (row, number, field, detail) in [
        (&all[1], 2, "draft", "a drafted item holds its draft"),
        (&all[2], 3, "draft", "a applied item holds its draft"),
        (
            &all[3],
            4,
            "quote",
            "a quote and its source are stored together",
        ),
    ] {
        let bad = row.as_ref().unwrap_err();
        assert_eq!(
            bad.locator,
            RecordLocator::Id(ItemId::try_from(number).unwrap())
        );
        assert_eq!(
            bad.reason,
            BadRecordReason::InvalidField {
                field,
                detail: detail.to_owned(),
            }
        );
    }
    let one = snapshot
        .inbox()
        .get(&ItemId::try_from(2).unwrap())
        .unwrap()
        .unwrap();
    assert!(one.is_err());
}
