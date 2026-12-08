use crate::format::vendor::block::{
    BEGIN, END, LEGACY_BEGIN, LEGACY_END, Malformed, held, present, splice,
};

const BLOCK: &str = "<!-- canon:begin -->\nnew\n<!-- canon:end -->\n";

#[test]
fn held_checks_the_digest_in_new_scripts_and_ignores_surrounding_text() {
    let lock = crate::format::vendor::lock::Lock::parse(concat!(
        "format = 1\ntool = \"canon\"\n[canon]\n",
        "url = \"url\"\nname = \"name\"\ncommit = \"commit\"\n"
    ))
    .unwrap();
    let script = crate::format::vendor::check::script("docs/standards", "AGENTS.md", BLOCK, &lock);
    let intact = format!("before\n{BLOCK}after\n");
    assert!(held(intact.as_bytes(), Some(script.as_bytes())));
    assert!(!held(
        intact.replace("new", "old").as_bytes(),
        Some(script.as_bytes())
    ));
    assert!(!held(b"no block", Some(script.as_bytes())));
}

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

#[test]
fn held_takes_the_markers_the_vendored_script_names() {
    let current = format!("x\n  {BEGIN}\r\nbody\n{END}\t\n").into_bytes();
    let legacy = format!("{LEGACY_BEGIN}\n{LEGACY_END}\n").into_bytes();
    let format_one = format!("begin_marker='{BEGIN}'").into_bytes();
    let umbrella = format!("begin='{LEGACY_BEGIN}'").into_bytes();
    assert!(held(&current, Some(&format_one)));
    assert!(!held(&legacy, Some(&format_one)));
    assert!(held(&legacy, Some(&umbrella)));
    assert!(!held(&current, Some(&umbrella)));
    assert!(held(&legacy, None) && held(&current, None));
}

#[test]
fn held_wants_the_first_begin_then_an_end_after_it() {
    assert!(!held(format!("{END}\n{BEGIN}\n").as_bytes(), None));
    assert!(held(
        format!("{BEGIN}\n{BEGIN}\n{END}\n{END}\n").as_bytes(),
        None
    ));
    let mut bytes = vec![0xff, b'\n'];
    bytes.extend_from_slice(format!("{BEGIN}\n{END}\n").as_bytes());
    assert!(held(&bytes, None));
}
