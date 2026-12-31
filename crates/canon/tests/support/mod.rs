//! Shared fixture for the integration tests: the kit's private temp root
//! (`cw_testkit::TempRoot`) and the template's own parts on top of it, the
//! binary's name, the records the goldens are seeded with, and store files
//! written by hand.
//!
//! Every child runs through `TempRoot::command`, which clears the environment
//! to four defaults: `HOME`, `PATH`, `CANON_ROOT` and
//! `GIT_CEILING_DIRECTORIES`. The fixture's folders back `HOME`, `CANON_ROOT`
//! and `GIT_CEILING_DIRECTORIES`; `PATH` is the fixture's `bin` folder, then
//! `/usr/bin` and `/bin` on Unix. Named additions go on top of those defaults,
//! such as the Git identity and `GIT_CONFIG_NOSYSTEM` that `Fixture::git`
//! sets. Clearing the environment keeps a child from inheriting the
//! developer's `CANON_*`, `NO_COLOR` or `TERM` (STD-03 R20).
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]
// Each integration-test binary compiles this module and uses a different
// subset of it.
#![allow(
    dead_code,
    reason = "each integration target uses a different subset of the fixture"
)]

pub(crate) mod mcp;
#[cfg(unix)]
pub(crate) mod pause;
pub(crate) mod script;
#[cfg(target_os = "linux")]
pub(crate) mod walk;

use cw_testkit::TempRoot;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Maximum time a test waits for a child or its pipe readers.
const CHILD_TIMEOUT: Duration = Duration::from_secs(120);

/// The binary under test, exactly as cargo built it (STD-01 R24).
pub const BIN: &str = env!("CARGO_BIN_EXE_canon");

/// The fixture canon the lint tests and the documented examples read.
pub const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// The binary's environment prefix: the kit points `CANON_ROOT` at the
/// fixture's data root.
pub const PREFIX: &str = "CANON";

/// The kit's temporary home and data root, deleted on drop.
pub struct Fixture {
    temp: TempRoot,
}

impl Fixture {
    pub fn new() -> Self {
        Self {
            temp: TempRoot::new(PREFIX).expect("create temp root"),
        }
    }

    /// The data directory the binary is pointed at (not created).
    pub fn root(&self) -> PathBuf {
        self.temp.app_root()
    }

    pub fn home(&self) -> PathBuf {
        self.temp.home()
    }

    /// The fixture's own directory, under which every path it hands out
    /// lies.
    pub fn base(&self) -> &Path {
        self.temp.path()
    }

