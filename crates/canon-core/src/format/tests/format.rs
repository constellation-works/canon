use crate::format::{standard_id, toml_error_line, toml_string};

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

#[test]
fn toml_string_escapes_quotes_backslashes_and_controls_only() {
    assert_eq!(toml_string("plain"), "\"plain\"");
    assert_eq!(toml_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(
        toml_string("line\nTab\tDel\u{7f}"),
        "\"line\\u000ATab\\u0009Del\\u007F\""
    );
    assert_eq!(toml_string("café — 名"), "\"café — 名\"");
}

#[test]
fn toml_error_line_turns_a_multi_line_toml_error_into_one_line() {
    assert_eq!(
        toml_error_line("  one\n\ttwo   three\r\nfour  "),
        "one two three four"
    );
    let err = toml::from_str::<toml::Table>("a = 1\nb = ").expect_err("a dangling value");
    assert!(err.to_string().contains('\n'), "the error spans lines");
    assert_eq!(
        toml_error_line(&err.to_string()),
        "TOML parse error at line 2, column 5 | 2 | b = | ^ string values must be quoted, expected literal string"
    );
}
