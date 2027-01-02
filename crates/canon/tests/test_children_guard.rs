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

use std::io::Write as _;
use std::path::Path;
use std::process::Output;

use support::script::copy_script;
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

/// Whether `python3` can parse `def f[T]()`. Where it cannot, the caller skips
/// visibly (STD-04 R8). Linux CI has such a Python, so a skip there is a
/// failure; the system Python of macOS is older.
fn python_has_type_parameters(fixture: &Fixture) -> bool {
    let parsed = fixture
        .command("python3")
        .args(["-I", "-c", "import ast; ast.parse('def f[T](): pass')"])
        .output_with_deadline()
        .unwrap();
    if parsed.status.success() {
        return true;
    }
    let reason = "skipped: type parameters need Python 3.12 or later as `python3`";
    assert!(
        !cfg!(target_os = "linux") || std::env::var_os("CI").is_none(),
        "{reason}"
    );
    // Bypass libtest's per-test output capture, so that the skip stays visible.
    writeln!(std::io::stderr().lock(), "{reason}").unwrap();
    false
}

#[test]
fn rejects_unbounded_calls_and_stale_baseline() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    write(&root, "scripts/test-children.baseline", "");
    let rust = "crates/canon/tests/zz_plant.rs";
    let unit = "crates/canon-core/src/git/tests/zz_plant.rs";
    let python = "plugin/.orbit-plugin/tests/zz_plant.py";
    let nested = "/* outer\n/* inner /* deeper */ inner */\nCommand::new(\"true\").output();\n*/\n";
    write(&root, rust, nested);
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));
    write(
        &root,
        rust,
        &format!("{nested}Command::new(\"true\").spawn();\n"),
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert!(errors.contains("zz_plant.rs:5:spawn"), "{errors}");
    assert!(!errors.contains("zz_plant.rs:3:output"), "{errors}");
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

#[test]
fn rejects_python_children_without_an_effective_timeout() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    write(&root, "scripts/test-children.baseline", "");
    let python = "plugin/.orbit-plugin/tests/zz_plant.py";
    write(
        &root,
        python,
        "import subprocess as sp\n\
         from subprocess import check_output as co\n\
         sp.run(['true'], timeout=None)\n\
         sp.run(['true'])\n\
         co(['true'], timeout=None)\n\
         co(['true'])\n",
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    for expected in [
        "zz_plant.py:3:run",
        "zz_plant.py:4:run",
        "zz_plant.py:5:check_output",
        "zz_plant.py:6:check_output",
    ] {
        assert!(errors.contains(expected), "{errors}");
    }

    write(
        &root,
        python,
        "import subprocess as sp\n\
         from subprocess import check_output as co\n\
         sp.run(['true'], timeout=5)\n\
         co(['true'], timeout=5)\n\
         support.run_native(['true'])\n",
    );
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));
}

#[test]
fn python_aliases_respect_lexical_scope() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    write(&root, "scripts/test-children.baseline", "");
    let python = "plugin/.orbit-plugin/tests/zz_plant.py";
    write(
        &root,
        python,
        "from subprocess import run as outer_run\n\
def imported():\n    from subprocess import run\n    run(['true'], timeout=5)\n\
def callback(run, outer_run):\n    run()\n    outer_run()\n\
def unrelated():\n    run()\n\
def nested():\n    from subprocess import check_call as child\n    def inner():\n        child(['true'])\n\
def shadow_module(sp):\n    sp.run()\n\
def local_module():\n    import subprocess as sp\n    sp.run(['true'], timeout=5)\n",
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert_eq!(errors.lines().count(), 1, "{errors}");
    assert!(errors.contains("zz_plant.py:13:check_call"), "{errors}");
}

