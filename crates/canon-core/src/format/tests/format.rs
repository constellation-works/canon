use crate::format::{Tree, index, standard_id};

#[test]
fn indexes_include_only_parseable_standard_root_files() {
    let valid = b"[R1]\nstate = 'live'\nadded = 'unknown'\norigin = 'seeded'\ncheck = 'review'\n";
    let tree = Tree::default()
        .with("STD-01-a/rules.toml", valid)
        .with("STD-02-b/rules.toml", b"not toml [")
        .with("notes/rules.toml", valid)
        .with("STD-03-c/sub/rules.toml", valid);
    let indexes = index::indexes(&tree);
    assert_eq!(indexes.len(), 1);
    assert_eq!(
        indexes["STD-01"],
        index::parse(std::str::from_utf8(valid).unwrap()).unwrap()
    );
}

#[test]
fn directory_naming_rule_accepts_valid_and_rejects_invalid() {
    assert_eq!(
        standard_id("STD-01-commit-messages").as_deref(),
        Some("STD-01")
    );
    assert_eq!(standard_id("STD-123-a-b2").as_deref(), Some("STD-123"));
    assert_eq!(
        standard_id("STD-99999999999-x").as_deref(),
        Some("STD-99999999999")
    );
    for invalid in ["STD-1-x", "STD-01-", "STD-01-Upper", "std-01-x"] {
        assert_eq!(standard_id(invalid), None, "{invalid}");
    }
}
