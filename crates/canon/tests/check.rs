//! `canon check` through the built binary (design §5.3 and §15, Check):
//! it runs the vendored check.sh end to end after a sync, on the example
//! canon's portable check, and exits as the script does: 0 intact and
//! clean, 1 for a tampered file or a portable check's findings, 2 for a
//! script that cannot run. With a canon to read it says how far each pin
//! is from it, by version or by tree hash, and it never fetches.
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
    clippy::disallowed_types,
    reason = "a test builds a canon and an adopter with files and git, and runs the binary"
)]
#![cfg(unix)]

mod support;

use cw_testkit::Goldens;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

use support::pause::{Release, WAIT, pausing_shim, pausing_shim_when, within_wait};
use support::{ChildGuard, Fixture, tree, write_executable, write_executable_with};

/// A `true` at a path both Linux and macOS ship; macOS has no `/bin/true`.
const TRUE: &str = "/usr/bin/true";

/// A Python script that reports anything the contract forbids, one line per
/// finding as `STD-01 §R1 <what>`: it must be isolated (`-I`), write no
/// bytecode (`-B`), run from the repository root and see only the allowed
/// environment.
const PROBE: &str = r#"import os, sys
problems = []
if not sys.flags.isolated:
    problems.append("not isolated")
if not sys.flags.dont_write_bytecode:
    problems.append("writes bytecode")
if not (os.path.isfile("canon.toml") and os.path.isdir("docs/standards")):
    problems.append("not run from the repository root")
# Python itself may add LC_CTYPE when it coerces the C locale, and on macOS
# CoreFoundation and Apple's python3 shim add their own (@OWN@ are the names
# this interpreter shows under an empty environment).
extra = sorted(set(os.environ) - {"PATH", "HOME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR"}
               - set("@OWN@".split()))
if extra:
    problems.append("leaked " + ",".join(extra))
for problem in problems:
    print("STD-01 §R1 canon.toml:1: " + problem)
sys.exit(1 if problems else 0)
"#;

/// The utilities the vendored check calls besides its checksum tool, and the
/// `sleep` a pausing shim polls with.
const CHECK_TOOLS: &[&str] = &[
    "sh", "dirname", "env", "find", "sed", "awk", "sort", "grep", "sleep",
];

/// How long a `which` probe for a checksum tool may take before it counts as
/// missing (STD-03 §R17, §R22): `which` answers at once, so a stall is a
/// broken lookup, not a slow host. The bound holds under plain
/// `cargo test`, where no outer runner timeout watches the fixture.
const WHICH_TIMEOUT: Duration = Duration::from_secs(10);

/// The most bytes a `which` probe's stdout or stderr keeps; a path is short
/// and the rest is read and dropped.
const WHICH_CAPTURE_LIMIT: usize = 64 * 1024;

/// A format 2 record of STD-02 with the rust profile and one deviation, whose
/// decision file the test makes unreadable.
const DECISION_RECORD: &str = "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\n\
    standards = [\"STD-02\"]\nprofile = [\"rust\"]\n\n[[adopt.deviation]]\n\
    rule = \"STD-02@1 §R1\"\ndecision = \"docs/decisions/unreadable.md\"\nkind = \"waiver\"\n";

/// The checksum utilities the vendored check accepts: it prefers
/// `sha256sum` and falls back to `shasum -a 256`.
#[derive(Clone, Copy)]
enum Checksum {
    Sha256sum,
    Shasum,
}

impl Checksum {
    fn name(self) -> &'static str {
        match self {
            Self::Sha256sum => "sha256sum",
            Self::Shasum => "shasum",
        }
    }

    /// The arguments that make this utility checksum its operand with SHA-256.
    fn sha256_args(self) -> &'static [&'static str] {
        match self {
            Self::Sha256sum => &[],
            Self::Shasum => &["-a", "256"],
        }
    }

    /// The program the pausing shim runs once released: the host's own tool
    /// when it has one, else the other utility behind the same arguments, so
    /// either variant runs on a host that carries only one of the two.
    fn backing(self, fx: &Fixture) -> String {
        self.backing_in(fx, None)
    }

    /// [`backing`](Self::backing) with the `which` probe's `PATH` overridden,
    /// so a test pins which checksum tools the lookup sees.
    fn backing_in(self, fx: &Fixture, path: Option<&OsStr>) -> String {
        let find = |tool: &str| which_lookup_in(fx, tool, path);
        if let Some(real) = find(self.name()) {
            return real;
        }
        let (other, args) = match self {
            Self::Sha256sum => ("shasum", "-a 256 \"$@\""),
            Self::Shasum => ("sha256sum", "\"$@\""),
        };
        let real = find(other).unwrap_or_else(|| panic!("the host has neither checksum tool"));
        // `shasum` calls arrive as `-a 256 ...`; `sha256sum` takes the rest.
        let drop_algorithm = match self {
            Self::Sha256sum => "",
            Self::Shasum => "shift 2\n",
        };
        let script = format!("#!/bin/sh\n{drop_algorithm}exec {real:?} {args}\n");
        let path = fx.elsewhere(&format!("backing/{}", self.name()));
        write_executable(&path, script);
        path.display().to_string()
    }
}

/// A `which` probe for `tool` with the fixture's guarded bound (STD-03 §R17,
/// §R22): the child is owned by a [`ChildGuard`], polled with a liveness
/// check, and a stall counts as missing instead of blocking the fixture.
fn which_lookup(fx: &Fixture, tool: &str) -> Option<String> {
    which_lookup_in(fx, tool, None)
}

/// [`which_lookup`] with the probe's `PATH` overridden, so a test pins what
/// the lookup sees: a directory holding only one checksum tool, or a `which`
/// shim that never answers.
fn which_lookup_in(fx: &Fixture, tool: &str, path: Option<&OsStr>) -> Option<String> {
    use std::process::Stdio;

    let mut cmd = fx.command("which");
    if let Some(path) = path {
        cmd.env("PATH", path);
    }
    cmd.arg(tool);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let guard = match cmd.spawn() {
        Ok(child) => ChildGuard::new(child),
        Err(_) => return None,
    };
    // Exit and both pipes share one deadline from the spawn, and the pipes
    // drain while the child runs, so a probe that writes past a pipe buffer
    // finishes and a stalled one counts as missing.
    let output = guard.finish_bounded(WHICH_TIMEOUT, WHICH_CAPTURE_LIMIT)?;
    if !output.status.success() {
        return None;
    }
    let found = text(&output.stdout).trim().to_owned();
    (!found.is_empty()).then_some(found)
}

/// A folder holding the host's `which` and only `tool`, linked to the host's
/// `real` copy, so a lookup under it sees that one checksum utility.
fn only_checksum_path(
    fx: &Fixture,
    real_which: &str,
    tool: Checksum,
    real: &str,
) -> std::ffi::OsString {
    use std::os::unix::fs::symlink;

    let dir = fx.elsewhere(&format!("only-{}", tool.name()));
    std::fs::create_dir_all(&dir).unwrap();
    symlink(real_which, dir.join("which")).unwrap();
    symlink(real, dir.join(tool.name())).unwrap();
    dir.into_os_string()
}

/// The arguments `tool` takes to checksum `input` with SHA-256.
fn sha256_request(tool: Checksum, input: &str) -> Vec<&str> {
    let mut args = tool.sha256_args().to_vec();
    args.push(input);
    args
}

/// The digest `tool` prints for `args` when run in the fixture's environment,
/// which must succeed.
fn checksum_digest(fx: &Fixture, tool: impl AsRef<OsStr>, args: &[&str]) -> String {
    use support::CommandDeadline;

    let mut cmd = fx.command(tool);
    cmd.args(args);
    let out = cmd.output_with_deadline().expect("run checksum tool");
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
        .split_whitespace()
        .next()
        .expect("a checksum digest")
        .to_owned()
}

/// One fallback direction: the lookup sees only `present` (the host's `real`
/// copy), so it uses that copy directly and builds a shim for `missing`. The
/// shim must run with the arguments `missing` takes and print the digest that
/// `present` prints for the same request.
fn fallback_direction(
    fx: &Fixture,
    real_which: &str,
    input: &str,
    present: Checksum,
    real: &str,
    missing: Checksum,
) {
    let only = only_checksum_path(fx, real_which, present, real);
    assert!(
        which_lookup_in(fx, missing.name(), Some(&only)).is_none(),
        "the fixture PATH hides {}",
        missing.name()
    );
    let found = which_lookup_in(fx, present.name(), Some(&only))
        .unwrap_or_else(|| panic!("{} stays visible", present.name()));
    assert_eq!(
        present.backing_in(fx, Some(&only)),
        found,
        "the present tool is used directly"
    );
    let shim = missing.backing_in(fx, Some(&only));
    let expected_shim = fx
        .elsewhere(&format!("backing/{}", missing.name()))
        .display()
        .to_string();
    assert_eq!(
        shim,
        expected_shim,
        "{} falls back to the fixture shim when it is hidden from PATH",
        missing.name()
    );
    assert_eq!(
        checksum_digest(fx, &shim, &sha256_request(missing, input)),
        checksum_digest(fx, real, &sha256_request(present, input)),
        "the {} shim checksums like {}",
        missing.name(),
        present.name()
    );
}

/// The checksum lookup still prefers the host tool and shims the missing one,
/// so a host with only one of the two still runs either check variant. Each
/// direction is set up from its own host tool alone, so a host without the
/// other tool still runs it. A direction whose present tool the host lacks is
/// skipped, and the lookup panics on a host with neither tool, so at least one
/// direction always runs.
#[test]
fn checksum_lookup_keeps_the_missing_tool_fallback() {
    let fx = Fixture::new();
    let real_which = which_lookup(&fx, "which").expect("the fixture finds which");
    let input = fx.elsewhere("fallback-input");
    std::fs::write(&input, "hello fixture\n").unwrap();
    let input = input.to_str().unwrap();

    let mut ran = 0;
    for (present, missing) in [
        (Checksum::Shasum, Checksum::Sha256sum),
        (Checksum::Sha256sum, Checksum::Shasum),
    ] {
        let Some(real) = which_lookup(&fx, present.name()) else {
            continue;
        };
        ran += 1;
        fallback_direction(&fx, &real_which, input, present, &real, missing);
    }
    assert!(ran > 0, "the host has neither checksum tool");
}

/// A `which` that never answers counts as missing within the fixture's bound,
/// so a stalled lookup cannot hang the test before it exercises check.
#[test]
fn a_stalled_checksum_lookup_does_not_hang_the_fixture() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("stall-which");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(&dir.join("which"), "#!/bin/sh\nexec sleep 600\n");
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .expect("the fixture sets PATH");
    let mut path = dir.as_os_str().to_os_string();
    path.push(":");
    path.push(inherited);

    let started = Instant::now();
    let found = which_lookup_in(&fx, "sha256sum", Some(&path));
    let elapsed = started.elapsed();

    assert!(found.is_none(), "a stalled which counts as missing");
    assert!(
        elapsed < WHICH_TIMEOUT + Duration::from_secs(30),
        "a stalled lookup stayed bounded: {elapsed:?}"
    );
}

/// `PATH` for a lookup that finds the shim in `dir` first and keeps the
/// fixture's own `PATH` behind it for the shim's utilities.
fn shim_path(fx: &Fixture, dir: &Path) -> std::ffi::OsString {
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .expect("the fixture sets PATH");
    let mut path = dir.as_os_str().to_os_string();
    path.push(":");
    path.push(inherited);
    path
}

/// A `which` that writes past a pipe buffer on stderr before it prints a path
/// is accepted: the pipes drain while the child runs, within the deadline.
#[test]
fn a_chatty_checksum_lookup_is_accepted_within_the_deadline() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("chatty-which");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(
        &dir.join("which"),
        "#!/bin/sh\nhead -c 2097152 /dev/zero >&2\necho /opt/chatty/sha256sum\n",
    );

    let started = Instant::now();
    let found = which_lookup_in(&fx, "sha256sum", Some(&shim_path(&fx, &dir)));
    let elapsed = started.elapsed();

    assert_eq!(found.as_deref(), Some("/opt/chatty/sha256sum"));
    assert!(
        elapsed < WHICH_TIMEOUT,
        "the lookup beat its deadline: {elapsed:?}"
    );
}

/// A `which` that exits but leaves a background child holding its stderr open
/// counts as missing at the one deadline, instead of panicking from the pipe
/// drain, and the checksum fallback stays available.
#[test]
fn a_lookup_that_retains_its_pipe_counts_as_missing() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("retained-which");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(
        &dir.join("which"),
        "#!/bin/sh\nsleep 20 &\necho /opt/retained/sha256sum\n",
    );

    let started = Instant::now();
    let found = which_lookup_in(&fx, "sha256sum", Some(&shim_path(&fx, &dir)));
    let elapsed = started.elapsed();

    assert!(found.is_none(), "a retained pipe counts as missing");
    assert!(
        elapsed < WHICH_TIMEOUT + Duration::from_secs(5),
        "the retained pipe stayed within the one deadline: {elapsed:?}"
    );
}

/// The checksum backing built on a stalled `which` fails fast with the
/// missing-tool panic instead of blocking the fixture before the check runs.
#[test]
fn a_stalled_checksum_backing_fails_fast_instead_of_hanging() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("stall-which-backing");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable(&dir.join("which"), "#!/bin/sh\nexec sleep 600\n");
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .expect("the fixture sets PATH");
    let mut path = dir.as_os_str().to_os_string();
    path.push(":");
    path.push(inherited);

    let started = Instant::now();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Checksum::Sha256sum.backing_in(&fx, Some(&path))
    }));
    let elapsed = started.elapsed();

    let panic = outcome.expect_err("a stalled backing panics missing-tool");
    let message = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    assert!(
        message.contains("host has neither checksum tool"),
        "the stall fails as missing tools, not as a hang: {message}"
    );
    assert!(
        elapsed < 2 * WHICH_TIMEOUT + Duration::from_secs(30),
        "a stalled backing stayed bounded: {elapsed:?}"
    );
}

