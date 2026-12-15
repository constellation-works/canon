//! The test-child guard rejects new unbounded calls and stale baseline entries.
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![expect(
    clippy::disallowed_methods,
    reason = "the fixture writes isolated test files and invokes the guard"
)]

mod support;

use std::path::Path;
use std::process::Output;
use support::{CommandDeadline, Fixture, text};

fn write(root: &Path, name: &str, contents: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn guard(fixture: &Fixture, root: &Path) -> Output {
    fixture
        .command("python3")
        .arg("-I")
        .arg(root.join("scripts/check-test-children.py"))
        .output_with_deadline()
        .unwrap()
}

#[test]
fn rejects_unbounded_calls_and_stale_baseline() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/check-test-children.py");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::copy(script, root.join("scripts/check-test-children.py")).unwrap();
    write(&root, "scripts/test-children.baseline", "");
    let rust = "crates/canon/tests/zz_plant.rs";
    let unit = "crates/canon-core/src/git/tests/zz_plant.rs";
    let python = "plugin/.orbit-plugin/tests/zz_plant.py";
    write(
        &root,
        rust,
        "fn plant() { Command::new(\"true\").output(); }\n",
    );
    write(
        &root,
        unit,
        "fn plant() { Command::new(\"true\").output(); }\n",
    );
    write(
        &root,
        python,
        "import subprocess\nsubprocess.run(['true'])\n",
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert!(
        errors.contains("crates/canon/tests/zz_plant.rs:1:output"),
        "{errors}"
    );
    assert!(
        errors.contains("crates/canon-core/src/git/tests/zz_plant.rs:1:output"),
        "{errors}"
    );
    assert!(
        errors.contains("plugin/.orbit-plugin/tests/zz_plant.py:2:run"),
        "{errors}"
    );

    write(
        &root,
        rust,
        "fn plant() { Command::new(\"true\").output_with_deadline(); }\n",
    );
    write(
        &root,
        unit,
        "fn plant() { Command::new(\"true\").output_with_deadline(); }\n",
    );
    write(
        &root,
        python,
        "import subprocess\nsubprocess.run(['true'], timeout=5)\nsupport.run_native()\n",
    );
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));

    write(
        &root,
        "scripts/test-children.baseline",
        "crates/canon/tests/zz_plant.rs:1:output\n",
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    assert!(text(&result.stderr).contains("stale test-child baseline entry"));
}
