//! The config path boundary and its shared plain-segment rule.
//! STD-04 R23: refusal rows parse in-memory TOML; a CLI run needs a file per case.

use crate::format::config::{Refusal, beneath, parse};
use crate::format::{config, is_plain_segment};

const ADOPT: &str = "canon = \"u\"\nstandards = [\"STD-01\"]\n";

#[test]
fn plain_segments_accept_names_and_reject_reserved_segments() {
    for segment in ["std", "STD-01-x"] {
        assert!(is_plain_segment(segment), "{segment}");
    }
    for segment in ["", ".", "..", ".git", ".GiT"] {
        assert!(!is_plain_segment(segment), "{segment}");
    }
}

#[test]
fn beneath_keeps_a_backslash_inside_a_segment() {
    assert!(beneath(r"a\b"));
}

#[test]
fn an_adopt_table_without_a_format_or_with_format_1_reads_as_before() {
    let none = parse(&format!("[adopt]\n{ADOPT}")).unwrap().adopt.unwrap();
    let one = parse(&format!("[adopt]\nformat = 1\n{ADOPT}"))
        .unwrap()
        .adopt
        .unwrap();

    assert_eq!(none.format, None);
    assert_eq!(one.format, Some(1));
    assert_eq!(none.standards, one.standards);
}

#[test]
fn an_adopt_table_of_another_format_is_refused_by_name_not_as_an_unknown_key() {
    let later = format!("[adopt]\nformat = 2\nsurprise = true\n{ADOPT}");
    let refusal = parse(&later).unwrap_err();

    assert_eq!(refusal, Refusal::AdoptFormatUnsupported(2));
    assert_eq!(refusal.code(), "format_unsupported");
    assert_eq!(
        refusal.message(),
        "canon.toml: [adopt] format 2 is not supported; this tool needs format 1"
    );
    assert_eq!(
        parse(&format!("[adopt]\nformat = 0\n{ADOPT}")),
        Err(Refusal::AdoptFormatUnsupported(0))
    );
}

#[test]
fn a_combined_file_reads_the_format_of_each_table() {
    let canon = "[canon]\nformat = 1\nname = \"c\"\n";
    let later_adopt = format!("{canon}\n[adopt]\nformat = 2\nnew = 1\n{ADOPT}");
    let later_canon = format!("[canon]\nformat = 2\nname = \"c\"\nnew = 1\n\n[adopt]\n{ADOPT}");
    let both_later = format!("[canon]\nformat = 3\n\n[adopt]\nformat = 2\n{ADOPT}");
    let both = format!("{canon}\n[adopt]\nformat = 1\n{ADOPT}");

    assert_eq!(parse(&later_adopt), Err(Refusal::AdoptFormatUnsupported(2)));
    assert_eq!(
        parse(&later_canon),
        Err(Refusal::FormatUnsupported(Some(2)))
    );
    assert_eq!(parse(&both_later), Err(Refusal::FormatUnsupported(Some(3))));
    assert!(parse(&both).is_ok());
}

#[test]
fn an_adopt_format_that_is_not_an_integer_is_invalid() {
    let refusal = parse(&format!("[adopt]\nformat = \"2\"\n{ADOPT}")).unwrap_err();

    assert_eq!(refusal.code(), "config_invalid");
}

#[test]
fn retired_for_preserves_a_pin_at_or_below_until_and_allows_unpinned_or_newer_pins() {
    let parsed = config::read(
        r#"
[canon]
format = 2
name = "example"
retired = [
    { id = "STD-02", until = 2 },
    { id = "STD-04" },
]
"#,
    )
    .unwrap();
    let canon = parsed.canon.unwrap();

    assert!(canon.retired_for("STD-04", None).is_some());
    assert!(canon.retired_for("STD-04", Some(1)).is_some());
    assert!(canon.retired_for("STD-02", Some(1)).is_some());
    assert!(canon.retired_for("STD-02", Some(2)).is_some());
    assert!(canon.retired_for("STD-02", Some(3)).is_none());
    assert!(canon.retired_for("STD-02", None).is_none());
    assert!(canon.retired_for("STD-01", Some(1)).is_none());
}