#[test]
fn an_early_cli_exit_is_reported_without_waiting_for_the_barrier() {
    use std::process::Stdio;

    let fx = Fixture::new();
    let ready = fx.elsewhere("never-ready");
    let release = fx.elsewhere("release");
    let _release_guard = Release::new(&release);
    let mut child = ChildGuard::new(
        fx.cmd(&["check", "--unknown-option"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let started = Instant::now();
    let error = within_wait(&mut child, &ready).unwrap_err();
    assert!(error.contains("exited before its paused read"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5), "{error}");
    let output = child.finish();
    assert!(!output.status.success());
}

/// A shim whose release came first, as when an assertion unwinds between the
/// ready marker and the shim's wait: it signals ready, finds the release already
/// made and runs on. Ordered by construction, with no sleep or load.
#[test]
fn a_shim_that_waits_after_the_release_was_dropped_still_runs() {
    use std::process::Stdio;

    let fx = Fixture::new();
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let marker = fx.elsewhere("paused");
    let shim = fx.elsewhere("bin/shim");
    pausing_shim(&shim, TRUE, &ready, &release, &marker);
    drop(Release::new(&release));
    assert!(!ready.exists(), "the shim has not started yet");

    let mut child = ChildGuard::new(
        fx.command(&shim)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.child().try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "the late shim stayed blocked");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "{status}");
    assert!(ready.exists());
}

/// An unwind writes the release and then removes the fixture, so a shim still
/// waiting by then must stop rather than poll for a file the removal took.
#[test]
fn a_shim_still_waiting_when_its_fixture_is_removed_stops() {
    use std::process::Stdio;

    let fx = Fixture::new();
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let marker = fx.elsewhere("paused");
    let shim = fx.elsewhere("bin/shim");
    pausing_shim(&shim, TRUE, &ready, &release, &marker);
    let mut child = ChildGuard::new(
        fx.command(&shim)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    within_wait(&mut child, &ready).unwrap();
    drop(Release::new(&release));
    std::fs::remove_dir_all(release.parent().unwrap()).unwrap();
    let deadline = Instant::now() + WAIT;
    while child.child().try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "the shim kept polling a fixture that was removed"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Keep a writer to the previous inode in a child while publishing and
/// executing its replacement. The pipes order the overlap without timing.
#[cfg(target_os = "linux")]
#[test]
fn published_executable_runs_with_an_inherited_writer() {
    use std::io::{ErrorKind, Write};
    use std::process::Stdio;
    use support::CommandDeadline as _;

    let fx = Fixture::new();
    let script = fx.elsewhere("bin/just-written.sh");
    write_executable(&script, "#!/bin/sh\nexit 1\n");
    let mut holder = ChildGuard::new(
        fx.command("sh")
            .args(["-c", "exec 3>\"$1\"; echo ready; read release", "holder"])
            .arg(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    assert_eq!(holder.read_line().trim(), "ready");
    assert_eq!(
        fx.command(&script).spawn().unwrap_err().kind(),
        ErrorKind::ExecutableFileBusy
    );
    write_executable(&script, "#!/bin/sh\nexit 0\n");
    let out = fx.command(&script).output_with_deadline().unwrap();
    assert!(out.status.success());
    holder
        .child()
        .stdin
        .take()
        .unwrap()
        .write_all(b"release\n")
        .unwrap();
    assert!(holder.finish().status.success());
    let missing = fx
        .command(fx.elsewhere("missing"))
        .output_with_deadline()
        .unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

/// A command that reads stdin ends at once under `output_with_deadline` even
/// when the test process itself holds an open stdin pipe (as under `cargo test`
/// in a terminal).
#[test]
fn output_with_deadline_gives_the_child_an_empty_input() {
    use support::CommandDeadline as _;

    const CHILD_ENV: &str = "CANON_TEST_OUTPUT_DEADLINE_CHILD";
    let fx = Fixture::new();
    if std::env::var_os(CHILD_ENV).is_some() {
        let out = fx.command("cat").output_with_deadline().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        return;
    }
    let runner = "\
import os, signal, subprocess, sys
read_fd, write_fd = os.pipe()
env = dict(os.environ, CANON_TEST_OUTPUT_DEADLINE_CHILD='1')
proc = subprocess.Popen(
    [sys.argv[1], '--exact', 'output_with_deadline_gives_the_child_an_empty_input', '--nocapture'],
    stdin=read_fd,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    env=env,
    start_new_session=True,
)
os.close(read_fd)
try:
    stdout, stderr = proc.communicate(timeout=5)
except subprocess.TimeoutExpired:
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    stdout, stderr = proc.communicate()
    sys.stderr.write('child hung reading open stdin\\n')
    sys.stderr.write(stderr.decode('utf-8', 'replace'))
    sys.exit(1)
finally:
    os.close(write_fd)
sys.stdout.write(stdout.decode('utf-8', 'replace'))
sys.stderr.write(stderr.decode('utf-8', 'replace'))
sys.exit(proc.returncode)
";
    let out = fx
        .command("python3")
        .args(["-I", "-c", runner])
        .arg(std::env::current_exe().unwrap())
        .output_with_deadline()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
}

/// A copier that never finishes fails the fixture at its deadline. The `exec`
/// makes `sleep` the copier process itself, so killing the guarded child ends
/// the stall.
#[test]
#[should_panic(expected = "executable copy did not finish within")]
fn a_stalled_executable_copy_fails_the_fixture_at_its_deadline() {
    let fx = Fixture::new();
    let stall = fx.elsewhere("bin/stall");
    write_executable(&stall, "#!/bin/sh\nexec sleep 600\n");
    write_executable_with(
        &stall,
        &fx.elsewhere("bin/never"),
        "#!/bin/sh\nexit 0\n",
        Duration::from_millis(200),
    );
}

/// The goldens folder.
fn goldens() -> Goldens {
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
}

/// The example canon as a repository with one commit. Returns the
/// directory and the commit.
fn canon(fx: &Fixture) -> (PathBuf, String) {
    let dir = fx.canon("canon");
    fx.git(&dir, &["init", "-q"]);
    let commit = commit(fx, &dir, "canon v1");
    fx.serve("https://example.invalid/canon", &dir);
    (dir, commit)
}

/// Commit everything in `dir` and return the commit.
fn commit(fx: &Fixture, dir: &Path, message: &str) -> String {
    fx.git(dir, &["add", "-A"]);
    fx.git(dir, &["commit", "-q", "-m", message]);
    let out = fx
        .command("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    text(&out.stdout).trim().to_owned()
}

/// An adopter of STD-01 from `https://example.invalid/canon`, synced from
/// the local clone `canon`, with no mirror.
fn adopter(fx: &Fixture, canon: &Path) -> PathBuf {
    let dir = fx.elsewhere("repo");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();
    let canon = canon.display().to_string();
    let out = run_in(fx, &dir, &["sync", "--canon", &canon]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    dir
}

/// The binary with `args`, run in `dir`.
fn run_in(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output().unwrap()
}

/// `canon check --json` with `args` in `dir`: its exit code, its payload
/// and the error line on stderr, when there is one.
fn check(
    fx: &Fixture,
    dir: &Path,
    args: &[&str],
) -> (Option<i32>, serde_json::Value, serde_json::Value) {
    let mut all = vec!["check", "--json"];
    all.extend(args);
    let out = run_in(fx, dir, &all);
    let payload = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let error = text(&out.stderr)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    (out.status.code(), payload, error)
}

/// `chmod <mode> <path>`, which must succeed.
fn chmod(fx: &Fixture, mode: &str, path: &Path) {
    let out = fx.command("chmod").arg(mode).arg(path).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// Text of a stream.
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn check_passes_a_clean_adopter_and_measures_each_pin_against_the_canon() {
    let fx = Fixture::new();
    let (canon, first) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let at = canon.display().to_string();

    let (code, clean, _) = check(&fx, &dir, &["--canon", &at]);
    let one = canon.join("standards/STD-01-todo-comments");
    std::fs::write(one.join("why.md"), "# Why\n\nReworded.\n").unwrap();
    commit(&fx, &canon, "editorial");
    let (_, editorial, _) = check(&fx, &dir, &["--canon", &at]);
    let rules = std::fs::read_to_string(one.join("STD-01.md")).unwrap();
    std::fs::write(
        one.join("STD-01.md"),
        rules.replace("version: 1", "version: 2"),
    )
    .unwrap();
    commit(&fx, &canon, "STD-01 v2");
    let (_, behind, _) = check(&fx, &dir, &["--canon", &at]);
    let (_, pinned, _) = check(&fx, &dir, &["--canon", &at, "--to", &first]);
    let out = run_in(&fx, &dir, &["sync", "--canon", &at]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let (_, ahead, _) = check(&fx, &dir, &["--canon", &at, "--to", &first]);

    assert_eq!(code, Some(0), "{clean}");
    let shown = serde_json::to_string_pretty(&clean)
        .unwrap()
        .replace(&at, "<canon>")
        .replace(&dir.display().to_string(), "<repo>")
        .replace(&first, "<commit>");
    goldens().assert("output/check.json", &format!("{shown}\n"));
    let distance = |value: &serde_json::Value| value["standards"][0]["distance"].clone();
    assert_eq!(distance(&editorial), "editorial");
    assert_eq!(distance(&behind), "behind");
    assert_eq!(behind["standards"][0]["current"], 2);
    assert_eq!(distance(&pinned), "current");
    assert_eq!(distance(&ahead), "ahead");
}

#[test]
fn check_fails_findings_and_tampering_with_1_and_a_check_that_cannot_run_with_2() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.rs"), "// TODO tidy\n").unwrap();

    let (found, finding, found_error) = check(&fx, &dir, &[]);
    std::fs::write(dir.join("src/main.rs"), "// done\n").unwrap();
    let locked = dir.join("src/locked");
    std::fs::create_dir_all(&locked).unwrap();
    chmod(&fx, "000", &locked);
    let (broken, _, broken_error) = check(&fx, &dir, &[]);
    chmod(&fx, "755", &locked);
    let rules = dir.join("docs/standards/STD-01-todo-comments/STD-01.md");
    let text_before = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, format!("{text_before}\nEdited.\n")).unwrap();
    let (tampered, _, tampered_error) = check(&fx, &dir, &[]);

    assert_eq!(found, Some(1), "{finding}");
    assert_eq!(finding["exit"], 1);
    let lines = finding["lines"].to_string();
    assert!(
        lines.contains("STD-01 §R1 src/main.rs:1: TODO names no tracked item"),
        "{lines}"
    );
    assert_eq!(found_error["code"], "check_failed");
    assert_eq!(broken, Some(2), "{broken_error}");
    assert_eq!(broken_error["code"], "check_cannot_run");
    assert_eq!(tampered, Some(1), "{tampered_error}");
    assert_eq!(tampered_error["code"], "check_failed");
}

#[test]
fn an_oversized_lock_still_reports_script_integrity_and_unavailable_distance() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let lock = dir.join("docs/standards/canon.lock");
    std::fs::write(&lock, vec![b'x'; 4 * 1024 * 1024 + 1]).unwrap();
    let script = fx
        .command("sh")
        .current_dir(&dir)
        .arg("docs/standards/check.sh")
        .output()
        .unwrap();
    let at = canon.display().to_string();
    let out = run_in(&fx, &dir, &["check", "--json", "--canon", &at]);
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let lines: Vec<&str> = payload["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    assert_eq!(script.status.code(), Some(1));
    assert_eq!(out.status.code(), script.status.code());
    assert_eq!(lines.join("\n"), text(&script.stderr).trim_end());
    assert!(lines.iter().any(|line| line.contains("canon.lock")));
    assert_eq!(payload["standards"], serde_json::json!([]));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("pins are not measured") && stderr.contains("canon.lock"),
        "{stderr}"
    );
    assert!(stderr.contains("check_failed"), "{stderr}");
}

#[test]
fn a_symlinked_lock_is_refused_not_reported_clean() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let lock = dir.join("docs/standards/canon.lock");
    let copy = fx.elsewhere("canon.lock.copy");
    std::fs::copy(&lock, &copy).unwrap();
    std::fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink(&copy, &lock).unwrap();
    let at = canon.display().to_string();
    let (code, payload, error) = check(&fx, &dir, &["--canon", &at]);

    assert_ne!(code, Some(0), "{payload} {error}");
    assert_eq!(error["code"], "path_link", "{payload} {error}");
}

#[test]
fn a_special_file_lock_is_refused_not_reported_clean() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let lock = dir.join("docs/standards/canon.lock");
    std::fs::remove_file(&lock).unwrap();
    let made = fx.command("mkfifo").arg(&lock).status().unwrap();
    assert!(made.success());
    let at = canon.display().to_string();
    let (code, payload, error) = check(&fx, &dir, &["--canon", &at]);

    assert_ne!(code, Some(0), "{payload} {error}");
    assert_eq!(error["code"], "path_not_regular", "{payload} {error}");
}

#[test]
fn check_without_a_canon_omits_the_distance_and_never_fetches() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let unsynced = fx.elsewhere("bare");
    std::fs::create_dir_all(&unsynced).unwrap();
    std::fs::write(
        unsynced.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();

    let (code, payload, _) = check(&fx, &dir, &[]);
    let (pinned, _, pinned_error) = check(&fx, &dir, &["--to", "HEAD"]);
    let (missing, _, missing_error) = check(&fx, &unsynced, &[]);

    assert_eq!(code, Some(0), "{payload}");
    assert_eq!(payload["canon"], serde_json::Value::Null);
    assert_eq!(payload["standards"], serde_json::json!([]));
    assert!(!fx.root().join("canons").exists(), "a check never fetches");
    assert_eq!(pinned, Some(1), "{pinned_error}");
    assert_eq!(pinned_error["code"], "canon_not_fetched");
    assert_eq!(missing, Some(2), "{missing_error}");
    assert_eq!(missing_error["code"], "check_cannot_run");
}

#[test]
fn a_pin_the_canon_lacks_is_missing_and_one_it_cannot_read_is_unreadable() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let at = canon.display().to_string();
    let one = canon.join("standards/STD-01-todo-comments");
    let rules = std::fs::read_to_string(one.join("STD-01.md")).unwrap();
    std::fs::write(
        one.join("STD-01.md"),
        rules.replace("version: 1", "version: one"),
    )
    .unwrap();
    commit(&fx, &canon, "STD-01 with no version");
    let (_, unreadable, _) = check(&fx, &dir, &["--canon", &at]);
    std::fs::rename(&one, canon.join("standards/STD-03-other")).unwrap();
    commit(&fx, &canon, "STD-01 gone, another standard left");
    let (code, missing, _) = check(&fx, &dir, &["--canon", &at]);

    assert_eq!(unreadable["standards"][0]["distance"], "unreadable");
    assert_eq!(
        unreadable["standards"][0]["current"],
        serde_json::Value::Null
    );
    assert_eq!(code, Some(0), "a distance never fails the check: {missing}");
    assert_eq!(missing["standards"][0]["distance"], "missing");
}

#[test]
fn a_zero_version_is_unreadable_and_never_ahead() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let at = canon.display().to_string();
    let one = canon.join("standards/STD-01-todo-comments");
    let rules = std::fs::read_to_string(one.join("STD-01.md")).unwrap();
    std::fs::write(
        one.join("STD-01.md"),
        rules.replace("version: 1", "version: 0"),
    )
    .unwrap();
    commit(&fx, &canon, "STD-01 at version zero");
    let (code, zero, _) = check(&fx, &dir, &["--canon", &at]);

    assert_eq!(code, Some(0), "a distance never fails the check: {zero}");
    assert_eq!(zero["standards"][0]["distance"], "unreadable");
    assert_eq!(zero["standards"][0]["current"], serde_json::Value::Null);
}

#[test]
fn a_canon_that_cannot_be_read_is_a_notice_unless_it_was_asked_for() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    std::fs::write(
        dir.join("canon.toml"),
        "[adopt]\ncanon = \"/a/local/path\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();
    std::fs::create_dir_all(fx.root().join("canons")).unwrap();
    let out = run_in(&fx, &dir, &["check", "--json"]);
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let broken = fx.elsewhere("broken");
    support::copy_dir(&canon, &broken);
    std::fs::write(broken.join("canon.toml"), "[canon\n").unwrap();
    commit(&fx, &broken, "broken canon.toml");
    let at = broken.display().to_string();
    let (asked, _, asked_error) = check(&fx, &dir, &["--canon", &at]);

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(payload["canon"], serde_json::Value::Null);
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("could not be read") && stderr.contains("canon_url_unsupported"),
        "{stderr}"
    );
    assert_eq!(asked, Some(1), "{asked_error}");
    assert_ne!(asked_error["code"], serde_json::Value::Null);
}

#[test]
fn a_to_naming_a_canon_url_it_cannot_read_exits_2_with_no_payload() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let at = canon.display().to_string();
    std::fs::create_dir_all(fx.root().join("canons")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        "[adopt]\ncanon = \"ftp://example.invalid/example\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();

    let out = run_in(&fx, &dir, &["check", "--json", "--to", "HEAD"]);
    let error: serde_json::Value = text(&out.stderr)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();

    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(out.stdout.is_empty(), "{}", text(&out.stdout));
    assert_eq!(error["code"], "canon_url_unsupported");

    // With --canon the declared URL is never read, so the script runs.
    let (code, _, by_canon_error) = check(&fx, &dir, &["--canon", &at, "--to", "HEAD"]);
    assert_eq!(code, Some(0), "{by_canon_error}");
}

#[test]
fn a_missing_mirror_or_revision_under_an_explicit_selection_exits_1() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let at = canon.display().to_string();
    std::fs::create_dir_all(fx.root().join("canons")).unwrap();

    let (no_mirror, _, no_mirror_error) = check(&fx, &dir, &["--to", "HEAD"]);
    let (no_rev, _, no_rev_error) = check(&fx, &dir, &["--canon", &at, "--to", "no-such-rev"]);

    assert_eq!(no_mirror, Some(1), "{no_mirror_error}");
    assert_eq!(no_mirror_error["code"], "canon_not_fetched");
    assert_eq!(no_rev, Some(1), "{no_rev_error}");
    assert_eq!(no_rev_error["code"], "rev_unknown");
}

#[test]
fn the_script_gets_only_the_allow_listed_environment() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    std::fs::write(
        canon.join("standards/STD-01-todo-comments/checks/env.sh"),
        "#!/bin/sh\n[ -n \"$CANON_TEST_PARENT\" ] && { echo leaked; exit 1; }\n\
         [ -n \"$PATH\" ] || { echo no-path; exit 1; }\nexit 0\n",
    )
    .unwrap();
    commit(&fx, &canon, "env check");
    let dir = adopter(&fx, &canon);
    let mut cmd = fx.cmd(&["check", "--json"]);
    cmd.current_dir(&dir).env("CANON_TEST_PARENT", "set");
    let out = cmd.output().unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(out.status.code(), Some(0), "{payload}");
    assert!(
        !payload["lines"].to_string().contains("leaked"),
        "{payload}"
    );
    let direct = fx
        .command("sh")
        .current_dir(&dir)
        .arg("docs/standards/check.sh")
        .env("CANON_TEST_PARENT", "set")
        .output()
        .unwrap();
    assert_eq!(direct.status.code(), Some(0), "{}", text(&direct.stdout));
    assert!(
        !text(&direct.stdout).contains("leaked"),
        "{}",
        text(&direct.stdout)
    );
}

#[test]
fn a_symlinked_check_sh_is_refused_and_never_run() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let outside = fx.elsewhere("outside.sh");
    let mark = fx.elsewhere("ran-outside");
    std::fs::write(
        &outside,
        format!("#!/bin/sh\n: > '{}'\nexit 0\n", mark.display()),
    )
    .unwrap();
    let script = dir.join("docs/standards/check.sh");
    std::fs::remove_file(&script).unwrap();
    std::os::unix::fs::symlink(&outside, &script).unwrap();
    let (code, _, error) = check(&fx, &dir, &[]);

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "path_link");
    assert!(!mark.exists(), "the link's target never runs");
}

