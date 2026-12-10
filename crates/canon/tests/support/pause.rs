//! A barrier for integration tests: a shim, put first on a child's `PATH`,
//! that pauses the first call of a tool the binary runs until the test
//! releases it, so a test orders two commands by construction, with no
//! sleep or load.
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test writes the shim and its release files"
)]

use super::{ChildGuard, Fixture, text};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A bounded wait leaves time for fixture setup under the nextest deadline.
pub(crate) const WAIT: Duration = Duration::from_secs(30);

/// Release the shim even when an assertion unwinds. The release is a file, not
/// a pipe: it stays once made, so a shim that starts its wait after the release
/// finds it and goes on. A pipe would drop the token with its last descriptor
/// and leave a late shim blocked for good.
pub(crate) struct Release(PathBuf);

impl Release {
    pub(crate) fn new(path: &Path) -> Self {
        Self(path.to_path_buf())
    }

    pub(crate) fn signal(&mut self) {
        std::fs::write(&self.0, b"go\n").expect("write the release");
    }
}

impl Drop for Release {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.0, b"go\n");
    }
}

/// Write an executable `#!/bin/sh` shim at `path`. On its first call (the
/// `marker` is absent) it signals `ready`, waits until `release` exists, then
/// runs `real`; every later call runs `real` at once. The wait polls for the
/// file, so it ends whether the release came before or after the wait began.
/// The release lives in the fixture's folder, which a teardown removes with the
/// release in it; a shim still waiting then exits rather than poll forever.
pub(crate) fn pausing_shim(path: &Path, real: &str, ready: &Path, release: &Path, marker: &Path) {
    pausing_shim_when(path, real, "true", ready, release, marker);
}

/// [`pausing_shim`] for the calls that `when` accepts: `when` is a shell
/// condition over the call's arguments (`"$@"`), tested before the marker.
pub(crate) fn pausing_shim_when(
    path: &Path,
    real: &str,
    when: &str,
    ready: &Path,
    release: &Path,
    marker: &Path,
) {
    use std::os::unix::fs::PermissionsExt;

    let folder = release.parent().expect("the release has a folder");
    std::fs::write(
        path,
        format!(
            "#!/bin/sh\nif {when} && [ ! -e {marker:?} ]; then\n : > {marker:?}\n : > {ready:?}\n \
             while [ ! -e {release:?} ]; do [ -d {folder:?} ] || exit 1; sleep 0.05; done\n\
             fi\nexec {real:?} \"$@\"\n",
            marker = marker.display().to_string(),
            ready = ready.display().to_string(),
            release = release.display().to_string(),
            folder = folder.display().to_string(),
        ),
    )
    .expect("write the shim");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .expect("make the shim executable");
}

/// Wait for the shim's `ready` marker while watching the CLI for an early exit.
pub(crate) fn within_wait(child: &mut ChildGuard, ready: &Path) -> Result<(), String> {
    let deadline = Instant::now() + WAIT;
    loop {
        if ready.exists() {
            return Ok(());
        }
        if let Some(status) = child
            .child()
            .try_wait()
            .map_err(|error| error.to_string())?
        {
            return Err(format!(
                "the command exited before its paused read: {status}"
            ));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "the command did not reach its paused read within {WAIT:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A `PATH` whose `git` pauses on its first call: a [`pausing_shim`] for the
/// host's `git` in its own folder, ahead of the fixture's inherited `PATH`.
/// The shim signals `ready` and waits for `release`.
pub(crate) fn pausing_git(fx: &Fixture, ready: &Path, release: &Path) -> OsString {
    pausing_git_when(fx, "true", ready, release)
}

/// [`pausing_git`] for the first call whose arguments name `subcommand`. The
/// binary runs `git -C <root> ... <subcommand>`, so the shim scans every
/// argument rather than testing the first one.
pub(crate) fn pausing_git_on(
    fx: &Fixture,
    subcommand: &str,
    ready: &Path,
    release: &Path,
) -> OsString {
    let when = format!("case \" $* \" in *\" {subcommand} \"*) true ;; *) false ;; esac");
    pausing_git_when(fx, &when, ready, release)
}

fn pausing_git_when(fx: &Fixture, when: &str, ready: &Path, release: &Path) -> OsString {
    let shim = fx.elsewhere("bin/git");
    let real = fx.command("which").arg("git").output().expect("run which");
    assert!(real.status.success(), "which git failed");
    let marker = fx.elsewhere("paused");
    pausing_shim_when(
        &shim,
        text(&real.stdout).trim(),
        when,
        ready,
        release,
        &marker,
    );
    let inherited = fx
        .command("true")
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .expect("the fixture sets PATH");
    let mut path = shim
        .parent()
        .expect("the shim has a folder")
        .as_os_str()
        .to_os_string();
    path.push(":");
    path.push(inherited);
    path
}
