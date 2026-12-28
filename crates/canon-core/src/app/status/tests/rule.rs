//! Pin distance, on fixed inputs.
//!
//! STD-04 R23: pure pin-distance combinations impractical as clone fixtures.

use crate::app::status::Standard;
use crate::app::status::rule::{Recorded, pins};
use crate::format::vendor::distance::Distance;

#[test]
fn a_pin_compares_its_tree_only_when_it_records_one() {
    let standards = vec![Standard {
        id: "STD-01".to_owned(),
        version: Some(3),
        tree: "aaa".to_owned(),
    }];
    let pin = |version, tree: Option<&str>| Recorded {
        id: "STD-01".to_owned(),
        version,
        tree: tree.map(str::to_owned),
    };
    let found = pins(
        vec![
            pin(3, Some("aaa")),
            pin(3, Some("bbb")),
            pin(3, None),
            pin(2, None),
            Recorded {
                id: "STD-09".to_owned(),
                version: 1,
                tree: None,
            },
        ],
        &standards,
    );
    let distances: Vec<Distance> = found.iter().map(|pin| pin.distance).collect();
    assert_eq!(
        distances,
        [
            Distance::Current,
            Distance::Editorial,
            Distance::Current,
            Distance::Behind,
            Distance::Missing
        ]
    );
    assert_eq!(found[4].canon, None);
}

#[test]
fn a_canon_standard_with_no_version_is_unreadable() {
    let standards = vec![Standard {
        id: "STD-01".to_owned(),
        version: None,
        tree: "aaa".to_owned(),
    }];
    let found = pins(
        vec![Recorded {
            id: "STD-01".to_owned(),
            version: 1,
            tree: Some("aaa".to_owned()),
        }],
        &standards,
    );
    assert_eq!(found[0].distance, Distance::Unreadable);
    assert_eq!(found[0].canon, None);
}