#[test]
fn a_vendored_path_that_starts_with_a_dash_is_a_path_not_an_option() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = fx.elsewhere("dash");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n\
         path = \"-x\"\n",
    )
    .unwrap();
    let at = canon.display().to_string();
    let out = run_in(&fx, &dir, &["sync", "--canon", &at]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let (code, payload, error) = check(&fx, &dir, &[]);

    assert_eq!(code, Some(0), "{payload} {error}");
    assert_eq!(payload["exit"], 0);
}

#[test]
fn check_rejects_pins_changed_by_a_completed_sync_during_measurement() {
    use std::process::Stdio;

    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let rules = canon.join("standards/STD-01-todo-comments/STD-01.md");
    let original = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, original.replace("version: 1", "version: 2")).unwrap();
    commit(&fx, &canon, "version 2");
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let bin = fx.elsewhere("bin/git");
    let real_git = fx.command("which").arg("git").output().unwrap();
    assert!(real_git.status.success());
    let real_git = text(&real_git.stdout).trim().to_owned();
    let marker = fx.elsewhere("paused");
    pausing_shim(&bin, &real_git, &ready, &release, &marker);
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap();
    let mut path = bin.parent().unwrap().as_os_str().to_os_string();
    path.push(":");
    path.push(inherited);
    let at = canon.display().to_string();
    let mut child = ChildGuard::new(
        fx.cmd(&["check", "--json", "--canon", &at])
            .current_dir(&dir)
            .env("PATH", path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    within_wait(&mut child, &ready).unwrap();
    let synced = run_in(&fx, &dir, &["sync", "--canon", &at]);
    release_guard.signal();
    let out = child.finish();
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit", "{}", text(&out.stdout));
    let (code, fresh, _) = check(&fx, &dir, &["--canon", &at]);
    assert_eq!(code, Some(0));
    assert_eq!(fresh["standards"][0]["pinned"], 2);
    assert_eq!(fresh["standards"][0]["distance"], "current");
}

#[test]
fn check_rejects_an_oversized_lock_restored_during_measurement() {
    use std::process::Stdio;

    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let lock = dir.join("docs/standards/canon.lock");
    std::fs::write(&lock, vec![b'x'; 4 * 1024 * 1024 + 1]).unwrap();
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let bin = fx.elsewhere("bin/git");
    let real_git = fx.command("which").arg("git").output().unwrap();
    assert!(real_git.status.success());
    let real_git = text(&real_git.stdout).trim().to_owned();
    let marker = fx.elsewhere("paused");
    pausing_shim(&bin, &real_git, &ready, &release, &marker);
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap();
    let mut path = bin.parent().unwrap().as_os_str().to_os_string();
    path.push(":");
    path.push(inherited);
    let at = canon.display().to_string();
    let mut child = ChildGuard::new(
        fx.cmd(&["check", "--json", "--canon", &at])
            .current_dir(&dir)
            .env("PATH", path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    within_wait(&mut child, &ready).unwrap();
    std::fs::remove_file(&lock).unwrap();
    let synced = run_in(&fx, &dir, &["sync", "--canon", &at]);
    release_guard.signal();
    let out = child.finish();
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit", "{}", text(&out.stdout));
    let (code, fresh, _) = check(&fx, &dir, &["--canon", &at]);
    assert_eq!(code, Some(0));
    assert_eq!(fresh["standards"][0]["pinned"], 1);
    assert_eq!(fresh["standards"][0]["distance"], "current");
}

#[test]
fn check_refuses_a_worktree_locked_by_a_writer() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let held = std::fs::File::open(&dir).unwrap();
    held.try_lock().unwrap();
    let (code, _, error) = check(&fx, &dir, &[]);
    held.unlock().unwrap();

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "concurrent_edit");
}

/// A `PATH` with only the chosen checksum tool, so the check takes that
/// branch on every host: `sha256sum` alone is its first choice and `shasum`
/// alone is its fallback, as on macOS. A folder that links the
/// [`CHECK_TOOLS`] and a shim named for the tool which pauses the first
/// script that calls it. The shim signals `ready`, waits for `release`, then
/// runs the tool.
fn pausing_checksum(
    fx: &Fixture,
    tool: Checksum,
    ready: &Path,
    release: &Path,
) -> std::ffi::OsString {
    use std::os::unix::fs::symlink;

    let shim = fx.elsewhere(&format!("tools/{}", tool.name()));
    let dir = shim.parent().unwrap().to_path_buf();
    for tool in CHECK_TOOLS {
        let real = fx.command("which").arg(tool).output().unwrap();
        assert!(real.status.success(), "which {tool} failed");
        symlink(text(&real.stdout).trim(), dir.join(tool)).unwrap();
    }
    let real = tool.backing(fx);
    let marker = fx.elsewhere("paused");
    pausing_shim(&shim, &real, ready, release, &marker);
    dir.into_os_string()
}

/// Start `canon check --json` in `dir` with `path`, and return once the
/// checksum shim that [`pausing_checksum`] built into `path` (`sha256sum` or
/// `shasum`, whichever tool it was given) reaches the barrier: it has
/// signaled `ready` and waits for `release`.
fn paused_check(fx: &Fixture, dir: &Path, path: std::ffi::OsString, ready: &Path) -> ChildGuard {
    paused(fx, dir, &["check", "--json"], path, ready)
}

/// The binary with `args`, started in `dir` with `path`, once a shim in
/// `path` has signaled `ready`.
fn paused(
    fx: &Fixture,
    dir: &Path,
    args: &[&str],
    path: std::ffi::OsString,
    ready: &Path,
) -> ChildGuard {
    use std::process::Stdio;
    use support::CommandDeadline as _;

    let mut child = fx
        .cmd(args)
        .current_dir(dir)
        .env("PATH", path)
        .stderr(Stdio::piped())
        .spawn_guarded()
        .unwrap();
    within_wait(&mut child, ready).unwrap();
    child
}

fn overlapping_checks_both_run(tool: Checksum) {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let path = pausing_checksum(&fx, tool, &ready, &release);
    let child = paused_check(&fx, &dir, path, &ready);
    let (code, payload, error) = check(&fx, &dir, &[]);
    release_guard.signal();
    let first = child.finish();

    assert_eq!(code, Some(0), "{payload} {error}");
    assert_eq!(payload["exit"], 0);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
}

/// Commit STD-01 at version 2 in `canon`, so a sync to it rewrites the copy.
fn bump(fx: &Fixture, canon: &Path) {
    let rules = canon.join("standards/STD-01-todo-comments/STD-01.md");
    let original = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, original.replace("version: 1", "version: 2")).unwrap();
    commit(fx, canon, "version 2");
}

/// The paused check's output: refused with `concurrent_edit` after its
/// script ran, with no payload, so no result describes two generations.
fn assert_withheld(first: &Output, says: &str) {
    assert_eq!(first.status.code(), Some(1), "{}", text(&first.stderr));
    assert!(first.stdout.is_empty(), "{}", text(&first.stdout));
    let error: serde_json::Value = serde_json::from_slice(&first.stderr).unwrap();
    assert_eq!(error["code"], "concurrent_edit", "{error}");
    let message = error["error"].as_str().unwrap_or_default();
    assert!(message.contains(says), "{error}");
}

fn a_sync_during_a_check_supersedes_its_result(tool: Checksum) {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    bump(&fx, &canon);
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let path = pausing_checksum(&fx, tool, &ready, &release);
    let child = paused_check(&fx, &dir, path, &ready);
    let at = canon.display().to_string();
    // The check's script is paused in its integrity stage and holds no lock,
    // so the sync writes the next generation under it.
    let synced = run_in(&fx, &dir, &["sync", "--canon", &at]);
    release_guard.signal();
    let first = child.finish();
    let (code, fresh, error) = check(&fx, &dir, &["--canon", &at]);

    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    assert_withheld(&first, "changed while check.sh ran");
    assert_eq!(code, Some(0), "{fresh} {error}");
    assert_eq!(fresh["standards"][0]["pinned"], 2);
}

#[test]
fn overlapping_checks_both_run_the_script_with_only_sha256sum() {
    overlapping_checks_both_run(Checksum::Sha256sum);
}

#[test]
fn overlapping_checks_both_run_the_script_with_only_shasum() {
    overlapping_checks_both_run(Checksum::Shasum);
}

#[test]
fn a_sync_during_a_check_supersedes_its_result_with_only_sha256sum() {
    a_sync_during_a_check_supersedes_its_result(Checksum::Sha256sum);
}

#[test]
fn a_sync_during_a_check_supersedes_its_result_with_only_shasum() {
    a_sync_during_a_check_supersedes_its_result(Checksum::Shasum);
}

/// An instruction file absent when the check stamped it, which becomes a link
/// that cannot be followed (here, one pointing outside the root) while
/// check.sh runs, supersedes the check: its result is not reported.
#[test]
fn a_check_whose_absent_instruction_file_became_an_unfollowable_link_is_superseded() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    std::fs::remove_file(dir.join("AGENTS.md")).unwrap();
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let path = pausing_checksum(&fx, Checksum::Sha256sum, &ready, &release);
    let child = paused_check(&fx, &dir, path, &ready);
    let outside = fx.elsewhere("outside.md");
    std::fs::write(&outside, "# Outside\n").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("AGENTS.md")).unwrap();
    release_guard.signal();
    let first = child.finish();

    assert_withheld(&first, "AGENTS.md changed while check.sh ran");
}

