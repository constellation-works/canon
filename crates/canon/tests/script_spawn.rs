//! The script-spawn guard rejects process creation in `scripts/` outside the
//! bounded runner, and accepts the runner, the template's source-style checker
//! and script tests.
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

use support::script::copy_script;
use support::{CommandDeadline, Fixture, text};

fn guard(fixture: &Fixture, root: &Path) -> Output {
    fixture
        .command("python3")
        .arg("-I")
        .arg(root.join("scripts/check-script-spawns.py"))
        .output_with_deadline()
        .unwrap()
}

#[test]
fn rejects_process_creation_outside_the_runner() {
    let fixture = Fixture::new();
    let root = fixture.elsewhere("tree");
    // The copy carries the real runner package beside the guard.
    copy_script("check-script-spawns.py", &root);
    copy_script("check-source-style.py", &root);
    std::fs::write(
        root.join("scripts/test-plant.py"),
        "import subprocess\nsubprocess.run([\"git\"])\n",
    )
    .unwrap();
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));

    let plant = root.join("scripts/plant.py");
    for (source, reference) in [
        (
            "import subprocess\nsubprocess.run([\"git\"])\n",
            "subprocess.run",
        ),
        (
            "from subprocess import Popen as Start\nStart([\"git\"])\n",
            "from subprocess import Popen",
        ),
        (
            "import subprocess as sp\nsp.Popen([\"git\"])\n",
            "subprocess.Popen",
        ),
        (
            "import subprocess\nsubprocess.call([\"git\"])\n",
            "subprocess.call",
        ),
        (
            "import subprocess\nsubprocess.check_call([\"git\"])\n",
            "subprocess.check_call",
        ),
        (
            "import subprocess\nsubprocess.check_output([\"git\"])\n",
            "subprocess.check_output",
        ),
        ("from subprocess import *\n", "from subprocess import *"),
        ("import os\nos.system(\"git\")\n", "os.system"),
        (
            "import os.path\nos.spawnlp(os.P_WAIT, \"git\", \"git\")\n",
            "os.spawnlp",
        ),
        ("from os import execvp as become\n", "from os import execvp"),
    ] {
        std::fs::write(&plant, source).unwrap();
        let result = guard(&fixture, &root);
        assert_eq!(result.status.code(), Some(1), "{source}");
        let errors = text(&result.stderr);
        assert!(
            errors.contains("scripts/plant.py:") && errors.contains(reference),
            "{source}: {errors}"
        );
    }

    // Names that create no process, and a file below a package, which no
    // top-level allowance covers.
    std::fs::write(
        &plant,
        "import os\nimport subprocess\nos.environ.get(\"A\")\nsubprocess.DEVNULL\n",
    )
    .unwrap();
    let result = guard(&fixture, &root);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let nested = root.join("scripts/source_style/test-plant.py");
    std::fs::write(nested, "import os\nos.popen(\"git\")\n").unwrap();
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert!(errors.contains("source_style/test-plant.py:2"), "{errors}");
}
