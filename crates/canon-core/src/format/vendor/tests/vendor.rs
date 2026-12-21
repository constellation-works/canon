//! STD-04 R23: ambiguous ids, links and missing versions as in-memory trees.

use std::collections::BTreeMap;

use crate::format::config::Adopt;
use crate::format::vendor::{Refusal, Selected, Source, generate, select};
use crate::format::{FileKind, Tree};

fn canon() -> Tree {
    Tree::default()
        .with("STD-02-b/STD-02.md", b"---\nversion: 2\ntitle: B\n---\n")
        .with("STD-02-b/checks/x.sh", b"exit 0\n")
        .with("STD-01-a/STD-01.md", b"---\nversion: 1\ntitle: A\n---\n")
        .with("instructions/task.md", b"do\n")
        .with("README.md", b"not vendored\n")
}

fn adopt() -> Adopt {
    toml::from_str::<crate::format::config::Config>(
        "[adopt]\ncanon = \"u\"\nstandards = [\"STD-02\", \"STD-01\"]\n",
    )
    .ok()
    .and_then(|config| config.adopt)
    .unwrap_or_else(|| panic!("adopt"))
}

#[test]
fn select_orders_by_id_and_refuses_an_unknown_or_ambiguous_id() {
    let tree = canon().with("STD-01-c/STD-01.md", b"x");
    let ids = |list: &[&str]| list.iter().map(|&id| id.to_owned()).collect::<Vec<_>>();

    let selected = select(&canon(), &ids(&["STD-02", "STD-01"]));
    let unknown = select(&canon(), &ids(&["STD-07"]));
    let ambiguous = select(&tree, &ids(&["STD-01"]));

    let directories: Vec<String> = selected
        .unwrap_or_default()
        .into_iter()
        .map(|chosen| chosen.directory)
        .collect();
    assert_eq!(directories, ["STD-01-a", "STD-02-b"]);
    assert_eq!(
        unknown.map_err(|refusal| refusal.code()),
        Err("standard_unknown")
    );
    assert_eq!(
        ambiguous.map_err(|refusal| refusal.code()),
        Err("standard_ambiguous")
    );
}

#[test]
fn vendor_copies_the_standards_and_instructions_and_lists_every_file_in_the_sums() {
    let tree = canon();
    let source = Source {
        url: "u",
        name: "team",
        commit: "abc",
        tree: &tree,
    };
    let selected = select(&tree, &["STD-01".to_owned(), "STD-02".to_owned()]).unwrap_or_default();
    let trees = BTreeMap::from([("STD-01-a".to_owned(), "t1".to_owned())]);

    let vendored = generate(&source, &selected, &trees, &adopt(), "canon 0", None)
        .unwrap_or_else(|refusal| panic!("{}", refusal.message()));

    let paths: Vec<&str> = vendored.files.files.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        [
            "README.md",
            "SHA256SUMS",
            "STD-01-a/STD-01.md",
            "STD-02-b/STD-02.md",
            "STD-02-b/checks/x.sh",
            "canon.lock",
            "check.sh",
            "instructions/task.md",
        ]
    );
    assert_eq!(vendored.files.files["check.sh"].kind, FileKind::Executable);
    let sums = vendored.files.text("SHA256SUMS").unwrap_or_default();
    assert_eq!(sums.lines().count(), 7);
    assert!(sums.contains("  STD-01-a/STD-01.md\n"));
    assert_eq!(vendored.standards[0].tree, "t1");
    assert!(
        vendored
            .block
            .contains("- `STD-02@2` — [docs/standards/STD-02-b/STD-02.md]")
    );
    assert!(
        vendored.block.lines().any(|line| line
            == "If a vendored standards file is wrong, attach a patch for the canon to the \
                task and stop; never sync from a local canon clone."),
        "{}",
        vendored.block
    );
    assert!(vendored.block.ends_with("\n<!-- canon:end -->\n"));
}

#[test]
fn a_link_or_a_missing_version_is_refused() {
    let mut linked = canon();
    if let Some(file) = linked.files.get_mut("STD-02-b/checks/x.sh") {
        file.kind = FileKind::Other;
    }
    let unversioned = canon().with("STD-01-a/STD-01.md", b"---\ntitle: A\n---\n");
    let chosen = |directory: &str, id: &str| Selected {
        id: id.to_owned(),
        directory: directory.to_owned(),
    };

    for (tree, selected) in [
        (linked, chosen("STD-02-b", "STD-02")),
        (unversioned, chosen("STD-01-a", "STD-01")),
    ] {
        let source = Source {
            url: "u",
            name: "team",
            commit: "abc",
            tree: &tree,
        };
        let refused = generate(
            &source,
            &[selected],
            &BTreeMap::new(),
            &adopt(),
            "canon 0",
            None,
        );
        assert!(matches!(refused, Err(Refusal::Invalid(_))), "{refused:?}");
    }
}