/// A dangling instruction file link, `AGENTS.md` pointing at `target`, absent
/// when the check stamped it: `unfollowable` becoming a link that cannot be
/// followed (here, one pointing outside the root) while check.sh runs
/// supersedes the check.
fn a_check_whose_dangling_link_target_became_unfollowable_is_superseded(
    target: &str,
    unfollowable: &str,
) {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    std::fs::remove_file(dir.join("AGENTS.md")).unwrap();
    std::os::unix::fs::symlink(target, dir.join("AGENTS.md")).unwrap();
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let path = pausing_checksum(&fx, Checksum::Sha256sum, &ready, &release);
    let child = paused_check(&fx, &dir, path, &ready);
    let outside = fx.elsewhere("outside.md");
    std::fs::write(&outside, "# Outside\n").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join(unfollowable)).unwrap();
    release_guard.signal();
    let first = child.finish();

    assert_withheld(
        &first,
        &format!("{unfollowable} changed while check.sh ran"),
    );
}

#[test]
fn a_check_whose_dangling_link_target_became_an_unfollowable_link_is_superseded() {
    a_check_whose_dangling_link_target_became_unfollowable_is_superseded("CLAUDE.md", "CLAUDE.md");
}

#[test]
fn a_check_whose_dangling_link_target_lost_its_directory_to_a_link_is_superseded() {
    a_check_whose_dangling_link_target_became_unfollowable_is_superseded("sub/CLAUDE.md", "sub");
}

/// A sync that writes nothing during a check leaves the generation the
/// script read, so its result stands.
#[test]
fn a_sync_that_writes_nothing_during_a_check_leaves_its_result() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let path = pausing_checksum(&fx, Checksum::Sha256sum, &ready, &release);
    let child = paused_check(&fx, &dir, path, &ready);
    let at = canon.display().to_string();
    let synced = run_in(&fx, &dir, &["sync", "--canon", &at, "--json"]);
    release_guard.signal();
    let first = child.finish();

    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    let synced: serde_json::Value = serde_json::from_slice(&synced.stdout).unwrap();
    assert_eq!(synced["written"], 0, "{synced}");
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let payload: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(payload["exit"], 0, "{payload}");
}

/// A check whose script ends while a writer holds the lock cannot stamp the
/// generation again, so it is refused rather than reported.
#[test]
fn a_check_that_ends_while_a_writer_holds_the_lock_is_refused() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let ready = fx.elsewhere("ready");
    let release = fx.elsewhere("release");
    let mut release_guard = Release::new(&release);
    let path = pausing_checksum(&fx, Checksum::Sha256sum, &ready, &release);
    let child = paused_check(&fx, &dir, path, &ready);
    let held = std::fs::File::open(&dir).unwrap();
    held.try_lock().unwrap();
    release_guard.signal();
    let first = child.finish();
    held.unlock().unwrap();

    assert_withheld(&first, "another operation holds the worktree lock");
}

/// The message of the error line, which must name the format found and the
/// format this tool reads.
fn names_formats(error: &serde_json::Value, found: u32) {
    let message = error["error"].as_str().unwrap_or_default();
    assert!(
        message.contains(&format!("format {found} is not supported"))
            && message.contains("reads formats 1 and 2"),
        "{error}"
    );
}

#[test]
fn check_refuses_an_adopter_file_of_a_later_format_without_running_or_writing() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let config = std::fs::read_to_string(dir.join("canon.toml")).unwrap();
    let later = config.replacen("[adopt]\n", "[adopt]\nformat = 3\nsurprise = true\n", 1);
    let combined = format!(
        "[canon]\nformat = 1\nname = \"x\"\n\n{}",
        config.replacen("[adopt]\n", "[adopt]\nformat = 3\n", 1)
    );
    let at = canon.display().to_string();

    for text in [&later, &combined] {
        std::fs::write(dir.join("canon.toml"), text).unwrap();
        let before = tree(&dir);
        let (code, payload, error) = check(&fx, &dir, &["--canon", &at]);

        assert_eq!(code, Some(1), "{error}");
        assert_eq!(error["code"], "format_unsupported", "{error}");
        assert!(payload.is_null(), "{payload}");
        names_formats(&error, 3);
        assert_eq!(tree(&dir), before, "the refusal wrote");
    }
    for text in [
        config.replacen("[adopt]\n", "[adopt]\nformat = 1\n", 1),
        config,
    ] {
        std::fs::write(dir.join("canon.toml"), text).unwrap();

        assert_eq!(check(&fx, &dir, &["--canon", &at]).0, Some(0));
    }
}

#[test]
fn check_refuses_a_lock_of_a_later_format_and_a_missing_lock_is_another_result() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = adopter(&fx, &canon);
    let at = canon.display().to_string();
    let lock = dir.join("docs/standards/canon.lock");
    let written = std::fs::read_to_string(&lock).unwrap();
    std::fs::write(&lock, written.replacen("format = 1", "format = 3", 1)).unwrap();
    let before = tree(&dir);

    let (code, payload, error) = check(&fx, &dir, &["--canon", &at]);

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "format_unsupported", "{error}");
    assert!(payload.is_null(), "no script ran: {payload}");
    names_formats(&error, 3);
    assert!(error["error"].as_str().unwrap().contains("canon.lock"));
    assert_eq!(tree(&dir), before, "the refusal wrote");

    std::fs::remove_file(&lock).unwrap();
    let missing = tree(&dir);
    let (code, payload, error) = check(&fx, &dir, &["--canon", &at]);

    assert!(
        error.is_null() || error["code"] != "format_unsupported",
        "{error}"
    );
    assert!(payload.is_object(), "a missing lock still runs the script");
    assert_ne!(code, Some(0), "the missing lock fails the integrity check");
    assert_eq!(tree(&dir), missing);
}

/// The canon with `checks/probe.py` in its one standard.
fn python_canon(fx: &Fixture, script: &str) -> PathBuf {
    let (canon, _) = canon(fx);
    std::fs::write(
        canon.join("standards/STD-01-todo-comments/checks/probe.py"),
        script.replace("@OWN@", &interpreter_own_names(fx)),
    )
    .unwrap();
    commit(fx, &canon, "python check");
    canon
}

/// The variables the `python3` that check.sh finds shows under an empty
/// environment. They come from the interpreter and the platform, not from the
/// caller, so the probe does not count them as leaked.
fn interpreter_own_names(fx: &Fixture) -> String {
    let path = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap();
    let mut assignment = std::ffi::OsString::from("PATH=");
    assignment.push(path);
    let out = fx
        .command("env")
        .arg("-i")
        .arg(assignment)
        .args([
            "python3",
            "-I",
            "-c",
            "import os; print(' '.join(os.environ))",
        ])
        .output()
        .unwrap();
    // Without a python3 the probe never runs, so no allowance is needed.
    text(&out.stdout).trim().to_owned()
}

#[test]
fn a_python_script_runs_isolated_from_the_root_in_the_cleared_environment() {
    let fx = Fixture::new();
    let canon = python_canon(&fx, PROBE);
    let dir = adopter(&fx, &canon);
    let mut cmd = fx.command("sh");
    cmd.current_dir(dir.join("docs"))
        .arg("standards/check.sh")
        .env("CANON_TEST_PARENT", "set")
        .env("PYTHONPATH", "/nonexistent")
        .env("PYTHONSTARTUP", "/nonexistent");
    let out = cmd.output().unwrap();

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stdout));
    assert!(
        text(&out.stdout).contains("checks clean"),
        "{}",
        text(&out.stdout)
    );
    assert!(
        !dir.join("docs/standards/STD-01-todo-comments/checks/__pycache__")
            .exists()
    );
}

#[test]
fn a_python_script_prints_findings_the_same_way_a_shell_script_does() {
    let fx = Fixture::new();
    let canon = python_canon(
        &fx,
        "print('STD-01 §R1 src/a.py:7: found')\nprint('STD-01 §R1 src/b.py: no line')\nraise SystemExit(1)\n",
    );
    let dir = adopter(&fx, &canon);
    let (code, payload, error) = check(&fx, &dir, &[]);
    let lines = payload["lines"].to_string();

    assert_eq!(code, Some(1), "{payload} {error}");
    assert!(lines.contains("STD-01 §R1 src/a.py:7: found"), "{lines}");
    assert!(lines.contains("STD-01 §R1 src/b.py: no line"), "{lines}");
}

#[test]
fn a_python_script_without_python3_is_a_check_that_cannot_run() {
    use std::os::unix::fs::symlink;

    let fx = Fixture::new();
    let canon = python_canon(&fx, PROBE);
    let dir = adopter(&fx, &canon);
    let tools = fx
        .elsewhere("no-python/placeholder")
        .parent()
        .unwrap()
        .to_path_buf();
    for tool in CHECK_TOOLS {
        let real = fx.command("which").arg(tool).output().unwrap();
        assert!(real.status.success(), "which {tool} failed");
        symlink(text(&real.stdout).trim(), tools.join(tool)).unwrap();
    }
    symlink(Checksum::Sha256sum.backing(&fx), tools.join("sha256sum")).unwrap();
    let out = fx
        .command(tools.join("sh"))
        .current_dir(&dir)
        .arg("docs/standards/check.sh")
        .env("PATH", &tools)
        .output()
        .unwrap();
    let stderr = text(&out.stderr);

    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("checks/probe.py: python3 is not installed"),
        "{stderr}"
    );
}

/// `sh docs/standards/check.sh` in `dir`, the way CI runs it with no canon
/// binary: its exit code, stdout and stderr.
fn run_script(fx: &Fixture, dir: &Path) -> (Option<i32>, String, String) {
    let out = fx
        .command("sh")
        .current_dir(dir)
        .arg("docs/standards/check.sh")
        .output()
        .unwrap();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

/// Update one generated check's digest in the manifest after changing it.
fn refresh_checksum(fx: &Fixture, standards: &Path, relative: &str) {
    let checksum = Checksum::Sha256sum.backing(fx);
    let digest = fx
        .command(checksum)
        .arg(relative)
        .current_dir(standards)
        .output()
        .unwrap();
    assert!(digest.status.success(), "{}", text(&digest.stderr));
    let digest = text(&digest.stdout)
        .split_whitespace()
        .next()
        .expect("checksum output has a digest")
        .to_owned();

    let sums_path = standards.join("SHA256SUMS");
    let sums = std::fs::read_to_string(&sums_path).unwrap();
    let mut replaced = false;
    let updated = sums
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            let _old_digest = fields.next();
            let path = fields.next().unwrap_or_default();
            if path == relative {
                replaced = true;
                format!("{digest}  {path}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(replaced, "{relative} is listed in SHA256SUMS");
    std::fs::write(sums_path, format!("{updated}\n")).unwrap();
}

/// The adopter with `src/a.rs` holding two untracked TODOs and `src/b.rs`
/// holding one.
fn adopter_with_todos(fx: &Fixture) -> PathBuf {
    let (canon, _) = canon(fx);
    let dir = adopter(fx, &canon);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n// TODO two\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// TODO three\n").unwrap();
    dir
}

#[test]
fn with_no_baseline_any_finding_fails_the_script() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    let (code, stdout, stderr) = run_script(&fx, &dir);

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("STD-01 §R1 src/a.rs:1: TODO names no tracked item"));
    assert!(!stderr.contains("baseline"), "{stderr}");
}

#[test]
fn a_path_at_or_under_its_baseline_count_passes_and_a_lower_count_is_noticed() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    let (at, stdout, stderr) = run_script(&fx, &dir);
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n").unwrap();
    let (under, _, notice) = run_script(&fx, &dir);
    std::fs::write(dir.join("src/b.rs"), "// done\n").unwrap();
    let (gone, _, removed) = run_script(&fx, &dir);

    assert_eq!(at, Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("checks clean"), "{stdout}");
    assert!(!stderr.contains("notice"), "{stderr}");
    assert_eq!(under, Some(0), "{notice}");
    assert!(
        notice.contains(
            "canon check: notice: STD-01 §R1 src/a.rs: 1 finding, canon.baseline records 2; \
             the baseline can be lowered"
        ),
        "{notice}"
    );
    assert_eq!(gone, Some(0), "{removed}");
    assert!(
        removed.contains("STD-01 §R1 src/b.rs: no findings, canon.baseline records 1"),
        "{removed}"
    );
}

#[test]
fn a_path_over_its_count_and_a_finding_with_no_entry_fail_and_are_printed() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t1\tsrc/a.rs\n").unwrap();
    let (code, stdout, stderr) = run_script(&fx, &dir);

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(
        stderr.contains(
            "canon check: FAIL: STD-01 §R1 src/a.rs: 2 findings, canon.baseline allows 1"
        ),
        "{stderr}"
    );
    assert!(
        stderr
            .contains("canon check: FAIL: STD-01 §R1 src/b.rs: 1 finding, no canon.baseline entry"),
        "{stderr}"
    );
    assert!(!stdout.contains("checks clean"), "{stdout}");
}

#[test]
fn a_baseline_line_the_script_cannot_read_is_a_check_that_cannot_run() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R01\t1\tsrc/a.rs\nSTD-1 §R1\t1\tsrc/a.rs\n\
         STD-01 §R1 1 src/b.rs\nSTD-01 §R1\t3\tsrc/a.rs\n",
    )
    .unwrap();
    let (code, _, stderr) = run_script(&fx, &dir);

    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("canon.baseline line 2: not"), "{stderr}");
    assert!(stderr.contains("canon.baseline line 3: not"), "{stderr}");
    assert!(stderr.contains("canon.baseline line 4: not"), "{stderr}");
    assert!(
        stderr.contains("canon.baseline line 5: STD-01 §R1 for src/a.rs repeats"),
        "{stderr}"
    );
}

#[test]
fn a_crlf_baseline_line_is_a_check_that_cannot_run_with_or_without_findings() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\r\nSTD-01 §R1\t1\tsrc/b.rs\r\n",
    )
    .unwrap();
    let (with, stdout, stderr) = run_script(&fx, &dir);
    std::fs::write(dir.join("src/a.rs"), "// done\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// done\n").unwrap();
    let (without, clean_stdout, clean_stderr) = run_script(&fx, &dir);

    assert_eq!(with, Some(2), "{stdout}{stderr}");
    assert!(stderr.contains("canon.baseline line 1: not"), "{stderr}");
    assert!(stderr.contains("canon.baseline line 2: not"), "{stderr}");
    assert_eq!(without, Some(2), "{clean_stdout}{clean_stderr}");
    assert!(!clean_stdout.contains("checks clean"), "{clean_stdout}");
}

