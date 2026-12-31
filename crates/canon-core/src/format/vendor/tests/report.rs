//! STD-04 R23: pure lock, changelog and drift combinations impractical as adopter repositories.

use std::collections::{BTreeMap, BTreeSet};

use crate::format::Tree;
use crate::format::config::Deviation;
use crate::format::vendor::Standard;
use crate::format::vendor::report::{
    Change, Changed, Script, changelog, deviations, drift, pins, scripts,
};

fn standard(version: u32) -> Standard {
    Standard {
        id: "STD-01".to_owned(),
        directory: "STD-01-x".to_owned(),
        version,
        title: "X".to_owned(),
        tree: String::new(),
    }
}

#[test]
fn pins_come_from_the_lock_or_either_layout() {
    let lock = Tree::default().with(
        "canon.lock",
        b"format = 1\ntool = \"t\"\n[canon]\nurl = \"u\"\nname = \"n\"\ncommit = \"c\"\n\
          [[standard]]\nid = \"STD-01\"\nversion = 4\ntree = \"t\"\n",
    );
    let layouts = Tree::default()
        .with("STD-01-x/STD-01.md", b"---\nversion: 2\n---\n")
        .with("STD-03-y.md", b"---\nversion: 5\n---\n")
        .with("STD-01-x/why.md", b"---\nversion: 9\n---\n");

    assert_eq!(pins(&lock), Ok(BTreeMap::from([("STD-01".to_owned(), 4)])));
    assert_eq!(
        pins(&layouts),
        Ok(BTreeMap::from([
            ("STD-01".to_owned(), 2),
            ("STD-03".to_owned(), 5)
        ]))
    );
}

#[test]
fn a_lock_of_a_later_format_gives_no_pins_and_names_its_format() {
    let rules = b"---\nversion: 2\n---\n";
    let later = Tree::default()
        .with("canon.lock", b"format = 3\ntool = \"t\"\n")
        .with("STD-01-x/STD-01.md", rules);
    let broken = Tree::default()
        .with("canon.lock", b"not a lock\n")
        .with("STD-01-x/STD-01.md", rules);

    assert_eq!(pins(&later), Err(3));
    assert_eq!(
        pins(&broken),
        Ok(BTreeMap::from([("STD-01".to_owned(), 2)])),
        "a lock that is not of a later format still reads from the rules files"
    );
}

#[test]
fn the_changelog_between_pins_is_listed_in_version_order() {
    let new = Tree::default().with(
        "STD-01-x/CHANGELOG.md",
        b"- v4 (2026-01-04): d\n- v3 (2026-01-03): c\n- v2 (2026-01-02): b\n",
    );
    let before = BTreeMap::from([("STD-01".to_owned(), 2)]);

    let entries = changelog(&before, &[standard(4)], &new);

    let versions: Vec<u32> = entries.iter().map(|entry| entry.version).collect();
    assert_eq!(versions, [3, 4]);
    assert!(changelog(&BTreeMap::new(), &[standard(4)], &new).is_empty());
}

#[test]
fn added_changed_and_removed_check_scripts_are_listed() {
    let old = Tree::default()
        .with("STD-01-x/checks/a.sh", b"a")
        .with("STD-01-x/checks/b.sh", b"b")
        .with("STD-01-x/checks/gone.py", b"g");
    let new = Tree::default()
        .with("STD-01-x/checks/a.sh", b"a")
        .with("STD-01-x/checks/b.sh", b"B")
        .with("STD-01-x/checks/c.sh", b"c")
        .with("STD-01-x/why.md", b"w");

    assert_eq!(
        scripts(&old, &new),
        [
            Script {
                path: "STD-01-x/checks/b.sh".to_owned(),
                change: Change::Changed
            },
            Script {
                path: "STD-01-x/checks/c.sh".to_owned(),
                change: Change::Added
            },
            Script {
                path: "STD-01-x/checks/gone.py".to_owned(),
                change: Change::Removed
            },
        ]
    );
    assert!(scripts(&old, &old).is_empty(), "no change says nothing");
}

#[test]
fn drift_compares_only_the_standards_the_adopter_pins() {
    let adopter = Tree::default()
        .with("STD-01-x/checks/a.sh", b"a")
        .with("STD-01-x/checks/old.sh", b"o");
    let canon = Tree::default()
        .with("STD-01-x/checks/a.sh", b"A")
        .with("STD-02-y/checks/other.sh", b"o");
    let ids = BTreeSet::from(["STD-01".to_owned()]);

    assert_eq!(
        drift(&adopter, &canon, &ids),
        [
            Script {
                path: "STD-01-x/checks/a.sh".to_owned(),
                change: Change::Changed
            },
            Script {
                path: "STD-01-x/checks/old.sh".to_owned(),
                change: Change::Removed
            },
        ]
    );
}

#[test]
fn a_deviation_is_listed_when_its_rule_changed_after_its_version() {
    let new = Tree::default().with(
        "STD-01-x/rules.toml",
        b"[R1]\nstate = \"live\"\nadded = { version = 1, date = \"2026-01-01\" }\n\
          changed = { version = 3, date = \"2026-01-03\" }\norigin = \"unrecorded\"\n\
          check = \"review\"\n",
    );
    let deviation = |rule: &str| Deviation {
        rule: rule.to_owned(),
        decision: "d.md".to_owned(),
        ..Deviation::default()
    };

    let changed = deviations(
        &[
            deviation("STD-01@2 §R1"),
            deviation("STD-01@3 §R1"),
            deviation("STD-01@1 §R2"),
        ],
        &[standard(3)],
        &new,
    );

    assert_eq!(
        changed,
        [Changed {
            rule: "STD-01@2 §R1".to_owned(),
            decision: "d.md".to_owned(),
            version: 3
        }]
    );
}

#[test]
fn reissued_number_deviations_at_or_below_until_are_not_compared_to_new_standard() {
    let lock =
        b"format = 2\ntool = \"t\"\n\n[canon]\nurl = \"u\"\nname = \"n\"\ncommit = \"c\"\n\n\
                 [forward]\n\n[renumbering]\ndate = \"2027-01-14\"\n\
                 map = { \"STD-09\" = \"STD-08\" }\nuntil = { \"STD-08\" = 4 }\n\n\
                 [[standard]]\nid = \"STD-08\"\nversion = 6\ntree = \"t\"\n";
    let new = Tree::default().with("canon.lock", lock).with(
        "STD-08-new/rules.toml",
        b"[R1]\nstate = \"live\"\nadded = { version = 5, date = \"2027-01-14\" }\n\
          changed = { version = 6, date = \"2027-01-20\" }\norigin = \"unrecorded\"\n\
          check = \"review\"\n",
    );
    let reissued = Standard {
        id: "STD-08".to_owned(),
        directory: "STD-08-new".to_owned(),
        version: 6,
        title: "New".to_owned(),
        tree: String::new(),
    };
    let deviation = |rule: &str| Deviation {
        rule: rule.to_owned(),
        decision: "d.md".to_owned(),
        ..Deviation::default()
    };

    let changed = deviations(
        &[
            deviation("STD-08@2 §R1"),
            deviation("STD-08@4 §R1"),
            deviation("STD-08@5 §R1"),
            deviation("STD-08@6 §R1"),
        ],
        &[reissued],
        &new,
    );

    assert_eq!(
        changed,
        [Changed {
            rule: "STD-08@5 §R1".to_owned(),
            decision: "d.md".to_owned(),
            version: 6
        }]
    );
}
