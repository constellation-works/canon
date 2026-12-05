use crate::format::vendor::block::{BEGIN, END, Malformed, present, splice};

const BLOCK: &str = "<!-- canon:begin -->\nnew\n<!-- canon:end -->\n";

#[test]
fn a_block_is_replaced_in_place_keeping_every_other_byte() {
    let text = "# Guide\n\n<!-- canon:begin -->\nold\n<!-- canon:end -->\n\nAfter.";

    let spliced = splice(Some(text), BLOCK);

    assert_eq!(spliced, Ok(format!("# Guide\n\n{BLOCK}\nAfter.")));
}

#[test]
fn the_legacy_markers_are_replaced() {
    let text = "a\n  <!-- constellation-standards:begin -->\r\nold\n\
                <!-- constellation-standards:end -->\nb\n";

    assert_eq!(splice(Some(text), BLOCK), Ok(format!("a\n{BLOCK}b\n")));
}

#[test]
fn a_file_without_a_block_gets_it_after_a_blank_line() {
    assert_eq!(splice(Some("# A"), BLOCK), Ok(format!("# A\n\n{BLOCK}")));
    assert_eq!(splice(Some(""), BLOCK), Ok(BLOCK.to_owned()));
    assert_eq!(splice(None, BLOCK), Ok(BLOCK.to_owned()));
}

#[test]
fn malformed_markers_are_refused() {
    for text in [
        "<!-- canon:end -->\n<!-- canon:begin -->\n",
        "<!-- canon:begin -->\n",
        "<!-- canon:begin -->\n<!-- canon:begin -->\n<!-- canon:end -->\n",
        "<!-- canon:begin -->\n<!-- canon:end -->\n\
         <!-- constellation-standards:begin -->\n<!-- constellation-standards:end -->\n",
    ] {
        assert_eq!(splice(Some(text), BLOCK), Err(Malformed), "{text}");
    }
}

#[test]
fn present_needs_the_current_markers() {
    assert!(present(&format!("x\n{BEGIN}\n{END}\n")));
    assert!(!present(
        "<!-- constellation-standards:begin -->\n<!-- constellation-standards:end -->\n"
    ));
}
