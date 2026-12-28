//! Each kind filed, drafted and resolved to each end state, and every
//! illegal transition refused with its code (docs/design/0-canon/2_design.md
//! §15).
//!
//! STD-04 R23: the full kind by end-state transition table without a process per step.

use canon_store::Store;
use canon_store::contract::{ItemId, Kind, StateName};
use cw_testkit::TempRoot;
use std::path::PathBuf;

use crate::app::amend::Input;
use crate::app::inbox::{self, Command, NewItem, Outcome, Resolution};
use crate::{Origin, Runtime, State, Surface};

/// A change of STD-02 §R1: an amend input of the right shape.
pub(super) const CHANGE: &str = concat!(
    r#"{"op":"change","standard":"STD-02","expect_version":1,"rule":"R1","#,
    r#""text":"A TODO MUST name its item.","why":"Narrower.","changelog":"R1 narrowed."}"#,
);

pub(super) fn fixture() -> (TempRoot, Runtime, Origin) {
    let temp = TempRoot::new("CANON").unwrap();
    let data = temp.path().join("data");
    let runtime = Runtime::new(&data, State::new(Store::open(&data)));
    (temp, runtime, Origin::new(Surface::CLI, None))
}

pub(super) fn new(kind: Kind) -> NewItem {
    NewItem {
        canon: Some(String::from("house")),
        dir: PathBuf::from("."),
        kind,
        rule: String::from("STD-02@1 §R1"),
        repo: Some(String::from("canon")),
        at: Some(String::from("src/lib.rs:7")),
        text: String::from("the rule did not say which"),
        quote: (kind == Kind::Correction).then(|| String::from("say which")),
        source: (kind == Kind::Correction).then(|| String::from("session s-1")),
    }
}

pub(super) fn file(runtime: &Runtime, origin: &Origin, kind: Kind) -> ItemId {
    match inbox::exec(runtime, origin, Command::File(new(kind)))
        .into_parts()
        .0
    {
        Ok(Outcome::Changed { item, .. }) => item.id,
        other => panic!("{other:?}"),
    }
}

fn run(runtime: &Runtime, origin: &Origin, command: Command) -> Result<StateName, &'static str> {
    match inbox::exec(runtime, origin, command).into_parts().0 {
        Ok(Outcome::Changed { item, .. }) => Ok(item.state.name()),
        Ok(other) => panic!("{other:?}"),
        Err(err) => Err(err.code()),
    }
}

fn draft(id: ItemId) -> Command {
    Command::Draft {
        id,
        input: Input::Json(CHANGE.as_bytes().to_vec()),
    }
}

fn resolve(id: ItemId, resolution: Resolution) -> Command {
    Command::Resolve { id, resolution }
}

#[test]
fn each_kind_reaches_each_end_state() {
    let (_temp, runtime, origin) = fixture();
    let ends = [
        (
            true,
            Resolution::Applied(String::from("STD-02@2")),
            StateName::Applied,
        ),
        (
            false,
            Resolution::Rejected(String::from("too narrow")),
            StateName::Rejected,
        ),
        (
            true,
            Resolution::Rejected(String::from("too narrow")),
            StateName::Rejected,
        ),
        (
            false,
            Resolution::Covered(String::from("STD-02 §R4")),
            StateName::Covered,
        ),
        (
            true,
            Resolution::Covered(String::from("STD-02 §R4")),
            StateName::Covered,
        ),
    ];
    for kind in [Kind::Gap, Kind::Miss, Kind::Correction] {
        for (drafted, resolution, end) in ends.clone() {
            let id = file(&runtime, &origin, kind);
            if drafted {
                assert_eq!(
                    run(&runtime, &origin, draft(id.clone())),
                    Ok(StateName::Drafted)
                );
            }
            assert_eq!(
                run(&runtime, &origin, resolve(id.clone(), resolution)),
                Ok(end),
                "{kind}"
            );
        }
    }
}

#[test]
fn illegal_transitions_are_refused_with_stable_codes() {
    let (_temp, runtime, origin) = fixture();
    let id = file(&runtime, &origin, Kind::Gap);
    let applied = || Resolution::Applied(String::from("STD-02@2"));
    assert_eq!(
        run(&runtime, &origin, resolve(id.clone(), applied())),
        Err("item_not_drafted")
    );
    let write = || Command::Write {
        id: id.clone(),
        dir: PathBuf::from("."),
    };
    assert_eq!(
        inbox::exec(&runtime, &origin, write())
            .into_parts()
            .0
            .unwrap_err()
            .code(),
        "item_not_drafted"
    );
    let rejected = Resolution::Rejected(String::from("no"));
    assert_eq!(
        run(&runtime, &origin, resolve(id.clone(), rejected.clone())),
        Ok(StateName::Rejected)
    );
    assert_eq!(
        run(&runtime, &origin, resolve(id.clone(), rejected)),
        Err("item_closed")
    );
    assert_eq!(
        run(&runtime, &origin, draft(id.clone())),
        Err("item_closed")
    );
    assert_eq!(
        inbox::exec(&runtime, &origin, write())
            .into_parts()
            .0
            .unwrap_err()
            .code(),
        "item_closed"
    );
    let missing = ItemId::try_from(99).unwrap();
    assert_eq!(
        run(&runtime, &origin, draft(missing.clone())),
        Err("item_not_found")
    );
    assert_eq!(
        inbox::exec(&runtime, &origin, Command::Show(missing.clone()))
            .into_parts()
            .0
            .unwrap_err()
            .code(),
        "item_not_found"
    );
}
