//! A bad row is listed beside the valid items and refused by every command
//! that names it (STD-02 R32).
//!
//! STD-04 R23: corrupt rows need direct store writes that no command can make.

use canon_store::contract::{ItemId, Kind};

use super::resolve::{CHANGE, file, fixture};
use crate::app::amend::Input;
use crate::app::inbox::{self, Command, Filter, Listed, Outcome, Resolution};

#[test]
fn a_bad_row_is_listed_and_refused_by_id() {
    let (_temp, runtime, origin) = fixture();
    let good = file(&runtime, &origin, Kind::Gap);
    canon_store::test_support::execute(
        runtime.state().store(),
        "INSERT INTO inbox VALUES (2, 'house', 'gap', 'STD-2 R1', NULL, NULL, 't', \
         NULL, NULL, NULL, 'open', NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z');",
    )
    .unwrap();
    let listed = inbox::exec(
        &runtime,
        &origin,
        Command::List(Filter {
            canon: Some(String::from("house")),
            dir: std::path::PathBuf::from("unread"),
            kind: None,
            state: None,
            all: false,
        }),
    )
    .into_parts()
    .0;
    let Ok(Outcome::Listed(Listed { items, bad, .. })) = listed else {
        panic!("{listed:?}");
    };
    assert_eq!(
        items.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
        vec![good]
    );
    assert_eq!(bad.len(), 1);
    let id = ItemId::try_from(2).unwrap();
    for command in [
        Command::Show(id.clone()),
        Command::Draft {
            id: id.clone(),
            input: Input::Json(CHANGE.as_bytes().to_vec()),
        },
        Command::Resolve {
            id: id.clone(),
            resolution: Resolution::Rejected(String::from("no")),
        },
        Command::Write {
            id,
            dir: std::path::PathBuf::from("."),
        },
    ] {
        let err = inbox::exec(&runtime, &origin, command)
            .into_parts()
            .0
            .unwrap_err();
        assert_eq!(err.code(), "item_bad");
    }
    let counted = inbox::unresolved(runtime.state(), "house").unwrap();
    assert_eq!((counted.gap, counted.bad), (1, 1));
    let next = file(&runtime, &origin, Kind::Gap);
    assert_eq!(next.number(), Some(3), "a bad row's id is not reused");
}

#[test]
fn a_drafted_row_without_a_draft_is_bad_and_cannot_be_applied() {
    let (_temp, runtime, origin) = fixture();
    let good = file(&runtime, &origin, Kind::Gap);
    canon_store::test_support::execute(
        runtime.state().store(),
        "INSERT INTO inbox VALUES (2, 'house', 'gap', 'new', NULL, NULL, 't', \
         NULL, NULL, NULL, 'drafted', NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z');",
    )
    .unwrap();
    let listed = inbox::exec(
        &runtime,
        &origin,
        Command::List(Filter {
            canon: Some(String::from("house")),
            dir: std::path::PathBuf::from("unread"),
            kind: None,
            state: None,
            all: true,
        }),
    )
    .into_parts()
    .0;
    let Ok(Outcome::Listed(Listed { items, bad, .. })) = listed else {
        panic!("{listed:?}");
    };
    assert_eq!(
        items.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
        vec![good]
    );
    assert_eq!(bad.len(), 1);
    assert_eq!(
        bad[0].reason.to_string(),
        "invalid field 'draft': a drafted item holds its draft"
    );
    let id = ItemId::try_from(2).unwrap();
    for command in [
        Command::Show(id.clone()),
        Command::Resolve {
            id: id.clone(),
            resolution: Resolution::Applied(String::from("STD-02@12")),
        },
    ] {
        let err = inbox::exec(&runtime, &origin, command)
            .into_parts()
            .0
            .unwrap_err();
        assert_eq!(err.code(), "item_bad");
    }
    let counted = inbox::unresolved(runtime.state(), "house").unwrap();
    assert_eq!((counted.gap, counted.bad), (1, 1));
}