#[test]
fn a_malformed_baseline_outranks_an_unstructured_child_failure_and_keeps_its_diagnostic() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    let relative = "STD-01-todo-comments/checks/todo-item.sh";
    let child = dir.join("docs/standards").join(relative);
    std::fs::write(&child, "#!/bin/sh\nexit 1\n").unwrap();
    refresh_checksum(&fx, &dir.join("docs/standards"), relative);
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t1\tsrc/a.rs\r\n").unwrap();

    let (code, stdout, stderr) = run_script(&fx, &dir);

    assert_eq!(code, Some(2), "{stdout}{stderr}");
    assert!(
        stderr.contains("canon check: cannot run: canon.baseline line 1: not"),
        "{stderr}"
    );
    assert!(stdout.is_empty(), "{stdout}");
}

/// A script that exits 1 and names no finding cannot run: exit 2 with or
/// without a baseline. A finding keeps exit 1
/// (`with_no_baseline_any_finding_fails_the_script`).
#[test]
fn a_child_exiting_1_without_a_finding_line_cannot_run_with_or_without_a_baseline() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    let relative = "STD-01-todo-comments/checks/todo-item.sh";
    let child = dir.join("docs/standards").join(relative);
    std::fs::write(&child, "#!/bin/sh\nexit 1\n").unwrap();
    refresh_checksum(&fx, &dir.join("docs/standards"), relative);
    let silent = "canon check: cannot run docs/standards/STD-01-todo-comments/checks/todo-item.sh \
                  (exit 1 without a finding line)";

    let (without, stdout, stderr) = run_script(&fx, &dir);
    assert_eq!(without, Some(2), "{stdout}{stderr}");
    assert!(stderr.contains(silent), "{stderr}");

    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t2\tsrc/a.rs\n").unwrap();
    let (with, stdout, stderr) = run_script(&fx, &dir);
    assert_eq!(with, Some(2), "{stdout}{stderr}");
    assert!(stderr.contains(silent), "{stderr}");
}

/// A script that exits 1 without a finding line is a check that cannot run,
/// unless another script's findings fail the run: then `check.sh` and plain
/// `canon check` exit 1 and report those findings. Findings that stay within
/// `canon.baseline` do not fail the run, so the same silent script exits 2.
#[test]
fn a_silent_script_yields_to_findings_that_fail_the_run() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, true);
    let silent = "canon check: cannot run docs/standards/STD-01-todo-comments/checks/silent.sh \
                  (exit 1 without a finding line)";

    let (failing, stdout, stderr) = run_script(&fx, &dir);
    let (code, _, error) = check(&fx, &dir, &[]);

    assert_eq!(failing, Some(1), "{stdout}{stderr}");
    assert!(
        stdout.contains("STD-01 §R1 src/a.rs:1: TODO names no tracked item"),
        "{stdout}"
    );
    assert!(stderr.contains(silent), "{stderr}");
    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "check_failed", "{error}");

    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    let (within, stdout, stderr) = run_script(&fx, &dir);
    let (code, _, error) = check(&fx, &dir, &[]);

    assert_eq!(within, Some(2), "{stdout}{stderr}");
    assert!(stderr.contains(silent), "{stderr}");
    assert_eq!(code, Some(2), "{error}");
    assert_eq!(error["code"], "check_cannot_run", "{error}");
}

#[test]
fn an_unreadable_baseline_is_a_check_that_cannot_run_with_or_without_findings() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    let baseline = dir.join("canon.baseline");
    std::fs::write(
        &baseline,
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    chmod(&fx, "000", &baseline);
    let (with, stdout, stderr) = run_script(&fx, &dir);
    std::fs::write(dir.join("src/a.rs"), "// done\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// done\n").unwrap();
    let (without, clean_stdout, clean_stderr) = run_script(&fx, &dir);

    assert_eq!(with, Some(2), "{stdout}{stderr}");
    assert_eq!(without, Some(2), "{clean_stdout}{clean_stderr}");
    assert!(
        clean_stderr.contains("canon check: cannot run: canon.baseline could not be read"),
        "{clean_stderr}"
    );
    assert!(!clean_stdout.contains("checks clean"), "{clean_stdout}");
}

#[test]
fn canon_check_runs_the_baseline_gate_through_the_script() {
    let fx = Fixture::new();
    let dir = adopter_with_todos(&fx);
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n",
    )
    .unwrap();
    let (clean, payload, _) = check(&fx, &dir, &[]);
    std::fs::write(dir.join("canon.baseline"), "STD-01 §R1\t2\tsrc/a.rs\n").unwrap();
    let (over, _, error) = check(&fx, &dir, &[]);

    assert_eq!(clean, Some(0), "{payload}");
    assert_eq!(over, Some(1), "{error}");
}

#[test]
fn integrity_runs_no_git_and_a_selected_script_keeps_its_own_dependencies() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    // A portable script that needs `git`, as a vendored STD-11 script does.
    std::fs::write(
        canon.join("standards/STD-01-todo-comments/checks/needs-git.sh"),
        "#!/bin/sh\ngit rev-parse --git-dir >/dev/null || exit 2\nexit 0\n",
    )
    .unwrap();
    commit(&fx, &canon, "a check that needs git");
    let dir = adopter(&fx, &canon);
    // A `git` first on the PATH that records each call; the script sees only the
    // PATH the check passes it.
    let shim = fx.elsewhere("bin/git");
    let called = fx.elsewhere("git-called");
    write_executable(
        &shim,
        format!(
            "#!/bin/sh\necho \"$*\" >> {:?}\nexit 0\n",
            called.display().to_string()
        ),
    );
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap_or_default();
    let mut path = shim.parent().unwrap().as_os_str().to_owned();
    path.push(":");
    path.push(inherited);
    let run = || {
        fx.command("sh")
            .current_dir(&dir)
            .arg("docs/standards/check.sh")
            .env("PATH", &path)
            .env("http_proxy", "http://127.0.0.1:9")
            .env("https_proxy", "http://127.0.0.1:9")
            .output()
            .unwrap()
    };

    // A changed vendored file fails the integrity stage, which runs no git, and
    // no selected script runs after it.
    let tracked = dir.join("docs/standards/STD-01-todo-comments/STD-01.md");
    let original = std::fs::read(&tracked).unwrap();
    let mut changed = original.clone();
    changed.extend_from_slice(b"\nhand edit\n");
    std::fs::write(&tracked, changed).unwrap();
    let tampered = run();
    std::fs::write(&tracked, original).unwrap();
    assert_eq!(
        tampered.status.code(),
        Some(1),
        "{}",
        text(&tampered.stderr)
    );
    assert!(
        !called.exists(),
        "the integrity stage or a script ran git after a failed integrity check"
    );

    // With integrity intact, the selected script runs and calls `git` itself.
    let clean = run();
    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean.stdout));
    let calls = std::fs::read_to_string(&called).unwrap_or_default();
    assert_eq!(
        calls.trim(),
        "rev-parse --git-dir",
        "only the selected script's own git call is expected"
    );
}

/// The binary with `args`, run in `dir` with the shared child deadline.
fn run_in_deadline(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    use support::CommandDeadline as _;

    let mut cmd = fx.cmd(args);
    cmd.current_dir(dir);
    cmd.output_with_deadline().unwrap()
}

/// `canon check --by-rule --json` in `dir`: its exit code, its payload and
/// the error object on stderr, when there is one.
fn check_by_rule(fx: &Fixture, dir: &Path) -> (Option<i32>, serde_json::Value, serde_json::Value) {
    check_by_rule_with(fx, dir, &[])
}

/// `canon check --by-rule --json` in `dir` with `extra` arguments, as
/// [`check_by_rule`] reads it.
fn check_by_rule_with(
    fx: &Fixture,
    dir: &Path,
    extra: &[&str],
) -> (Option<i32>, serde_json::Value, serde_json::Value) {
    let mut args = vec!["check", "--by-rule", "--json"];
    args.extend_from_slice(extra);
    let out = run_in_deadline(fx, dir, &args);
    let payload = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let error = text(&out.stderr)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    (out.status.code(), payload, error)
}

/// An adopter of the fixture canon's STD-01, synced, with `src/a.rs`
/// holding two untracked TODOs and `src/b.rs` one. When `silent_rule` is
/// true, R2 runs a script that exits 1 without printing a finding.
fn adopter_for_by_rule(fx: &Fixture, silent_rule: bool) -> PathBuf {
    let canon = fx.canon("canon");
    if silent_rule {
        let rules = canon.join("standards/STD-01-todo-comments/rules.toml");
        let source = std::fs::read_to_string(&rules).unwrap();
        let source = source.replace(
            "check = \"review\"\n",
            "check = \"portable\"\nscript = \"checks/silent.sh\"\n",
        );
        std::fs::write(rules, source).unwrap();
        let script = canon.join("standards/STD-01-todo-comments/checks/silent.sh");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(script, "#!/bin/sh\nexit 1\n").unwrap();
    }
    fx.git(&canon, &["init", "-q", "-b", "main"]);
    fx.git(&canon, &["add", "-A"]);
    fx.git(&canon, &["commit", "-q", "-m", "canon v1"]);
    let url = "https://example.invalid/canon";
    fx.serve(url, &canon);
    let dir = fx.elsewhere("adopter");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        format!("[adopt]\ncanon = \"{url}\"\nstandards = [\"STD-01\"]\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n// TODO two\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// TODO three\n").unwrap();
    let synced = run_in_deadline(fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));
    dir
}

/// Replace the vendored todo script with `body` and refresh its checksum,
/// so the generated `check.sh` still passes integrity and runs it.
fn replace_todo_script(fx: &Fixture, dir: &Path, body: &str) {
    let relative = "STD-01-todo-comments/checks/todo-item.sh";
    std::fs::write(dir.join("docs/standards").join(relative), body).unwrap();
    refresh_checksum(fx, &dir.join("docs/standards"), relative);
}

/// Build a POSIX sh check script that emits an optional finding on stdout,
/// `stdout_lines` lines of 1024 `'1'` bytes + newline on stdout, and
/// `stderr_lines` lines of 1024 `'2'` bytes + newline on stderr, then exits
/// with `exit_code`.
fn split_stream_script(
    finding: bool,
    stdout_lines: usize,
    stderr_lines: usize,
    exit_code: i32,
) -> String {
    let mut script = String::from("#!/bin/sh\n");
    if finding {
        script.push_str("printf 'STD-01 §R1 src/a.rs:1: diagnostic\\n'\n");
    }
    if stdout_lines > 0 {
        script.push_str(&format!(
            "awk 'BEGIN {{ s = \"11111111\"; for (i = 0; i < 7; i++) s = s s; for (i = 0; i < {stdout_lines}; i++) print s }}'\n"
        ));
    }
    if stderr_lines > 0 {
        script.push_str(&format!(
            "awk 'BEGIN {{ s = \"22222222\"; for (i = 0; i < 7; i++) s = s s; for (i = 0; i < {stderr_lines}; i++) print s }}' >&2\n"
        ));
    }
    script.push_str(&format!("exit {exit_code}\n"));
    script
}

/// Only stdout findings count in `--by-rule`: the same finding on stdout,
/// on stderr with exit 0, and on both. The generated `check.sh` is the
/// reference: it captures only a script's stdout, so a stderr-only finding
/// leaves it clean. Plain `check` still shows the stderr line in its
/// display.
#[test]
fn check_by_rule_counts_only_stdout_findings() {
    const FINDING: &str = "STD-01 §R1 src/a.rs:1: diagnostic";
    let cases = [
        (
            "stdout",
            "#!/bin/sh\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n'\nexit 1\n",
            Some(1),
            1,
        ),
        (
            "stderr",
            "#!/bin/sh\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n' >&2\nexit 0\n",
            Some(0),
            0,
        ),
        (
            "both",
            "#!/bin/sh\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n'\nprintf 'STD-01 §R1 src/a.rs:1: diagnostic\\n' >&2\nexit 1\n",
            Some(1),
            1,
        ),
    ];
    for (name, script, script_code, expected) in cases {
        let fx = Fixture::new();
        let dir = adopter_for_by_rule(&fx, false);
        replace_todo_script(&fx, &dir, script);

        // The generated checker, run as CI runs it, is the reference.
        let (code, stdout, stderr) = run_script(&fx, &dir);
        assert_eq!(code, script_code, "{name}: {stdout}{stderr}");
        assert_eq!(
            stdout.matches(FINDING).count(),
            expected,
            "{name} stdout: {stdout}"
        );

        let (code, report, error) = check_by_rule(&fx, &dir);
        assert_eq!(code, Some(0), "{name}: {error}");
        assert_eq!(
            report["rules"],
            serde_json::json!([{
                "rule": "STD-01 §R1", "findings": expected, "files": expected,
                "baseline": 0
            }]),
            "{name}: {report}"
        );
        assert_eq!(report["total"], expected, "{name}: {report}");
        if expected == 1 {
            assert_eq!(
                report["findings"][0],
                serde_json::json!({
                    "rule": "STD-01 §R1", "path": "src/a.rs", "line": 1,
                    "message": "diagnostic"
                }),
                "{name}: {report}"
            );
        } else {
            assert_eq!(report["findings"], serde_json::json!([]), "{name}");
            // Plain check keeps the stderr line in its display and exits as the script did.
            let (plain, payload, _) = check(&fx, &dir, &[]);
            assert_eq!(plain, Some(0), "{name}: {payload}");
            assert!(
                payload["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str() == Some(FINDING)),
                "{name}: plain check lost the stderr line: {payload}"
            );
        }
    }
}

/// Separate stdout and stderr capture still enforces one combined 1 MiB
/// output and display budget: combined 615035 + 615000 bytes marks the run
/// cut and trims displayed bytes to at most 1 MiB, while 500 + 500 lines and
/// either stream alone up to 1 MiB remain uncut.
#[test]
fn check_applies_shared_one_mib_cap_across_stdout_and_stderr() {
    let cases = [
        ("combined-over", true, 600, 600, 1, 1, true),
        ("combined-under", true, 500, 500, 1, 1, false),
        ("stderr-alone-under", false, 0, 900, 0, 0, false),
        ("stdout-alone-under", true, 900, 0, 1, 1, false),
        ("stderr-alone-over", false, 0, 1050, 0, 0, true),
    ];
    for (name, finding, stdout_lines, stderr_lines, exit_code, expected_findings, expect_cut) in
        cases
    {
        let fx = Fixture::new();
        let dir = adopter_for_by_rule(&fx, false);
        let script = split_stream_script(finding, stdout_lines, stderr_lines, exit_code);
        replace_todo_script(&fx, &dir, &script);

        let (code, report, error) = check_by_rule(&fx, &dir);
        assert_eq!(code, Some(0), "{name}: {error}");
        assert_eq!(
            report["output_cut"], expect_cut,
            "{name}: unexpected output_cut in {report}"
        );
        assert_eq!(report["total"], expected_findings, "{name}: {report}");

        let out = run_in_deadline(&fx, &dir, &["check", "--json"]);
        assert_eq!(out.status.code(), Some(exit_code), "{name}");
        let payload: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let lines = payload["lines"].as_array().unwrap();
        let displayed_bytes: usize = lines
            .iter()
            .map(|line| line.as_str().unwrap().len())
            .sum::<usize>()
            + lines.len().saturating_sub(1);
        assert!(
            displayed_bytes <= (1 << 20),
            "{name}: displayed bytes {displayed_bytes} exceeded 1 MiB"
        );
        let stderr_text = text(&out.stderr);
        assert_eq!(
            stderr_text.contains("printed past the output cap"),
            expect_cut,
            "{name}: stderr={stderr_text}"
        );
        if name == "stderr-alone-under" {
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line.as_str().unwrap().len() == 1024)
                    .count(),
                900,
                "{name}: stderr alone should keep all 900 lines"
            );
        }
    }
}

