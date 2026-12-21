//! STD-04 R23: pure item validation, id overflow and state-transition tables below the store.

use canon_store::contract::{Draft, Item, ItemId, Kind, State, StateName};
use std::path::PathBuf;
use time::OffsetDateTime;

use crate::app::inbox::Error;
use crate::app::inbox::rule::{self, Filter, NewItem, Resolution};

fn new(kind: Kind) -> NewItem {
    NewItem {
        canon: Some(String::from("c")),
        dir: PathBuf::from("."),
        kind,
        rule: String::from("STD-02@11 §R32"),
        repo: None,
        at: None,
        text: String::from("t"),
        quote: (kind == Kind::Correction).then(|| String::from("q")),
        source: (kind == Kind::Correction).then(|| String::from("s")),
    }
}

fn filed(kind: Kind) -> Item {
    rule::item(new(kind), "c", ItemId::FIRST, OffsetDateTime::UNIX_EPOCH).unwrap()
}

fn draft() -> Draft {
    Draft::try_from(serde_json::json!({"op": "editorial"})).unwrap()
}

fn code(result: Result<Item, Error>) -> &'static str {
    result.unwrap_err().code()
}

#[test]
fn a_correction_needs_its_quote_and_source_and_no_other_kind_takes_them() {
    let mut bare = new(Kind::Correction);
    bare.source = None;
    let now = OffsetDateTime::UNIX_EPOCH;
    assert_eq!(
        code(rule::item(bare, "c", ItemId::FIRST, now)),
        "invalid_input"
    );
    let mut quoted = new(Kind::Gap);
    quoted.quote = Some(String::from("q"));
    assert_eq!(
        code(rule::item(quoted, "c", ItemId::FIRST, now)),
        "invalid_input"
    );
    assert!(filed(Kind::Correction).said.is_some());
}

#[test]
fn a_miss_names_a_rule_and_a_gap_may_name_none() {
    let now = OffsetDateTime::UNIX_EPOCH;
    for rule_text in ["new", "STD-02@11 new"] {
        let mut miss = new(Kind::Miss);
        miss.rule = String::from(rule_text);
        assert_eq!(
            code(rule::item(miss, "c", ItemId::FIRST, now)),
            "invalid_input"
        );
        let mut gap = new(Kind::Gap);
        gap.rule = String::from(rule_text);
        assert!(rule::item(gap, "c", ItemId::FIRST, now).is_ok());
    }
}

#[test]
fn the_next_id_follows_the_highest_row_and_stops_at_the_maximum() {
    assert_eq!(rule::next_id(None), Some(ItemId::FIRST));
    assert_eq!(rule::next_id(Some(41)).and_then(|id| id.number()), Some(42));
    assert_eq!(rule::next_id(Some(i64::MAX)), None);
}

#[test]
fn applied_needs_a_draft_and_an_end_state_never_changes() {
    let now = OffsetDateTime::UNIX_EPOCH;
    let applied = || Resolution::Applied(String::from("STD-02@12"));
    assert_eq!(
        code(rule::resolved(filed(Kind::Gap), applied(), now)),
        "item_not_drafted"
    );
    let drafted = rule::drafted(filed(Kind::Gap), draft(), now).unwrap();
    let done = rule::resolved(drafted, applied(), now).unwrap();
    assert_eq!(done.state.name(), StateName::Applied);
    for resolution in [
        applied(),
        Resolution::Rejected(String::from("r")),
        Resolution::Covered(String::from("STD-02 §R1")),
    ] {
        assert_eq!(
            code(rule::resolved(done.clone(), resolution, now)),
            "item_closed"
        );
    }
    assert_eq!(
        code(rule::drafted(done.clone(), draft(), now)),
        "item_closed"
    );
    assert_eq!(rule::draft_of(&done).unwrap_err().code(), "item_closed");
}