    /// A path inside the fixture but outside both the home and the data
    /// root. Its folder exists, so a test can write the file directly.
    /// Each folder it creates is closed to group and other writes whatever
    /// the umask, since the binary refuses a data root under such a folder.
    pub fn elsewhere(&self, name: &str) -> PathBuf {
        let path = self.temp.elsewhere(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create the elsewhere folder");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let top = self.temp.elsewhere("");
                let mut dir = Some(parent);
                while let Some(at) = dir.filter(|at| at.starts_with(&top)) {
                    let mode = std::fs::metadata(at)
                        .expect("read the elsewhere folder")
                        .permissions()
                        .mode();
                    std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode & !0o022))
                        .expect("close the elsewhere folder");
                    dir = at.parent();
                }
            }
        }
        path
    }

    /// `program` run in the fixture with the kit's isolated environment.
    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        self.temp.command(program)
    }

    /// The binary with `args`, in the kit's isolated environment.
    pub fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = self.command(BIN);
        cmd.args(args);
        cmd
    }

    #[cfg(unix)]
    /// A fake `scribe` in `<elsewhere>/bin`, answering `entry list` with
    /// `bin/list.json` and logging each call to `bin/calls`, and the PATH
    /// that finds it first: hand it to [`Fixture::cmd`]'s command with
    /// `.env("PATH", ..)`.
    pub fn fake_scribe(&self, list: &serde_json::Value) -> std::ffi::OsString {
        let bin = self.elsewhere("bin/scribe");
        let dir = bin.parent().expect("bin has a parent").to_path_buf();
        write_executable(
            &bin,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {calls:?}\ncase \"$1 $2\" in\n  \"entry list\") cat {list:?} ;;\n  \"entry pickup\") echo '{{}}' ;;\n  *) exit 2 ;;\nesac\n",
                calls = dir.join("calls").display().to_string(),
                list = dir.join("list.json").display().to_string(),
            ),
        );
        std::fs::write(dir.join("list.json"), list.to_string()).expect("write its list");
        let inherited = self
            .command("true")
            .get_envs()
            .find(|(name, _)| *name == "PATH")
            .and_then(|(_, value)| value.map(ToOwned::to_owned))
            .unwrap_or_default();
        let mut path = dir.into_os_string();
        path.push(":");
        path.push(inherited);
        path
    }

    /// Run to completion and capture everything.
    pub fn run(&self, args: &[&str]) -> Output {
        self.cmd(args).output_with_deadline().expect("run binary")
    }

    /// A copy of `tests/fixture/canon/` at `name` outside the home and the
    /// data root: one standard that lints clean.
    pub fn canon(&self, name: &str) -> PathBuf {
        let dir = self.temp.elsewhere(name);
        copy_dir(Path::new(CANON), &dir);
        dir
    }

    /// Run git in `dir` through the isolated environment, with a fixed
    /// author, and require exit 0.
    pub fn git(&self, dir: &Path, args: &[&str]) {
        let out = self
            .command("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output_with_deadline()
            .expect("run git");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    /// Point `url` at the local repository `dir` in the fixture home's git
    /// configuration (`url.<dir>.insteadOf`), so a sync that confirms its
    /// commit is on the declared source reads `dir` there, without a
    /// network.
    pub fn serve(&self, url: &str, dir: &Path) {
        let config = self.home().join(".gitconfig");
        let mut text = std::fs::read_to_string(&config).unwrap_or_default();
        text.push_str(&format!(
            "[url \"{}\"]\n\tinsteadOf = {url}\n",
            dir.display()
        ));
        std::fs::write(&config, text).expect("write the fixture's git configuration");
    }

    /// Run and require exit 0.
    pub fn ok(&self, args: &[&str]) -> Output {
        let out = self.run(args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }
}

/// A command whose output is collected with a deadline.
pub trait CommandDeadline {
    /// Run with a null stdin and piped stdout and stderr, waiting for exit and
    /// both pipes under [`CHILD_TIMEOUT`].
    fn output_with_deadline(&mut self) -> std::io::Result<Output>;

    /// Run with the contents of `path` as stdin and piped stdout and stderr,
    /// waiting for exit and both pipes under [`CHILD_TIMEOUT`].
    fn output_with_stdin(&mut self, path: &Path) -> std::io::Result<Output>;

    /// Spawn with a null stdin and a piped stdout, owned by a guard that kills
    /// and reaps the child on every exit path.
    fn spawn_guarded(&mut self) -> std::io::Result<ChildGuard>;
}

impl CommandDeadline for Command {
    fn output_with_deadline(&mut self) -> std::io::Result<Output> {
        let child = self
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        Ok(ChildGuard::new(child).finish())
    }

    fn output_with_stdin(&mut self, path: &Path) -> std::io::Result<Output> {
        let file = std::fs::File::open(path)?;
        let child = self
            .stdin(Stdio::from(file))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        Ok(ChildGuard::new(child).finish())
    }

    fn spawn_guarded(&mut self) -> std::io::Result<ChildGuard> {
        let child = self.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
        Ok(ChildGuard::new(child))
    }
}

/// A spawned child that is killed and reaped if the test ends early.
pub struct ChildGuard(Option<Child>);

impl ChildGuard {
    pub fn new(child: Child) -> Self {
        Self(Some(child))
    }

    pub fn child(&mut self) -> &mut Child {
        self.0.as_mut().expect("child not yet finished")
    }

    /// Read one line without letting an unresponsive child hang the test.
    pub fn read_line(&mut self) -> String {
        let stdout = self.child().stdout.take().expect("piped stdout");
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = send.send(result);
        });
        recv.recv_timeout(CHILD_TIMEOUT)
            .expect("child output timed out")
            .expect("read child output")
    }

    /// Wait for the child and drain both pipes concurrently, with one deadline.
    pub fn finish(self) -> Output {
        self.finish_with_timeout(CHILD_TIMEOUT)
    }

    pub fn finish_with_timeout(self, timeout: Duration) -> Output {
        match self.collect(timeout, None) {
            Ok(output) => output,
            Err(stalled) => panic!("{stalled}"),
        }
    }

    /// [`finish_with_timeout`](Self::finish_with_timeout) for a caller that
    /// treats a stall as an answer: exit and both pipes share one deadline
    /// from the call, each stream keeps at most `limit` bytes and the rest is
    /// read and dropped so a chatty child never blocks on a full pipe. A stall
    /// returns `None` and the guard kills the child as it drops.
    pub fn finish_bounded(self, timeout: Duration, limit: usize) -> Option<Output> {
        self.collect(timeout, Some(limit)).ok()
    }

    /// Drain both pipes while polling for exit, all under one deadline.
    fn collect(mut self, timeout: Duration, limit: Option<usize>) -> Result<Output, &'static str> {
        let child = self.child();
        drop(child.stdin.take());
        let deadline = Instant::now() + timeout;
        let (send, recv) = std::sync::mpsc::sync_channel(2);
        for (index, pipe) in [
            child
                .stdout
                .take()
                .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .enumerate()
        {
            let send = send.clone();
            std::thread::spawn(move || {
                let mut data = Vec::new();
                let result = match pipe {
                    Some(mut pipe) => read_capped(&mut pipe, &mut data, limit).map(|()| data),
                    None => Ok(data),
                };
                let _ = send.send((index, result));
            });
        }
        drop(send);
        let status = loop {
            match child.try_wait().expect("poll child") {
                Some(status) => break status,
                None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                None => return Err("child timed out"),
            }
        };
        let mut streams = [Vec::new(), Vec::new()];
        for _ in 0..2 {
            let (index, result) = recv
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|_| "child pipe timed out")?;
            streams[index] = result.expect("read child pipe");
        }
        let [stdout, stderr] = streams;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            reap(&mut child);
        }
    }
}