/// A script that cannot run alongside ~25,000 findings (> 1 MiB on stdout)
/// must still refuse with `check_cannot_run` (exit 2) in `--by-rule` and
/// `baseline`, even when stderr noise pushes the marker past the 64 KiB
/// display reserve; plain `check` keeps early stderr within the 1 MiB display.
#[test]
fn check_cannot_run_survives_stdout_cut_with_many_findings() {
    let flood_findings = concat!(
        "#!/bin/sh\n",
        "awk 'BEGIN { for (i = 1; i <= 25000; i++) printf \"STD-01 §R1 src/a.rs:%d: diagnostic finding line\\n\", i }'\n",
        "exit 1\n",
    );
    for (name, extra_stderr_lines) in [("short-stderr", 0usize), ("past-reserve-stderr", 70)] {
        let fx = Fixture::new();
        let dir = adopter_for_by_rule(&fx, true);
        replace_todo_script(&fx, &dir, flood_findings);
        if extra_stderr_lines > 0 {
            let relative = "STD-01-todo-comments/checks/silent.sh";
            let body = format!(
                "#!/bin/sh\n\
                 awk 'BEGIN {{ s = \"eeeeeeee\"; for (i = 0; i < 7; i++) s = s s; for (i = 0; i < {extra_stderr_lines}; i++) print s }}' >&2\n\
                 exit 1\n"
            );
            std::fs::write(dir.join("docs/standards").join(relative), body).unwrap();
            refresh_checksum(&fx, &dir.join("docs/standards"), relative);
        }

        let (code, _, error) = check_by_rule(&fx, &dir);
        assert_eq!(code, Some(2), "{name} --by-rule: {error}");
        assert_eq!(
            error["code"], "check_cannot_run",
            "{name} --by-rule: {error}"
        );

        let base_out = run_in_deadline(&fx, &dir, &["baseline", "--json"]);
        assert_eq!(
            base_out.status.code(),
            Some(2),
            "{name} baseline: {}",
            text(&base_out.stderr)
        );
        let base_err: serde_json::Value = text(&base_out.stderr)
            .lines()
            .rev()
            .find_map(|line| serde_json::from_str(line).ok())
            .unwrap_or_default();
        assert_eq!(
            base_err["code"], "check_cannot_run",
            "{name} baseline: {base_err}"
        );

        let plain = run_in_deadline(&fx, &dir, &["check", "--json"]);
        let payload: serde_json::Value = serde_json::from_slice(&plain.stdout).unwrap();
        let lines = payload["lines"].as_array().unwrap();
        let displayed_bytes: usize = lines
            .iter()
            .map(|line| line.as_str().unwrap().len())
            .sum::<usize>()
            + lines.len().saturating_sub(1);
        assert!(
            displayed_bytes <= (1 << 20),
            "{name} plain: displayed bytes {displayed_bytes} exceeded 1 MiB"
        );
        assert!(
            text(&plain.stderr).contains("printed past the output cap"),
            "{name} plain stderr: {}",
            text(&plain.stderr)
        );
        if extra_stderr_lines == 0 {
            assert!(
                lines.iter().any(|line| {
                    line.as_str()
                        .is_some_and(|line| line.starts_with("canon check: cannot run"))
                }),
                "{name} plain: early stderr diagnostic was dropped from display"
            );
        }
    }
}

#[test]
fn check_by_rule_counts_findings_per_rule_exits_0_and_writes_nothing() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    std::fs::write(
        dir.join("canon.baseline"),
        "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t5\tsrc/b.rs\n",
    )
    .unwrap();
    let before = tree(&dir);
    let log = std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap();

    let (code, report, _) = check_by_rule(&fx, &dir);
    let shown = run_in_deadline(&fx, &dir, &["check", "--by-rule"]);

    assert_eq!(code, Some(0), "{report}");
    assert_eq!(
        report["rules"],
        serde_json::json!([{"rule": "STD-01 §R1", "findings": 3, "files": 2, "baseline": 7}])
    );
    assert_eq!(report["total"], 3);
    assert_eq!(report["cut"], false);
    assert_eq!(
        report["findings"][0],
        serde_json::json!({
            "rule": "STD-01 §R1", "path": "src/a.rs", "line": 1,
            "message": "TODO names no tracked item"
        })
    );
    let shown_json = serde_json::to_string_pretty(&report)
        .unwrap()
        .replace(&dir.display().to_string(), "<repo>");
    goldens().assert("output/check-by-rule.json", &format!("{shown_json}\n"));
    assert_eq!(shown.status.code(), Some(0), "{}", text(&shown.stderr));
    goldens().assert("output/check-by-rule.txt", &text(&shown.stdout));
    assert_eq!(
        tree(&dir),
        before,
        "check --by-rule wrote to the working tree"
    );
    assert_eq!(
        std::fs::read_to_string(fx.root().join("audit.jsonl")).unwrap(),
        log,
        "check --by-rule left an audit line"
    );
}

/// A `canon.toml` that is a directory is refused as not a regular file before
/// anything beneath it is listed, even when a descendant cannot be read. The
/// declaration stamp covers the entry alone, so the unreadable `closed`
/// directory (mode 000) would fail the stamp with `io_failed` if it were walked.
#[test]
fn check_by_rule_refuses_a_declaration_directory_without_visiting_its_contents() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    std::fs::remove_file(dir.join("canon.toml")).unwrap();
    let closed = dir.join("canon.toml/closed");
    std::fs::create_dir_all(&closed).unwrap();
    chmod(&fx, "000", &closed);

    let (code, payload, error) = check_by_rule(&fx, &dir);
    chmod(&fx, "755", &closed);

    assert_eq!(code, Some(1), "{payload} {error}");
    assert_eq!(payload, serde_json::Value::Null, "{payload}");
    assert_eq!(error["code"], "path_not_regular", "{error}");
    assert!(error.to_string().contains("canon.toml"), "{error}");
    assert!(!error.to_string().contains("closed"), "{error}");
}

/// `canon.baseline` replaced, removed or created while `check --by-rule` runs
/// is refused, so a report never pairs a scan with another baseline's totals
/// or hides a line the script did not read. A `grep` shim pauses the script:
/// with a baseline, at the first look at its comparison, after it read the
/// file; without one, at its count of a script's finding lines.
#[test]
fn check_by_rule_refuses_a_baseline_changed_while_the_scripts_ran() {
    use support::CommandDeadline as _;

    const SEEN: &str = "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n";
    const OTHER: &str = "STD-01 §R1\t9\tsrc/a.rs\n";
    let cases = [
        ("replaced", Some(SEEN), Some(OTHER)),
        ("malformed", Some(SEEN), Some("not a baseline line\n")),
        ("removed", Some(SEEN), None),
        ("created", None, Some(OTHER)),
    ];
    for (case, before, after) in cases {
        let fx = Fixture::new();
        let dir = adopter_for_by_rule(&fx, false);
        let baseline = dir.join("canon.baseline");
        if let Some(text) = before {
            std::fs::write(&baseline, text).unwrap();
        }
        let ready = fx.elsewhere("ready");
        let release = fx.elsewhere("release");
        let mut release_guard = Release::new(&release);
        let shim = fx.elsewhere("tools/grep");
        let real = fx
            .command("which")
            .arg("grep")
            .output_with_deadline()
            .unwrap();
        assert!(real.status.success(), "which grep failed");
        let when = if before.is_some() {
            r#"[ "$2" = "^M " ]"#
        } else {
            r#"[ "$1" = -c ]"#
        };
        pausing_shim_when(
            &shim,
            text(&real.stdout).trim(),
            when,
            &ready,
            &release,
            &fx.elsewhere("paused"),
        );
        let path = shim_path(&fx, shim.parent().unwrap());
        let child = paused(&fx, &dir, &["check", "--by-rule", "--json"], path, &ready);
        match after {
            Some(text) => std::fs::write(&baseline, text).unwrap(),
            None => std::fs::remove_file(&baseline).unwrap(),
        }
        release_guard.signal();
        let out = child.finish();

        assert_eq!(out.status.code(), Some(1), "{case}: {}", text(&out.stdout));
        assert_withheld(&out, "canon.baseline");
    }
}

/// A readable `canon.baseline` made malformed or removed after `check.sh`
/// tested it at the start of its run but before its comparison reads it is
/// refused by the checker itself. The scan's refusal comes before the
/// report's stamp comparison, so the result is `check_cannot_run`, not
/// `concurrent_edit`, even though the stamp differs. A `grep` shim pauses
/// the todo script, which runs after the start test and before the
/// comparison read; the mutation happens only while it is paused.
#[test]
fn check_by_rule_refuses_a_baseline_made_unreadable_before_the_checker_reads_it() {
    use support::CommandDeadline as _;

    const SEEN: &str = "STD-01 §R1\t2\tsrc/a.rs\nSTD-01 §R1\t1\tsrc/b.rs\n";
    let cases = [
        (
            "malformed",
            Some("not a baseline line\n"),
            "canon.baseline line 1: not",
        ),
        ("removed", None, "canon.baseline could not be read"),
    ];
    for (case, after, says) in cases {
        let fx = Fixture::new();
        let dir = adopter_for_by_rule(&fx, false);
        let baseline = dir.join("canon.baseline");
        std::fs::write(&baseline, SEEN).unwrap();
        let ready = fx.elsewhere("ready");
        let release = fx.elsewhere("release");
        let mut release_guard = Release::new(&release);
        let shim = fx.elsewhere("tools/grep");
        let real = fx
            .command("which")
            .arg("grep")
            .output_with_deadline()
            .unwrap();
        assert!(real.status.success(), "which grep failed");
        pausing_shim_when(
            &shim,
            text(&real.stdout).trim(),
            r#"[ "$1" = "-rn" ]"#,
            &ready,
            &release,
            &fx.elsewhere("paused"),
        );
        let path = shim_path(&fx, shim.parent().unwrap());
        let child = paused(&fx, &dir, &["check", "--by-rule", "--json"], path, &ready);
        match after {
            Some(text) => std::fs::write(&baseline, text).unwrap(),
            None => std::fs::remove_file(&baseline).unwrap(),
        }
        release_guard.signal();
        let out = child.finish();

        assert_eq!(out.status.code(), Some(2), "{case}: {}", text(&out.stdout));
        assert!(out.stdout.is_empty(), "{case}: {}", text(&out.stdout));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "check_cannot_run", "{case}: {error}");
        assert!(error.to_string().contains(says), "{case}: {error}");
    }
}

/// A `canon.baseline` already malformed when `canon check --by-rule` starts
/// keeps the checker's own refusal, `check_cannot_run`, with no payload.
#[test]
fn check_by_rule_refuses_a_baseline_already_malformed_at_start_as_cannot_run() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    std::fs::write(dir.join("canon.baseline"), "not a baseline line\n").unwrap();

    let (code, payload, error) = check_by_rule(&fx, &dir);

    assert_eq!(code, Some(2), "{error}");
    assert_eq!(payload, serde_json::Value::Null);
    assert_eq!(error["code"], "check_cannot_run", "{error}");
    assert!(
        error.to_string().contains("canon.baseline line 1: not"),
        "{error}"
    );
}

/// A `canon.baseline` that is a directory the process cannot read is refused
/// by the script as not a regular file, before any scan finds anything: the
/// report's stamp looks at the baseline entry alone, so the directory's
/// unreadable contents do not fail it first as an I/O error.
#[test]
fn check_by_rule_refuses_an_unreadable_baseline_directory_as_a_check_that_cannot_run() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    let baseline = dir.join("canon.baseline");
    std::fs::create_dir(&baseline).unwrap();
    chmod(&fx, "000", &baseline);
    let (code, payload, error) = check_by_rule(&fx, &dir);
    chmod(&fx, "755", &baseline);

    assert_eq!(code, Some(2), "{error}");
    assert_eq!(payload, serde_json::Value::Null);
    assert_eq!(error["code"], "check_cannot_run", "{error}");
    assert!(
        error
            .to_string()
            .contains("canon.baseline is not a regular file"),
        "{error}"
    );
}

#[test]
fn check_by_rule_lists_a_rule_with_a_script_and_no_finding_as_zero() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    std::fs::write(dir.join("src/a.rs"), "// TODO(<id>): one\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// done\n").unwrap();

    let (code, report, _) = check_by_rule(&fx, &dir);

    assert_eq!(code, Some(0), "{report}");
    assert_eq!(
        report["rules"],
        serde_json::json!([{"rule": "STD-01 §R1", "findings": 0, "files": 0, "baseline": 0}])
    );
    assert_eq!(report["findings"], serde_json::json!([]));
}

