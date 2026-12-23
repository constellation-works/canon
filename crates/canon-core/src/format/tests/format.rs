//! STD-04 R23: how a parser error escapes a value it quotes, and which place it
//! gives, vary by input in ways no single command shows.

use crate::format::{standard_id, toml_error, toml_string};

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
fn a_toml_error_says_where_and_why_in_one_line_and_never_quotes_the_file() {
    #[derive(Debug, serde::Deserialize)]
    struct Shape {
        #[serde(rename = "list")]
        _list: Vec<String>,
    }
    for (text, line) in [
        (
            "a = 1\nb = ",
            "TOML parse error at line 2, column 5: string values must be quoted, expected literal string",
        ),
        (
            "\"é\" = \"hunter2\nb = 1\n",
            "TOML parse error at line 1, column 15: invalid basic string, expected `\"`",
        ),
        (
            "\nlist = \"say \\\"hunter2\\\" \\\\\"\n",
            "TOML parse error at line 2, column 8: invalid type: a string, expected a sequence in `list`",
        ),
    ] {
        let err = toml::from_str::<Shape>(text).expect_err(text);
        assert_eq!(toml_error(text, err), line);
    }
}
