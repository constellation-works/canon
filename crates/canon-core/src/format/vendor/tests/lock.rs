use crate::format::Tree;
use crate::format::vendor::lock::{Lock, Pin, Unreadable};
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

#[test]
fn a_lock_of_another_format_is_refused_by_name_before_its_fields_are_read() {
    let later = "format = 3\nsurprise = [1]\n";
    let earlier = "format = 0\ntool = \"t\"\n";

    assert_eq!(Lock::parse(later), Err(Unreadable::FormatUnsupported(3)));
    assert_eq!(Lock::parse(earlier), Err(Unreadable::FormatUnsupported(0)));
    assert_eq!(
        Unreadable::FormatUnsupported(3).message(),
        "canon.lock: format 3 is not supported; this tool reads formats 1 and 2"
    );
}

#[test]
fn a_lock_without_a_readable_format_is_invalid_not_later() {
    for text in ["tool = \"t\"\n", "format = \"2\"\n", "= nonsense"] {
        assert!(
            matches!(Lock::parse(text), Err(Unreadable::Invalid(_))),
            "{text}"
        );
    }
}
