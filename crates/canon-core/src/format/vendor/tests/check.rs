//! STD-04 R23: script text is compared in memory; a CLI run writes it into a repository.

use crate::format::vendor::check::script;
use crate::format::vendor::checksum;

#[test]
fn the_script_names_its_directory_and_climbs_to_the_root() {
    let text = script("docs/standards", "AGENTS.md", "block\n", "lock\n");

    assert!(text.starts_with("#!/bin/sh\n"));
    assert!(text.contains("vendored='docs/standards'\ninstruction='AGENTS.md'\n"));
    assert!(text.contains("root=$(CDPATH= cd -- \"$here/../..\" && pwd)"));
    assert!(!text.contains("@PATH@") && !text.contains("@UP@"));
}

#[test]
fn a_quote_in_a_path_stays_one_word() {
    let text = script("it's", "docs/A.md", "block\n", "lock\n");

    assert!(text.contains("vendored='it'\\''s'\ninstruction='docs/A.md'\n"));
    assert!(text.contains("\"$here/..\""));
}

#[test]
fn the_script_names_the_lock_it_was_generated_with() {
    let one = script("docs/standards", "AGENTS.md", "block\n", "lock one\n");
    let two = script("docs/standards", "AGENTS.md", "block\n", "lock two\n");
    let bound = |text: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix("# canon-lock-sha256: "))
            .map(ToOwned::to_owned)
    };

    assert_eq!(
        bound(&one).as_deref(),
        Some(checksum::digest(b"lock one\n").as_str())
    );
    assert_ne!(bound(&one), bound(&two));
    assert!(!one.contains("@LOCK_HASH@"));
}
