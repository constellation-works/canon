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
        // One alias bound to a different module in each function.
        (
            "def one():\n    import subprocess as proc\n    proc.run([\"git\"])\ndef two():\n    import os as proc\n    proc.getcwd()\n",
            "plant.py:3: subprocess.run",
        ),
        // Two bindings in one scope both count.
        (
            "try:\n    import subprocess as proc\nexcept ImportError:\n    import os as proc\nproc.run([\"git\"])\n",
            "plant.py:5: subprocess.run",
        ),
        // An outer import read by a closure and by a method, past the class's own name.
        (
            "import subprocess as proc\nclass Job:\n    proc = None\n    def start(self):\n        return [proc.run(item) for item in ()]\n",
            "plant.py:5: subprocess.run",
        ),
        (
            "def load():\n    global proc\n    import os as proc\ndef start():\n    proc.system(\"git\")\n",
            "plant.py:5: os.system",
        ),
        (
            "def outer():\n    proc = None\n    def load():\n        nonlocal proc\n        import os as proc\n    proc.system(\"git\")\n",
            "plant.py:6: os.system",
        ),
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
    for source in [
        "import os\nimport subprocess\nos.environ.get(\"A\")\nsubprocess.DEVNULL\n",
        // Another function's import, a parameter and a local hide nothing else.
        "def one():\n    import subprocess as proc\n    proc.DEVNULL\ndef two():\n    import job as proc\n    proc.run()\n",
        "import subprocess as proc\ndef one(proc):\n    proc.run()\ndef two():\n    proc = one\n    proc.run()\n",
    ] {
        std::fs::write(&plant, source).unwrap();
        let result = guard(&fixture, &root);
        assert!(
            result.status.success(),
            "{source}: {}",
            text(&result.stderr)
        );
    }
    let nested = root.join("scripts/source_style/test-plant.py");
    std::fs::write(nested, "import os\nos.popen(\"git\")\n").unwrap();
    let result = guard(&fixture, &root);
    assert_eq!(result.status.code(), Some(1));
    let errors = text(&result.stderr);
    assert!(errors.contains("source_style/test-plant.py:2"), "{errors}");
}
