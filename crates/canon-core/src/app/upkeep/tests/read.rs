//! How a pass reads its sources: an inbox item's state and rule as the
//! kinds see them, a deviation's pattern at any version, and the inbox's
//! bad rows counted, not lost.
//!
//! STD-04 R23: corrupt rows and escaped patterns need inputs that commands cannot write.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up a repository with files and git; production code may not"
)]

use canon_store::Store;
use canon_store::contract::{Item, ItemId, Kind, Line, RuleRef, State as Stored, Text};
use cw_testkit::TempRoot;
use std::ffi::OsString;
use std::path::Path;
use time::OffsetDateTime;

use crate::app::upkeep::read::{item, unversioned};
use crate::app::upkeep::rule::{Filed, Held};
use crate::app::upkeep::{self, Command, Outcome};
use crate::{Origin, Runtime, State, Surface};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The fixture canon, named `example`.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// An item of `kind` about `rule` in `state`.
fn stored(kind: Kind, rule: &str, state: Stored) -> Item {
    Item {
        id: ItemId::FIRST,
        canon: Line::new("canon", "example").unwrap(),
        kind,
        rule: rule.parse::<RuleRef>().unwrap(),
        repo: None,
        at: None,
        text: Text::new("text", String::from("t")).unwrap(),
        said: None,
        draft: None,
        state,
        filed: OffsetDateTime::UNIX_EPOCH,
        updated: OffsetDateTime::UNIX_EPOCH,
    }
}

/// Copy `from` to `to`, recursively.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn a_drafted_item_is_open_a_rejected_one_rejected_and_an_end_state_closed() {
    let reason = || Text::new("reason", String::from("no")).unwrap();
    for (state, held) in [
        (Stored::Open, Held::Open),
        (Stored::Drafted, Held::Open),
        (Stored::Rejected(reason()), Held::Rejected),
        (Stored::Applied("STD-02@2".parse().unwrap()), Held::Closed),
    ] {
        let found = item(&stored(Kind::Gap, "STD-02@1 §R4", state.clone())).unwrap();
        assert_eq!(found.held, held, "{state:?}");
        assert_eq!(found.rule, (String::from("STD-02"), 4));
        assert_eq!(found.kind, Filed::Gap);
    }
    let correction = item(&stored(Kind::Correction, "STD-02@1 §R4", Stored::Open)).unwrap();
    assert_eq!(correction.kind, Filed::Correction);
}

#[test]
fn an_item_naming_no_rule_of_a_standard_is_left_out() {
    for rule in ["new", "STD-02@1 new"] {
        assert_eq!(item(&stored(Kind::Gap, rule, Stored::Open)), None, "{rule}");
    }
}

#[test]
fn a_deviation_pattern_matches_the_rule_at_any_version_and_escapes_the_rest() {
    assert_eq!(
        unversioned("STD-01@1 §R3"),
        "STD-01(@[0-9]+)? §R3([^0-9]|$)"
    );
    assert_eq!(
        unversioned("STD-01@12 §R3 (a.b)"),
        "STD-01(@[0-9]+)? §R3 \\(a\\.b\\)([^0-9]|$)"
    );
    assert_eq!(
        unversioned("me@x"),
        "me@x([^0-9]|$)",
        "an @ before no digit is kept"
    );
}

#[test]
fn a_pass_counts_the_inbox_rows_it_cannot_read() {
    let temp = TempRoot::new("CANON").unwrap();
    let dir = temp.path().join("canon");
    copy(Path::new(CANON), &dir);
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "canon",
        ],
    ] {
        let out = temp
            .command("git")
            .arg("-C")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }
    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    canon_store::test_support::execute(
        runtime.state().store(),
        "INSERT INTO inbox VALUES (1, 'example', 'gap', 'STD-2 R1', NULL, NULL, 't', \
         NULL, NULL, NULL, 'open', NULL, '2026-12-05T10:00:00Z', '2026-12-05T10:00:00Z');",
    )
    .unwrap();
    let origin = Origin::new(Surface::CLI, None);
    let command = Command::Pass {
        dir,
        rev: None,
        clones: None,
    };
    let (outcome, _) = upkeep::exec(&runtime, &origin, command).into_parts();
    let Ok(Outcome::Passed(pass)) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(pass.inbox_bad, 1);
}
