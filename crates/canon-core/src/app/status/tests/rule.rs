//! Pin distance and the upkeep count, on fixed inputs.
//!
//! STD-04 R23: pure pin-distance and change-count combinations impractical as clone fixtures.

use std::collections::BTreeMap;

use crate::app::status::Standard;
use crate::app::status::rule::{Recorded, changes, pins};
use crate::format::vendor::distance::Distance;

fn versions(pairs: &[(&str, u32)]) -> BTreeMap<String, u32> {
    pairs
        .iter()
        .map(|(id, version)| ((*id).to_owned(), *version))
        .collect()
}

#[test]
fn changes_sum_bumps_count_additions_and_ignore_removals() {
    let then = versions(&[("STD-01", 2), ("STD-02", 5), ("STD-03", 1)]);
    let now = versions(&[("STD-01", 4), ("STD-02", 5), ("STD-04", 3)]);
    assert_eq!(changes(&now, &then), 2 + 3);
    assert_eq!(changes(&now, &BTreeMap::new()), 4 + 5 + 3);
    assert_eq!(changes(&then, &now), 1);
}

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
