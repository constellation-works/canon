use crate::format::vendor::distance::{Distance, Found, measure};

#[test]
fn each_distance_comes_from_versions_then_trees() {
    assert_eq!(measure(3, Found::Missing, Some(true)), Distance::Missing);
    assert_eq!(
        measure(3, Found::Unreadable, Some(true)),
        Distance::Unreadable
    );
    assert_eq!(measure(3, Found::Version(5), Some(true)), Distance::Behind);
    assert_eq!(measure(5, Found::Version(3), Some(true)), Distance::Ahead);
    assert_eq!(measure(3, Found::Version(3), Some(true)), Distance::Current);
    assert_eq!(
        measure(3, Found::Version(3), Some(false)),
        Distance::Editorial
    );
    assert_eq!(measure(3, Found::Version(3), None), Distance::Current);
    assert_eq!(measure(3, Found::Version(4), Some(false)), Distance::Behind);
}
