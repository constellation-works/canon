use crate::format::index::{Dated, Stamp, Unknown};

#[test]
fn stamp_version_is_the_version_of_a_known_stamp_and_none_for_unknown() {
    let known = Stamp::Known(Dated {
        version: 7,
        date: "2026-01-02".to_owned(),
    });
    assert_eq!(known.version(), Some(7));
    assert_eq!(Stamp::Unknown(Unknown::Unknown).version(), None);
}
