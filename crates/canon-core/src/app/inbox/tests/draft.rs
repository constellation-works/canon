//! Drafting through the app: the amend app's checks of a change's shape.
//!
//! STD-04 R23: malformed draft inputs as one table without a process per case.

use canon_store::contract::{Kind, StateName};

use super::resolve::{file, fixture};
use crate::app::amend::Input;
use crate::app::inbox::{self, Command, Outcome};

#[test]
fn a_draft_is_checked_as_an_amend_input_and_can_be_replaced() {
    let (_temp, runtime, origin) = fixture();
    let id = file(&runtime, &origin, Kind::Gap);
    let draft = |json: &str| Command::Draft {
        id: id.clone(),
        input: Input::Json(json.as_bytes().to_vec()),
    };
    for bad in [
        "[]",
        "{\"op\":\"teleport\"}",
        "{\"op\":\"change\"}",
        "not json",
    ] {
        let (outcome, _) = inbox::exec(&runtime, &origin, draft(bad)).into_parts();
        assert_eq!(outcome.unwrap_err().code(), "invalid_input", "{bad}");
    }
    let good = concat!(
        r#"{"op":"change","standard":"STD-02","expect_version":1,"rule":"R1","#,
        r#""text":"A TODO MUST name its item.","why":"Narrower.","changelog":"R1 narrowed."}"#,
    );
    for _ in 0..2 {
        let (outcome, _) = inbox::exec(&runtime, &origin, draft(good)).into_parts();
        let Ok(Outcome::Changed { item, .. }) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(item.state.name(), StateName::Drafted);
        assert_eq!(item.draft.unwrap().as_map()["op"], "change");
    }
}

#[test]
fn a_correction_s_quote_is_refused_in_its_draft_and_the_item_stays_open() {
    let (_temp, runtime, origin) = fixture();
    let id = file(&runtime, &origin, Kind::Correction);
    let carrying = concat!(
        r#"{"op":"change","standard":"STD-02","expect_version":1,"rule":"R1","#,
        r#""text":"A TODO MUST name its item.","why":"Asked to Say which.","changelog":"R1."}"#,
    );
    let command = Command::Draft {
        id: id.clone(),
        input: Input::Json(carrying.as_bytes().to_vec()),
    };
    let (outcome, _) = inbox::exec(&runtime, &origin, command).into_parts();
    assert_eq!(outcome.unwrap_err().code(), "item_quote_in_draft");
    let (outcome, _) = inbox::exec(&runtime, &origin, Command::Show(id)).into_parts();
    let Ok(Outcome::Shown(item)) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(item.state.name(), StateName::Open);
    assert!(item.draft.is_none());
}
