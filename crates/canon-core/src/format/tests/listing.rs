//! The first line where a copy of `INDEX.md` departs from a fresh generation.

use crate::format::listing::{Difference, first_difference};

#[test]
fn equal_text_has_no_difference() {
    assert_eq!(first_difference("a\nb\n", "a\nb\n"), None);
}

#[test]
fn the_first_differing_line_is_named_with_both_sides() {
    let found = first_difference("a\nx\nz\n", "a\nb\nc\n").expect("they differ");
    assert_eq!(
        found,
        Difference {
            line: 2,
            expected: Some("b".to_owned()),
            found: Some("x".to_owned()),
        }
    );
    assert_eq!(found.describe(), "line 2: expected \"b\", found \"x\"");
}

#[test]
fn a_copy_that_ends_early_or_runs_on_is_named_at_the_line_it_departs() {
    let short = first_difference("a\n", "a\nb\n").expect("they differ");
    assert_eq!(short.line, 2);
    assert_eq!(short.found.as_deref(), Some(""));
    let cut = first_difference("a", "a\nb").expect("they differ");
    assert_eq!(cut.describe(), "line 2: expected \"b\", found end of file");
    let long = first_difference("a\nb\n", "a").expect("they differ");
    assert_eq!(long.line, 2);
    assert_eq!(long.expected, None);
}

#[test]
fn a_long_line_is_cut_when_quoted() {
    let long = "x".repeat(300);
    let found = first_difference(&long, "y").expect("they differ");
    let described = found.describe();
    assert!(described.contains('…'), "{described}");
    assert!(described.len() < 200, "{described}");
}

#[test]
fn a_missing_final_newline_is_named_on_the_line_it_ends() {
    let found = first_difference("a\nb", "a\nb\n").expect("they differ");
    assert_eq!(
        found,
        Difference {
            line: 2,
            expected: Some("b\n".to_owned()),
            found: Some("b".to_owned()),
        }
    );
    assert_eq!(
        found.describe(),
        "line 2: expected \"b\" followed by a line break, found \"b\" with no line break"
    );
}

#[test]
fn an_extra_final_newline_is_named_on_the_line_it_ends() {
    let found = first_difference("a\nb\n", "a\nb").expect("they differ");
    assert_eq!(found.line, 2);
    assert_eq!(
        found.describe(),
        "line 2: expected \"b\" with no line break, found \"b\" followed by a line break"
    );
}

#[test]
fn a_missing_break_after_an_empty_last_line_is_named_on_that_line() {
    let found = first_difference("a\n", "a\n\n").expect("they differ");
    assert_eq!(found.line, 2);
    assert_eq!(
        found.describe(),
        "line 2: expected \"\" followed by a line break, found \"\" with no line break"
    );
}