#[test]
fn python_global_imports_resolve_in_declaring_and_other_functions() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    write(&root, "scripts/test-children.baseline", "");
    let python = "plugin/.orbit-plugin/tests/zz_plant.py";
    write(
        &root,
        python,
        r#"def setup():
    global run
    from subprocess import run
    run(['a'])
def test():
    run(['b'])
"#,
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert_eq!(errors.lines().count(), 2, "{errors}");
    for expected in ["zz_plant.py:4:run", "zz_plant.py:6:run"] {
        assert!(errors.contains(expected), "{errors}");
    }
}

#[test]
fn python_bindings_follow_the_shared_scope_rules() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    write(&root, "scripts/test-children.baseline", "");
    let python = "plugin/.orbit-plugin/tests/zz_plant.py";
    write(
        &root,
        python,
        r#"import subprocess as outer
from subprocess import run as start
from subprocess import call as start
start(['a'])
def shared(proc):
    import subprocess as proc
    proc.run(['b'])
class Job:
    outer.run(['c'])
    outer = None
def enclosing():
    late = None
    def load():
        nonlocal late
        import subprocess as late
    def use():
        late.run(['d'])
class Rebound:
    outer = None
    outer.run(['e'])
    def method(self):
        import subprocess as __own
        __own.run(['f'])
def beside():
    [outer for outer in ()]
    return lambda: outer.run(['g'])
"#,
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert_eq!(errors.lines().count(), 7, "{errors}");
    for expected in [
        "zz_plant.py:4:call",
        "zz_plant.py:7:run",
        "zz_plant.py:9:run",
        "zz_plant.py:17:run",
        "zz_plant.py:20:run",
        "zz_plant.py:23:run",
        "zz_plant.py:26:run",
    ] {
        assert!(errors.contains(expected), "{errors}");
    }
}

#[test]
fn python_type_parameters_keep_the_scope_rules() {
    let fixture = Fixture::new();
    if !python_has_type_parameters(&fixture) {
        return;
    }
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    write(&root, "scripts/test-children.baseline", "");
    write(
        &root,
        "plugin/.orbit-plugin/tests/zz_plant.py",
        r#"import subprocess as sp
def bound[T: sp.run(['a'])]():
    pass
def named[sp]():
    sp.run(['b'])
def generic[T]():
    import subprocess as inner
    inner.run(['c'])
class Generic[T]:
    def method(self):
        sp.run(['d'])
def hidden[T](sp):
    sp.run(['a parameter, not the module'])
"#,
    );
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert_eq!(errors.lines().count(), 4, "{errors}");
    for line in [2, 5, 8, 11] {
        assert!(
            errors.contains(&format!("zz_plant.py:{line}:run")),
            "{errors}"
        );
    }
}

