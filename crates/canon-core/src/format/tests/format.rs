use crate::format::standard_id;

#[test]
fn standard_id_accepts_valid_directories_and_rejects_invalid_ones() {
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
