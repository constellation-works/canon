//! Filing through the app: the canon a directory names, and ids.
//!
//! STD-04 R23: declaration-format cases as direct calls without a process per case.

#![expect(
    clippy::disallowed_methods,
    reason = "a test writes a canon.toml fixture; production code may not"
)]

use canon_store::contract::{ItemId, Kind};

use super::resolve::{fixture, new};
use crate::app::inbox::{self, Command, Outcome};

#[test]
fn an_item_takes_its_canon_from_the_directory_or_is_refused() {
    let (temp, runtime, origin) = fixture();
    let dir = temp.path().join("canon");
    std::fs::create_dir(&dir).unwrap();
    let mut item = new(Kind::Gap);
    item.canon = None;
    item.dir = dir.clone();
    let (outcome, _) = inbox::exec(&runtime, &origin, Command::File(item.clone())).into_parts();
    assert_eq!(outcome.unwrap_err().code(), "canon_unknown");
    std::fs::write(
        dir.join("canon.toml"),
        "[canon]\nformat = 1\nname = \"house\"\n",
    )
    .unwrap();
    let (outcome, _) = inbox::exec(&runtime, &origin, Command::File(item)).into_parts();
    let Ok(Outcome::Changed { item, .. }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!((item.id, item.canon.as_str()), (ItemId::FIRST, "house"));
}

#[test]
fn a_format_two_canon_is_named_and_an_unknown_format_is_refused_by_name() {
    let (temp, runtime, origin) = fixture();
    let dir = temp.path().join("canon");
    std::fs::create_dir(&dir).unwrap();
    let mut item = new(Kind::Gap);
    item.canon = None;
    item.dir = dir.clone();
    std::fs::write(
        dir.join("canon.toml"),
        "[canon]\nformat = 2\nname = \"house\"\n\n[canon.charter]\nstandard_min = 1\n",
    )
    .unwrap();
    let (outcome, _) = inbox::exec(&runtime, &origin, Command::File(item.clone())).into_parts();
    let Ok(Outcome::Changed { item, .. }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(item.canon.as_str(), "house");

    std::fs::write(
        dir.join("canon.toml"),
        "[canon]\nformat = 99\nname = \"house\"\n",
    )
    .unwrap();
    let mut item = new(Kind::Gap);
    item.canon = None;
    item.dir = dir;
    let (outcome, _) = inbox::exec(&runtime, &origin, Command::File(item)).into_parts();
    let error = outcome.unwrap_err();
    assert_eq!(error.code(), "format_unsupported");
    assert!(error.to_string().contains("format 99"));
}

#[test]
fn a_refused_item_creates_no_store() {
    let (temp, runtime, origin) = fixture();
    let mut item = new(Kind::Correction);
    item.quote = None;
    let (outcome, _) = inbox::exec(&runtime, &origin, Command::File(item)).into_parts();
    assert_eq!(outcome.unwrap_err().code(), "invalid_input");
    assert!(!temp.path().join("data").join("store.db").exists());
}