#[test]
fn baseline_tracks_call_content_not_line_number() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    let baseline = "scripts/test-children.baseline";
    for (path, original, moved, replaced) in [
        (
            "crates/canon/tests/zz_plant.rs",
            "fn plant() {\nCommand::new(\"one\").output();\n}\n",
            "fn plant() {\n// moved\nCommand::new(\"one\").output();\n}\n",
            "fn plant() {\n// moved\nCommand::new(\"two\").output();\n}\n",
        ),
        (
            "crates/canon/tests/zz_block.rs",
            "fn plant() {\nlet _ = 0;\nCommand::new({ \"one\" }).output();\n}\n",
            "fn plant() {\n// moved\nlet _ = 0;\nCommand::new({ /* note */ \"one\" }).output();\n}\n",
            "fn plant() {\nlet _ = 0;\nCommand::new({ \"two\" }).output();\n}\n",
        ),
        (
            "crates/canon/tests/zz_nested.rs",
            "fn plant() {\nlet _ = 0;\nCommand::new({ let arg = \"one\"; arg }).output();\n}\n",
            "fn plant() {\n// moved\nlet _ = 0;\nCommand::new({ let arg = \"one\"; /* note */ arg }).output();\n}\n",
            "fn plant() {\nlet _ = 0;\nCommand::new({ let arg = \"two\"; arg }).output();\n}\n",
        ),
        (
            "crates/canon/tests/zz_receiver.rs",
            "fn plant() {\nlet _ = 0;\n{ Command::new(\"one\") }.output().unwrap();\n}\n",
            "fn plant() {\n// moved\nlet _ = 0;\n{ /* note */ Command::new(\"one\") }.output().unwrap();\n}\n",
            "fn plant() {\nlet _ = 0;\n{ Command::new(\"two\") }.output().unwrap();\n}\n",
        ),
        (
            "plugin/.orbit-plugin/tests/zz_plant.py",
            "import subprocess\nsubprocess.run(['one'])\n",
            "import subprocess\n# moved\nsubprocess.run(['one'])\n",
            "import subprocess\n# moved\nsubprocess.run(['two'])\n",
        ),
    ] {
        write(&root, baseline, "");
        write(&root, path, original);
        let initial = guard(&fixture, &root);
        let errors = text(&initial.stderr);
        let identity = errors
            .lines()
            .next()
            .unwrap()
            .split(" [identity: ")
            .nth(1)
            .unwrap()
            .trim_end_matches(']');
        write(&root, baseline, &format!("{identity}\n"));
        write(&root, path, moved);
        let result = guard(&fixture, &root);
        assert!(result.status.success(), "{}", text(&result.stderr));
        write(&root, path, replaced);
        let result = guard(&fixture, &root);
        let errors = text(&result.stderr);
        assert_eq!(result.status.code(), Some(1));
        assert!(errors.contains(&format!("{path}:3:")), "{errors}");
        assert!(
            errors.contains("stale test-child baseline entry"),
            "{errors}"
        );
        write(&root, path, "");
        let result = guard(&fixture, &root);
        assert_eq!(result.status.code(), Some(1));
        assert!(text(&result.stderr).contains("stale test-child baseline entry"));
    }
}

#[test]
fn python_identity_is_the_same_on_every_interpreter() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    copy_script("check-test-children.py", &root);
    let python = "plugin/.orbit-plugin/tests/zz_plant.py";
    // Pinned digest of the call below as Python 3.13+ ast.dump renders it. The
    // nested `str(1)` has no keywords; Python 3.12 would add `keywords=[]`.
    let baseline =
        format!("{python}:run:3bcb8dc7e4b1b8ce22093bb8157694eed318e18997768ec2bda1501ce8a67519\n");
    write(&root, "scripts/test-children.baseline", &baseline);
    write(
        &root,
        python,
        "import subprocess\nsubprocess.run(['one'], cwd=str(1))\n",
    );
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));

    write(
        &root,
        python,
        "import subprocess\nsubprocess.run(['one'], cwd=str(2))\n",
    );
    let result = guard(&fixture, &root);
    let errors = text(&result.stderr);
    assert_eq!(result.status.code(), Some(1));
    assert!(errors.contains(&format!("{python}:2:run")), "{errors}");
    assert!(
        errors.contains("stale test-child baseline entry"),
        "{errors}"
    );

    // U+1CC00 is unassigned in Unicode 15.0 (Python 3.12) and printable in 16.0
    // (Python 3.14), so repr() differs. Pinned as ascii() renders it on both.
    let baseline =
        format!("{python}:run:d22770cd369abb60c1b4a97240f0082ac2cd8344b8e3bdebc54653bc188afae3\n");
    write(&root, "scripts/test-children.baseline", &baseline);
    write(
        &root,
        python,
        "import subprocess\nsubprocess.run(['\\U0001cc00'], check=True)\n",
    );
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));

    write(
        &root,
        python,
        "import subprocess\nsubprocess.run(['\\U0001cc01'], check=True)\n",
    );
    let result = guard(&fixture, &root);
    let errors = text(&result.stderr);
    assert_eq!(result.status.code(), Some(1));
    assert!(errors.contains(&format!("{python}:2:run")), "{errors}");
    assert!(
        errors.contains("stale test-child baseline entry"),
        "{errors}"
    );
}
