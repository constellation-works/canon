use crate::format::vendor::check::script;

fn lock() -> crate::format::vendor::lock::Lock {
    crate::format::vendor::lock::Lock::parse(concat!(
        "format = 1\ntool = \"canon\"\n[canon]\n",
        "url = \"url\"\nname = \"name\"\ncommit = \"commit\"\n"
    ))
    .unwrap()
}

#[test]
fn the_script_names_its_directory_and_climbs_to_the_root() {
    let text = script("docs/standards", "AGENTS.md", "block\n", &lock());

    assert!(text.starts_with("#!/bin/sh\n"));
    assert!(text.contains("vendored='docs/standards'\ninstruction='AGENTS.md'\n"));
    assert!(text.contains("root=$(CDPATH= cd -- \"$here/../..\" && pwd)"));
    assert!(!text.contains("@PATH@") && !text.contains("@UP@"));
}

#[test]
fn a_quote_in_a_path_stays_one_word() {
    let text = script("it's", "docs/A.md", "block\n", &lock());

    assert!(text.contains("vendored='it'\\''s'\ninstruction='docs/A.md'\n"));
    assert!(text.contains("\"$here/..\""));
}
