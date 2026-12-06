use crate::app::setup::rule::{Found, Step, digest, install, remove};

#[test]
fn an_unedited_file_is_updated_and_an_edited_one_preserved() {
    let old = b"old".to_vec();
    let recorded = digest(&old);
    assert_eq!(install(&Found::Missing, b"new", None), Step::Create);
    assert_eq!(
        install(&Found::File(b"new".to_vec()), b"new", None),
        Step::Keep
    );
    assert_eq!(
        install(&Found::File(old.clone()), b"new", Some(&recorded)),
        Step::Update
    );
    assert!(matches!(
        install(&Found::File(b"mine".to_vec()), b"new", Some(&recorded)),
        Step::Preserve(_)
    ));
    assert!(matches!(
        install(&Found::File(old.clone()), b"new", None),
        Step::Preserve(_)
    ));
    assert_eq!(remove(&Found::File(old), &recorded), Step::Remove);
    assert_eq!(remove(&Found::Missing, &recorded), Step::Gone);
}

#[test]
fn a_digest_is_sixty_four_lowercase_hex_digits() {
    let hex = digest(b"");
    assert_eq!(
        hex,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}
