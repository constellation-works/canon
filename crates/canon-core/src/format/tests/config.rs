//! The config path boundary and its shared plain-segment rule.

use crate::format::config::beneath;
use crate::format::is_plain_segment;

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