/// Read `pipe` to its end, keeping at most `limit` bytes (all when `None`).
fn read_capped(
    pipe: &mut dyn Read,
    data: &mut Vec<u8>,
    limit: Option<usize>,
) -> std::io::Result<()> {
    let Some(limit) = limit else {
        return pipe.read_to_end(data).map(|_| ());
    };
    let mut chunk = [0u8; 8192];
    loop {
        let read = pipe.read(&mut chunk)?;
        if read == 0 {
            return Ok(());
        }
        let keep = read.min(limit.saturating_sub(data.len()));
        data.extend_from_slice(&chunk[..keep]);
    }
}

fn reap(child: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => return,
        }
    }
}

/// Publish an executable without ever opening its inode for writing in the
/// multithreaded test process. The single-purpose `cp` child creates the inode;
/// an inherited writer to the input or an older destination cannot hold it busy.
/// The copy is owned by a [`ChildGuard`] and waited on for [`CHILD_TIMEOUT`], so
/// a stalled copy fails the test instead of blocking it (STD-03 R18, R22).
#[cfg(unix)]
pub fn write_executable(path: &Path, contents: impl AsRef<[u8]>) {
    write_executable_with("cp", path, contents, CHILD_TIMEOUT);
}

/// [`write_executable`] with the copier program and the wait's deadline named,
/// so a test can stall the copy.
#[cfg(unix)]
pub(super) fn write_executable_with(
    copier: impl AsRef<std::ffi::OsStr>,
    path: &Path,
    contents: impl AsRef<[u8]>,
    timeout: Duration,
) {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let temp = TempRoot::new(PREFIX).expect("create executable input root");
    let input = temp.path().join("input");
    std::fs::write(&input, contents).expect("write executable input");
    let name = format!(
        ".canon-executable-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let staged = path.parent().expect("executable has parent").join(name);
    let mut copy = ChildGuard::new(
        temp.command(copier)
            .arg(&input)
            .arg(&staged)
            .spawn()
            .expect("launch executable copy"),
    );
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = copy.child().try_wait().expect("poll executable copy") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "executable copy did not finish within {timeout:?}: {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "copy executable: {status}");
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o700))
        .expect("set executable mode");
    std::fs::rename(&staged, path).expect("publish executable");
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("utf-8 output")
}

/// Check the PID only when the kernel exposes this specific held lock.
#[cfg(target_os = "linux")]
#[expect(
    clippy::print_stderr,
    reason = "a missing test capability must be visible"
)]
pub fn assert_lock_holder(error: &str, dir: &Path, holder: u32) {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = std::fs::metadata(dir).expect("stat locked directory");
    let device = metadata.dev();
    let major = ((device >> 8) & 0xfff) | ((device >> 32) & 0xffff_f000);
    let minor = (device & 0xff) | ((device >> 12) & 0xffff_ff00);
    let visible = std::fs::read_to_string("/proc/locks").is_ok_and(|locks| {
        locks.lines().any(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() < 6 || fields[1] != "FLOCK" || fields[4] != holder.to_string() {
                return false;
            }
            let key: Vec<_> = fields[5].split(':').collect();
            key.len() == 3
                && u64::from_str_radix(key[0], 16) == Ok(major)
                && u64::from_str_radix(key[1], 16) == Ok(minor)
                && key[2].parse::<u64>() == Ok(metadata.ino())
        })
    });
    if visible {
        assert!(error.contains(&format!("pid {holder}")), "{error}");
    } else {
        let reason = "holder PID assertion skipped: /proc/locks cannot report the held lock";
        assert!(std::env::var_os("CI").is_none(), "{reason}");
        eprintln!("{reason}");
    }
}

/// Copy `from` into `to`, recursively, keeping each file's mode.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create the copy's folder");
    for entry in std::fs::read_dir(from).expect("read the fixture folder") {
        let entry = entry.expect("read a fixture entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("read an entry's type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy a fixture file");
        }
    }
}

/// Every file and directory under `dir`, relative to it, with a file's
/// bytes and a directory's empty marker, leaving out `.git`: the tree a
/// command that must write nothing is compared on, before and after.
pub fn tree(dir: &Path) -> std::collections::BTreeMap<String, Option<Vec<u8>>> {
    let mut found = std::collections::BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).expect("read a folder of the tree") {
            let path = entry.expect("read an entry of the tree").path();
            let rel = path
                .strip_prefix(dir)
                .expect("an entry lies beneath its folder")
                .display()
                .to_string();
            if rel == ".git" {
                continue;
            }
            if path.is_dir() {
                found.insert(rel, None);
                pending.push(path);
            } else {
                found.insert(rel, Some(std::fs::read(&path).expect("read a file")));
            }
        }
    }
    found
}