/// A completed generation switch between two runs is reported from the new
/// generation alone: the clean scripted R1 is replaced by a clean scripted
/// R2, and the second report lists R2 at zero and omits R1.
#[test]
fn check_by_rule_lists_the_new_scripted_rule_after_a_generation_switch() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    std::fs::write(dir.join("src/a.rs"), "// TODO(<id>): one\n").unwrap();
    std::fs::write(dir.join("src/b.rs"), "// done\n").unwrap();

    let (code, report, _) = check_by_rule(&fx, &dir);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(
        report["rules"],
        serde_json::json!([{"rule": "STD-01 §R1", "findings": 0, "files": 0, "baseline": 0}])
    );

    let canon = fx.elsewhere("canon");
    let rules = canon.join("standards/STD-01-todo-comments/rules.toml");
    let source = std::fs::read_to_string(&rules).unwrap();
    let mut sections: Vec<String> = Vec::new();
    for section in source.split("\n\n") {
        if section.starts_with("[R1]") {
            sections.push(
                section
                    .replace(
                        "check = \"portable\"\nscript = \"checks/todo-item.sh\"",
                        "check = \"review\"",
                    )
                    .to_owned(),
            );
        } else if section.starts_with("[R2]") {
            sections.push(
                section
                    .replace(
                        "check = \"review\"",
                        "check = \"portable\"\nscript = \"checks/todo-item.sh\"",
                    )
                    .to_owned(),
            );
        } else {
            sections.push(section.to_owned());
        }
    }
    std::fs::write(&rules, sections.join("\n\n")).unwrap();
    fx.git(&canon, &["commit", "-q", "-am", "script R2 instead of R1"]);
    let synced = run_in_deadline(&fx, &dir, &["sync", "--canon", canon.to_str().unwrap()]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));

    let (code, report, _) = check_by_rule(&fx, &dir);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(
        report["rules"],
        serde_json::json!([{"rule": "STD-01 §R2", "findings": 0, "files": 0, "baseline": 0}])
    );
    assert_eq!(report["total"], 0);
}

#[test]
fn check_by_rule_cuts_findings_list_at_the_bound_not_counts() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    std::fs::write(dir.join("src/a.rs"), "// TODO x\n".repeat(201)).unwrap();

    let out = run_in_deadline(&fx, &dir, &["check", "--by-rule", "--json"]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(report["total"], 202);
    assert_eq!(report["limit"], 200);
    assert_eq!(report["cut"], true);
    assert_eq!(report["findings"].as_array().unwrap().len(), 200);
    assert_eq!(report["rules"][0]["findings"], 202);
    assert!(
        text(&out.stderr).contains("200 of 202 finding(s) listed"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn check_by_rule_reports_unrunnable_or_tampered_copy_as_typed_error() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    let locked = dir.join("src/locked");
    std::fs::create_dir_all(&locked).unwrap();
    chmod(&fx, "000", &locked);
    let out = run_in_deadline(&fx, &dir, &["check", "--by-rule", "--json"]);
    let broken_error = text(&out.stderr);
    chmod(&fx, "755", &locked);
    std::fs::remove_dir(&locked).unwrap();
    let rules = dir.join("docs/standards/STD-01-todo-comments/STD-01.md");
    let rules_text = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, format!("{rules_text}\nEdited.\n")).unwrap();
    let (tampered, payload, tampered_error) = check_by_rule(&fx, &dir);

    assert_eq!(out.status.code(), Some(2), "{broken_error}");
    assert!(out.stdout.is_empty(), "{}", text(&out.stdout));
    assert!(broken_error.contains("check_cannot_run"), "{broken_error}");
    assert_eq!(tampered, Some(1), "{tampered_error}");
    assert_eq!(payload, serde_json::Value::Null);
    assert_eq!(tampered_error["code"], "check_failed");
}

/// A stray vendored file whose name holds a backslash or a control character
/// is refused for what plain `check` reports: nobody listed it.
#[test]
fn check_by_rule_reports_a_stray_name_that_is_not_plain_as_plain_check_does() {
    for name in ["back\\slash.md", "tab\tname.md"] {
        let fx = Fixture::new();
        let dir = adopter_for_by_rule(&fx, false);
        std::fs::write(dir.join("docs/standards").join(name), "stray\n").unwrap();

        let (plain, report, _) = check(&fx, &dir, &[]);
        let (code, payload, error) = check_by_rule(&fx, &dir);

        assert_eq!(plain, Some(1), "{report}");
        assert!(
            report.to_string().contains("is not listed in SHA256SUMS"),
            "{report}"
        );
        assert_eq!(code, Some(1), "{payload} {error}");
        assert_eq!(error["code"], "check_failed", "{error}");
        let message = error["error"].as_str().unwrap();
        assert!(message.contains("is not listed in SHA256SUMS"), "{message}");
    }
}

/// A file where the vendored directory belongs is named as what it is not.
#[test]
fn check_names_a_vendored_path_that_is_a_file_as_no_directory() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    let vendored = dir.join("docs/standards");
    std::fs::remove_dir_all(&vendored).unwrap();
    std::fs::write(&vendored, "a file\n").unwrap();

    for args in [&["check", "--json"][..], &["check", "--by-rule", "--json"]] {
        let out = run_in_deadline(&fx, &dir, args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "path_not_directory", "{args:?}: {error}");
        assert_eq!(
            error["error"], "docs/standards: not a directory",
            "{args:?}"
        );
    }
}

/// How each mode reports one ending of `check.sh`. Ordinary `check` and its
/// MCP tool keep the payload, and `check` names how an abnormal ending came
/// about without the script's own words; `--by-rule`, its MCP tool and
/// `baseline` give no payload, add the first line that is not blank, and
/// read a cannot-run marker before the exit.
#[test]
fn each_mode_keeps_its_own_detail_for_a_script_that_failed() {
    const PATH: &str = "docs/standards/check.sh";
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);
    let at = dir.to_str().unwrap();
    let said = "printf '\\n  \\nfirst words\\nsecond\\n'";
    let failed = "printf 'note\\ncanon check: FAIL: tampered\\n'";
    let marked = "printf 'STD-01 §R1 src/a.rs:1: odd\\ncanon check: cannot run: no tool\\n'";
    let cannot = |why: &str| {
        (
            2,
            "check_cannot_run",
            format!("{PATH} could not run ({why})"),
        )
    };
    let refused = |what: &str| (1, "check_failed", format!("{PATH} failed{what}"));
    let table = [
        (
            format!("{said}\nkill -9 $$"),
            serde_json::Value::Null,
            cannot("ended by a signal"),
            cannot("ended by a signal: first words"),
        ),
        (
            format!("{said}\nexit 3"),
            3.into(),
            cannot("exit 3"),
            cannot("exit 3: first words"),
        ),
        (
            "exit 3".to_owned(),
            3.into(),
            cannot("exit 3"),
            cannot("exit 3"),
        ),
        (
            format!("{said}\nexit 1"),
            1.into(),
            refused(": first words"),
            cannot("exit 1: first words"),
        ),
        ("exit 1".to_owned(), 1.into(), refused(""), cannot("exit 1")),
        (
            format!("{failed}\nexit 1"),
            1.into(),
            refused(": tampered"),
            refused(" before any script ran: tampered"),
        ),
        (
            format!("{marked}\nexit 1"),
            1.into(),
            refused(": STD-01 §R1 src/a.rs:1: odd"),
            cannot("no tool"),
        ),
    ];
    let mut session = support::mcp::Session::like_the_binary(&fx, None);
    for (script, exit, ordinary, counted) in table {
        std::fs::write(dir.join(PATH), format!("{script}\n")).unwrap();
        let printed = assert_fails(&fx, &["check", "--dir", at], &ordinary);
        let payload: serde_json::Value = serde_json::from_str(&printed).unwrap();
        assert_eq!(payload["exit"], exit, "{script}: {payload}");
        for args in [
            &["check", "--by-rule", "--dir", at][..],
            &["baseline", "--dir", at],
        ] {
            assert_eq!(assert_fails(&fx, args, &counted), "", "{script} {args:?}");
        }

        let called = session.call("check", &serde_json::json!({"dir": at}));
        assert_eq!(called["isError"], false, "{script}: {called}");
        assert_eq!(called["structuredContent"], payload, "{script}");
        let called = session.call("check", &serde_json::json!({"dir": at, "by_rule": true}));
        assert_eq!(called["isError"], true, "{script}: {called}");
        let error = &called["structuredContent"];
        assert_eq!(error["code"], counted.1, "{script}: {error}");
        assert!(error.to_string().contains(&counted.2), "{script}: {error}");
    }
    session.close();
}

/// Assert that `args` exits, names its code and ends its message as
/// `expected` says, as text and as JSON, and return its `--json` stdout.
fn assert_fails(fx: &Fixture, args: &[&str], expected: &(i32, &str, String)) -> String {
    let (code, name, message) = expected;
    let shown = run_in_deadline(fx, fx.home().as_path(), args);
    let stderr = text(&shown.stderr);
    assert_eq!(shown.status.code(), Some(*code), "{args:?}: {stderr}");
    assert!(
        stderr
            .lines()
            .any(|line| line.starts_with("error: ") && line.ends_with(message)),
        "{args:?}: {message}\n{stderr}"
    );
    let out = run_in_deadline(fx, fx.home().as_path(), &[args, &["--json"]].concat());
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(*code), "{args:?}: {stderr}");
    let error: serde_json::Value = stderr
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    assert_eq!(error["code"], *name, "{args:?}: {stderr}");
    assert!(
        error["error"]
            .as_str()
            .unwrap_or_default()
            .ends_with(message),
        "{args:?}: {message}\n{stderr}"
    );
    text(&out.stdout)
}

#[test]
fn check_by_rule_does_not_hide_silent_script_failure_behind_findings() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, true);
    std::fs::write(dir.join("src/a.rs"), "// TODO one\n").unwrap();

    let (code, payload, error) = check_by_rule(&fx, &dir);

    assert_eq!(code, Some(2), "{error}");
    assert_eq!(payload, serde_json::Value::Null);
    assert_eq!(error["code"], "check_cannot_run");
    assert!(
        error
            .to_string()
            .contains("checks/silent.sh (exit 1 without a finding line)"),
        "{error}"
    );
}

#[test]
fn check_by_rule_refuses_unsynced_adopter_before_running() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("bare");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n",
    )
    .unwrap();

    let (code, _, error) = check_by_rule(&fx, &dir);

    assert_eq!(code, Some(1), "{error}");
    assert_eq!(error["code"], "not_synced");
}

#[test]
fn check_by_rule_standard_narrows_the_rows_and_names_only_adopted_ids() {
    let fx = Fixture::new();
    let dir = adopter_for_by_rule(&fx, false);

    let (code, narrowed, _) = check_by_rule_with(&fx, &dir, &["--standard", "std-1"]);
    let (not_adopted, _, adopted_error) = check_by_rule_with(&fx, &dir, &["--standard", "STD-02"]);
    let (malformed, _, malformed_error) = check_by_rule_with(&fx, &dir, &["--standard", "one"]);

    assert_eq!(code, Some(0), "{narrowed}");
    assert_eq!(narrowed["rules"][0]["findings"], 3);
    assert_eq!(not_adopted, Some(1), "{adopted_error}");
    assert_eq!(adopted_error["code"], "standard_not_adopted");
    assert_eq!(malformed, Some(2), "{malformed_error}");
    assert_eq!(malformed_error["code"], "standard_id_invalid");
}

