use crate::format::Tree;
use crate::format::vendor::lock::{Lock, Pin};
use crate::format::vendor::{Source, Standard};

#[test]
fn a_lock_reads_back_what_it_wrote() {
    let tree = Tree::default();
    let source = Source {
        url: "https://example.invalid/\"q\"",
        name: "team",
        commit: "abc",
        tree: &tree,
    };
    let standard = Standard {
        id: "STD-01".to_owned(),
        directory: "STD-01-x".to_owned(),
        version: 3,
        title: "X".to_owned(),
        tree: "def".to_owned(),
    };

    let lock = Lock::new(&source, &[standard], "canon 0.1.0");
    let parsed = Lock::parse(&lock.text());

    assert_eq!(parsed.as_ref(), Ok(&lock));
    assert_eq!(
        lock.standard,
        [Pin {
            id: "STD-01".to_owned(),
            version: 3,
            tree: "def".to_owned()
        }]
    );
    assert!(
        lock.text()
            .contains("url = \"https://example.invalid/\\\"q\\\"\"\n")
    );
}