#[test]
fn a_resolution_parses_its_outcome() {
    let now = OffsetDateTime::UNIX_EPOCH;
    for resolution in [
        Resolution::Covered(String::from("STD-02")),
        Resolution::Rejected(String::from("  ")),
    ] {
        assert_eq!(
            code(rule::resolved(filed(Kind::Gap), resolution, now)),
            "invalid_input"
        );
    }
}

#[test]
fn a_listing_without_a_state_hides_end_states_unless_all() {
    let now = OffsetDateTime::UNIX_EPOCH;
    let open = filed(Kind::Gap);
    let closed = rule::resolved(
        filed(Kind::Miss),
        Resolution::Rejected(String::from("r")),
        now,
    )
    .unwrap();
    let filter = Filter {
        canon: None,
        dir: PathBuf::from("unread"),
        kind: None,
        state: None,
        all: false,
    };
    assert!(rule::selects(&filter, Some("c"), &open));
    assert!(!rule::selects(&filter, Some("c"), &closed));
    assert!(!rule::selects(&filter, Some("other"), &open));
    let all = Filter {
        all: true,
        ..filter.clone()
    };
    assert!(rule::selects(&all, None, &closed));
    let rejected = Filter {
        kind: Some(Kind::Miss),
        state: Some(StateName::Rejected),
        ..filter.clone()
    };
    assert!(rule::selects(&rejected, None, &closed));
    assert!(!rule::selects(&rejected, None, &open));
}

#[test]
fn status_counts_unresolved_items_of_its_canon_and_names_the_oldest() {
    let now = OffsetDateTime::UNIX_EPOCH;
    let mut second = filed(Kind::Correction);
    second.id = ItemId::try_from(2).unwrap();
    second.filed = now + time::Duration::hours(1);
    let mut other = filed(Kind::Gap);
    other.canon = canon_store::contract::Line::new("canon", "other").unwrap();
    let closed = rule::resolved(
        filed(Kind::Miss),
        Resolution::Rejected(String::from("r")),
        now,
    )
    .unwrap();
    let rows = vec![Ok(second), Ok(filed(Kind::Gap)), Ok(other), Ok(closed)];
    let counts = rule::unresolved(rows, "c");
    assert_eq!((counts.gap, counts.miss, counts.correction), (1, 0, 1));
    let oldest = counts.oldest.unwrap();
    assert_eq!((oldest.id, oldest.kind), (ItemId::FIRST, Kind::Gap));
}

#[test]
fn a_draft_never_carries_a_corrections_quote() {
    let mut correction = new(Kind::Correction);
    correction.quote = Some(String::from("Say  which\nitem"));
    let item = rule::item(correction, "c", ItemId::FIRST, OffsetDateTime::UNIX_EPOCH).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH;
    for carrying in [
        serde_json::json!({"op": "change", "why": "As said: say which item."}),
        serde_json::json!({"op": "add", "refs": [{"note": "SAY WHICH  ITEM"}]}),
        serde_json::json!({"op": "add", "rules": {"say which item": 1}}),
    ] {
        let draft = Draft::try_from(carrying.clone()).unwrap();
        assert_eq!(
            code(rule::drafted(item.clone(), draft.clone(), now)),
            "item_quote_in_draft",
            "{carrying}"
        );
        // A stored draft that carries it, however it got there, is not
        // handed to amend either.
        let mut stored = item.clone();
        stored.draft = Some(draft);
        stored.state = State::Drafted;
        assert_eq!(
            rule::draft_of(&stored).unwrap_err().code(),
            "item_quote_in_draft"
        );
    }
    let own_words = Draft::try_from(serde_json::json!({"why": "Name the item."})).unwrap();
    assert!(rule::drafted(item.clone(), own_words, now).is_ok());
    // Another kind has no quote to keep out.
    let draft = Draft::try_from(serde_json::json!({"why": "say which item"})).unwrap();
    assert!(rule::drafted(filed(Kind::Gap), draft, now).is_ok());
}