#[test]
fn check_by_rule_rejects_conflicting_flags() {
    let fx = Fixture::new();
    let dir = fx.elsewhere("bare");
    std::fs::create_dir_all(&dir).unwrap();
    for flag in ["--to", "--canon", "--base"] {
        let out = run_in_deadline(&fx, &dir, &["check", "--by-rule", flag, "x", "--json"]);
        assert_eq!(out.status.code(), Some(2), "{flag}: {}", text(&out.stderr));
        assert!(out.stdout.is_empty(), "{flag}: {}", text(&out.stdout));
    }
    let out = run_in_deadline(&fx, &dir, &["check", "--standard", "STD-01", "--json"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "--standard: {}",
        text(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "--standard: {}", text(&out.stdout));
}

/// A format 2 canon (copied from `canon-two`, committed) and a synced
/// adopter writing `record` as its `canon.toml`, after running `prepare`
/// on the adopter directory before `canon sync`.
fn synced_format_two_adopter(
    fx: &Fixture,
    record: &str,
    prepare: impl FnOnce(&Path),
) -> (PathBuf, PathBuf) {
    let canon = fx.elsewhere("canon-two");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
        &canon,
    );
    fx.git(&canon, &["init", "-q"]);
    commit(fx, &canon, "canon v2");
    fx.serve("https://example.invalid/canon", &canon);

    let dir = fx.elsewhere("adopter-two");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("canon.toml"), record).unwrap();
    prepare(&dir);
    let at = canon.display().to_string();
    let out = run_in_deadline(fx, &dir, &["sync", "--canon", &at]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    (canon, dir)
}

/// A walk of the repository takes as long as the repository is large, so it
/// must not exclude a writer (STD-03 R1).
#[test]
#[cfg(target_os = "linux")]
fn check_walks_the_repository_without_holding_its_lock() {
    use support::CommandDeadline as _;

    let fx = Fixture::new();
    let record = "[adopt]\nformat = 2\ncanon = \"https://example.invalid/canon\"\n\
                  standards = [\"STD-02\"]\nprofile = []\n";
    let (_, dir) = synced_format_two_adopter(&fx, record, |dir| {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.py"), "# TODO one\n").unwrap();
    });
    let probe = support::walk::WalkProbe::new(&fx, &dir);
    for (args, code) in [
        (&["check", "--by-rule", "--json"][..], 0),
        (&["check", "--json"], 1),
    ] {
        let mut cmd = fx.cmd(args);
        let out = probe
            .attach(cmd.current_dir(&dir))
            .output_with_deadline()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert!(
            text(&out.stdout).contains("STD-02 §R1"),
            "{args:?}: {}",
            text(&out.stdout)
        );
        probe.assert_lock_was_free();
    }
}

#[test]
fn check_warns_on_missing_decision_file_and_keeps_exit_status() {
    let fx = Fixture::new();
    let record = "\
[adopt]
format = 2
canon = \"https://example.invalid/canon\"
standards = [\"STD-02\"]
profile = [\"rust\"]

[[adopt.deviation]]
rule = \"STD-02@1 §R1\"
decision = \"docs/decisions/missing.md\"
kind = \"waiver\"
";
    let (canon, dir) = synced_format_two_adopter(&fx, record, |_| {});
    let at = canon.display().to_string();

    let plain = run_in_deadline(&fx, &dir, &["check", "--canon", &at]);
    assert_eq!(plain.status.code(), Some(0), "{}", text(&plain.stderr));
    assert!(
        text(&plain.stderr).contains("warning: deviation_decision_missing:"),
        "{}",
        text(&plain.stderr)
    );
    assert!(
        text(&plain.stderr).contains("docs/decisions/missing.md does not exist"),
        "{}",
        text(&plain.stderr)
    );

    let json_out = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    assert_eq!(
        json_out.status.code(),
        Some(0),
        "{}",
        text(&json_out.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let declaration = payload["declaration"].as_array().unwrap();
    assert_eq!(declaration.len(), 1, "{payload}");
    assert_eq!(declaration[0]["severity"], "error");
    assert_eq!(declaration[0]["code"], "deviation_decision_missing");
    assert!(
        declaration[0]["message"]
            .as_str()
            .unwrap()
            .contains("docs/decisions/missing.md does not exist"),
        "{payload}"
    );

    // A sound record prints no extra warning and gives an empty declaration array.
    std::fs::create_dir_all(dir.join("docs/decisions")).unwrap();
    std::fs::write(dir.join("docs/decisions/missing.md"), "# Decision\n").unwrap();
    let sound_plain = run_in_deadline(&fx, &dir, &["check", "--canon", &at]);
    assert_eq!(
        sound_plain.status.code(),
        Some(0),
        "{}",
        text(&sound_plain.stderr)
    );
    assert_eq!(text(&sound_plain.stderr), "");
    let sound_json = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    assert_eq!(sound_json.status.code(), Some(0));
    let sound_payload: serde_json::Value = serde_json::from_slice(&sound_json.stdout).unwrap();
    assert_eq!(sound_payload["declaration"], serde_json::json!([]));

    // Removing the decision file while tampering with a vendored file keeps exit 1
    // and still reports the declaration problem.
    std::fs::remove_file(dir.join("docs/decisions/missing.md")).unwrap();
    let vendored = dir.join("docs/standards/STD-02-todo-comments/STD-02.md");
    let before = std::fs::read_to_string(&vendored).unwrap();
    std::fs::write(&vendored, format!("{before}\nTampered.\n")).unwrap();
    let failing = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    assert_eq!(failing.status.code(), Some(1), "{}", text(&failing.stderr));
    let failing_payload: serde_json::Value = serde_json::from_slice(&failing.stdout).unwrap();
    assert_eq!(
        failing_payload["declaration"][0]["code"],
        "deviation_decision_missing"
    );
}

#[test]
fn check_and_lint_report_the_same_declaration_problems_for_an_adopter() {
    let fx = Fixture::new();
    let record = "\
[adopt]
format = 2
canon = \"https://example.invalid/canon\"
standards = [\"STD-02\"]
profile = [\"cli\"]

[adopt.binds]
\"STD-99\" = [\"src/**\"]

[[adopt.deviation]]
rule = \"STD-02@1 §R1\"
decision = \"docs/decisions.md#missing-anchor\"
kind = \"waiver\"
";
    let (canon, dir) = synced_format_two_adopter(&fx, record, |adopter| {
        std::fs::create_dir_all(adopter.join("src")).unwrap();
        std::fs::write(adopter.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::create_dir_all(adopter.join("docs")).unwrap();
        std::fs::write(
            adopter.join("docs/decisions.md"),
            "# Decisions\n\n## Other\n",
        )
        .unwrap();
        std::fs::write(
            adopter.join("canon.baseline"),
            "STD-02 §R2\t1\tsrc/main.rs\n",
        )
        .unwrap();
    });
    let at = canon.display().to_string();

    let lint_out = run_in_deadline(&fx, &dir, &["lint", "--json"]);
    assert_eq!(
        lint_out.status.code(),
        Some(1),
        "{}",
        text(&lint_out.stderr)
    );
    let lint_json: serde_json::Value = serde_json::from_slice(&lint_out.stdout).unwrap();
    let expected: Vec<serde_json::Value> = lint_json["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            serde_json::json!({
                "severity": problem["severity"],
                "code": problem["code"],
                "message": problem["message"],
            })
        })
        .collect();
    assert!(expected.len() >= 4, "{expected:?}");

    let check_out = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    assert_eq!(
        check_out.status.code(),
        Some(0),
        "{}",
        text(&check_out.stderr)
    );
    let check_json: serde_json::Value = serde_json::from_slice(&check_out.stdout).unwrap();
    let actual = check_json["declaration"].as_array().unwrap();
    assert_eq!(actual, &expected);

    let stderr = text(&check_out.stderr);
    for problem in &expected {
        let line = format!(
            "warning: {}: {}",
            problem["code"].as_str().unwrap(),
            problem["message"].as_str().unwrap()
        );
        assert!(stderr.contains(&line), "missing {line:?} in:\n{stderr}");
    }

    // `--by-rule` omits `declaration`.
    let by_rule = run_in_deadline(&fx, &dir, &["check", "--by-rule", "--json"]);
    assert_eq!(by_rule.status.code(), Some(0), "{}", text(&by_rule.stderr));
    let by_rule_json: serde_json::Value = serde_json::from_slice(&by_rule.stdout).unwrap();
    assert!(by_rule_json.get("declaration").is_none(), "{by_rule_json}");
}

#[test]
fn check_reports_format_one_declaration_warnings_as_lint_does() {
    let fx = Fixture::new();
    let (canon, _) = canon(&fx);
    let dir = fx.elsewhere("adopter-one");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("canon.toml"),
        "\
[adopt]
canon = \"https://example.invalid/canon\"
standards = [\"STD-01\"]

[adopt.binds]
\"STD-99\" = [\"src/**\"]

[[adopt.deviation]]
rule = \"STD-01@1 §R1\"
decision = \"docs/missing.md\"
",
    )
    .unwrap();
    let at = canon.display().to_string();
    let synced = run_in_deadline(&fx, &dir, &["sync", "--canon", &at]);
    assert_eq!(synced.status.code(), Some(0), "{}", text(&synced.stderr));

    let lint_out = run_in_deadline(&fx, &dir, &["lint", "--json"]);
    assert_eq!(
        lint_out.status.code(),
        Some(0),
        "{}",
        text(&lint_out.stderr)
    );
    let lint_json: serde_json::Value = serde_json::from_slice(&lint_out.stdout).unwrap();
    let expected: Vec<serde_json::Value> = lint_json["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            serde_json::json!({
                "severity": problem["severity"],
                "code": problem["code"],
                "message": problem["message"],
            })
        })
        .collect();
    assert_eq!(expected.len(), 1, "{expected:?}");
    assert_eq!(expected[0]["severity"], "warning");
    assert_eq!(expected[0]["code"], "not_adopted");

    let check_out = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    assert_eq!(
        check_out.status.code(),
        Some(0),
        "{}",
        text(&check_out.stderr)
    );
    let check_json: serde_json::Value = serde_json::from_slice(&check_out.stdout).unwrap();
    assert_eq!(check_json["declaration"].as_array().unwrap(), &expected);
    assert!(
        text(&check_out.stderr).contains("warning: not_adopted:"),
        "{}",
        text(&check_out.stderr)
    );
}

/// The one `declaration` entry of a `check --json` payload.
fn sole_declaration(payload: &serde_json::Value) -> serde_json::Value {
    let declaration = payload["declaration"].as_array().unwrap();
    assert_eq!(declaration.len(), 1, "{payload}");
    declaration[0].clone()
}

/// `canon lint --json` in `dir`: its exit code and the error object on stderr.
fn lint_error(fx: &Fixture, dir: &Path) -> (Option<i32>, serde_json::Value) {
    let out = run_in_deadline(fx, dir, &["lint", "--json"]);
    let error = serde_json::from_slice(&out.stderr).unwrap_or_default();
    (out.status.code(), error)
}

/// A decision file the record names and the process cannot read is one `error`
/// declaration entry and one warning. `check` keeps the report, the pin
/// distances and the exit status `check.sh` gave: 0 while the vendored copy
/// passes, 1 once it is tampered with. `canon lint` still fails on the file.
#[test]
fn an_unreadable_decision_is_one_declaration_error_and_keeps_the_exit_status() {
    let fx = Fixture::new();
    let (canon, dir) = synced_format_two_adopter(&fx, DECISION_RECORD, |_| {});
    let at = canon.display().to_string();
    let decision = dir.join("docs/decisions/unreadable.md");
    std::fs::create_dir_all(decision.parent().unwrap()).unwrap();
    std::fs::write(&decision, "# Decision\n").unwrap();
    chmod(&fx, "000", &decision);

    let passing = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    let plain = run_in_deadline(&fx, &dir, &["check", "--canon", &at]);
    let vendored = dir.join("docs/standards/STD-02-todo-comments/STD-02.md");
    let before = std::fs::read_to_string(&vendored).unwrap();
    std::fs::write(&vendored, format!("{before}\nTampered.\n")).unwrap();
    let failing = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    let lint = lint_error(&fx, &dir);
    chmod(&fx, "644", &decision);

    assert_eq!(passing.status.code(), Some(0), "{}", text(&passing.stderr));
    let passing_payload: serde_json::Value = serde_json::from_slice(&passing.stdout).unwrap();
    assert_eq!(passing_payload["exit"], 0, "{passing_payload}");
    assert!(
        passing_payload["lines"]
            .to_string()
            .contains("canon check: OK"),
        "{passing_payload}"
    );
    assert_eq!(
        passing_payload["standards"][0]["distance"], "current",
        "{passing_payload}"
    );
    let entry = sole_declaration(&passing_payload);
    assert_eq!(entry["severity"], "error", "{passing_payload}");
    assert_eq!(entry["code"], "io_failed", "{passing_payload}");
    assert!(
        entry["message"]
            .as_str()
            .unwrap()
            .starts_with("docs/decisions/unreadable.md: "),
        "{passing_payload}"
    );

    assert_eq!(plain.status.code(), Some(0), "{}", text(&plain.stderr));
    let stderr = text(&plain.stderr);
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("warning: "))
        .collect();
    assert_eq!(warnings.len(), 1, "{stderr}");
    assert!(
        warnings[0].starts_with("warning: io_failed: docs/decisions/unreadable.md: "),
        "{stderr}"
    );

    assert_eq!(failing.status.code(), Some(1), "{}", text(&failing.stderr));
    let failing_payload: serde_json::Value = serde_json::from_slice(&failing.stdout).unwrap();
    assert_eq!(failing_payload["exit"], 1, "{failing_payload}");
    assert_eq!(
        sole_declaration(&failing_payload)["code"],
        "io_failed",
        "{failing_payload}"
    );

    assert_eq!(lint.0, Some(1), "{}", lint.1);
    assert_eq!(lint.1["code"], "io_failed", "{}", lint.1);
}

/// A decision file over the read cap is one `file_too_large` declaration entry, and
/// the exit status is again `check.sh`'s.
#[test]
fn an_oversized_decision_is_one_declaration_error_and_keeps_the_report() {
    let fx = Fixture::new();
    let (canon, dir) = synced_format_two_adopter(&fx, DECISION_RECORD, |_| {});
    let at = canon.display().to_string();
    let decision = dir.join("docs/decisions/unreadable.md");
    std::fs::create_dir_all(decision.parent().unwrap()).unwrap();
    std::fs::write(&decision, vec![b'x'; 4 * 1024 * 1024 + 1]).unwrap();

    let json = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    let lint = lint_error(&fx, &dir);

    assert_eq!(json.status.code(), Some(0), "{}", text(&json.stderr));
    let payload: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(payload["exit"], 0, "{payload}");
    assert_eq!(
        sole_declaration(&payload)["code"],
        "file_too_large",
        "{payload}"
    );
    assert_eq!(lint.0, Some(1), "{}", lint.1);
    assert_eq!(lint.1["code"], "file_too_large", "{}", lint.1);
}

/// An oversized `canon.lock` records no `[renumbering].until` in the
/// post-script declaration check, so it never replaces other declaration
/// problems with a `file_too_large` error entry.
#[test]
fn an_oversized_lock_preserves_declaration_problems_alongside_a_baseline() {
    let fx = Fixture::new();
    let record = "\
[adopt]
format = 2
canon = \"https://example.invalid/canon\"
standards = [\"STD-02\"]
profile = [\"cli\"]

[adopt.binds]
\"STD-99\" = [\"src/**\"]

[[adopt.deviation]]
rule = \"STD-02@1 §R1\"
decision = \"docs/decisions.md#missing-anchor\"
kind = \"waiver\"
";
    let (canon, dir) = synced_format_two_adopter(&fx, record, |adopter| {
        std::fs::create_dir_all(adopter.join("src")).unwrap();
        std::fs::write(adopter.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::create_dir_all(adopter.join("docs")).unwrap();
        std::fs::write(
            adopter.join("docs/decisions.md"),
            "# Decisions\n\n## Other\n",
        )
        .unwrap();
        std::fs::write(
            adopter.join("canon.baseline"),
            "STD-02 §R2\t1\tsrc/main.rs\n",
        )
        .unwrap();
    });
    std::fs::write(
        dir.join("docs/standards/canon.lock"),
        vec![b'x'; 4 * 1024 * 1024 + 1],
    )
    .unwrap();
    let at = canon.display().to_string();

    let lint_out = run_in_deadline(&fx, &dir, &["lint", "--json"]);
    assert_eq!(
        lint_out.status.code(),
        Some(1),
        "{}",
        text(&lint_out.stderr)
    );
    let lint_json: serde_json::Value =
        serde_json::from_slice(&lint_out.stdout).unwrap_or_else(|err| {
            panic!(
                "lint failed to emit JSON ({err}): {}",
                text(&lint_out.stderr)
            )
        });
    let expected: Vec<serde_json::Value> = lint_json["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            serde_json::json!({
                "severity": problem["severity"],
                "code": problem["code"],
                "message": problem["message"],
            })
        })
        .collect();
    assert!(
        expected
            .iter()
            .any(|problem| problem["code"] == "deviation_decision_missing"),
        "{expected:?}"
    );
    assert!(
        expected
            .iter()
            .any(|problem| problem["code"] == "baseline_no_deviation"),
        "{expected:?}"
    );

    let check_out = run_in_deadline(&fx, &dir, &["check", "--canon", &at, "--json"]);
    assert_eq!(
        check_out.status.code(),
        Some(1),
        "{}",
        text(&check_out.stderr)
    );
    let check_json: serde_json::Value = serde_json::from_slice(&check_out.stdout).unwrap();
    assert_eq!(check_json["standards"], serde_json::json!([]));
    let declaration = check_json["declaration"].as_array().unwrap();
    assert_eq!(declaration, &expected);
    assert!(
        declaration
            .iter()
            .all(|problem| problem["code"] != "file_too_large"),
        "{declaration:?}"
    );
    let stderr = text(&check_out.stderr);
    assert!(
        stderr.contains("pins are not measured") && stderr.contains("canon.lock"),
        "{stderr}"
    );
    assert!(stderr.contains("check_failed"), "{stderr}");
}
