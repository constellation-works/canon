//! A probe for the repository walk: a library preloaded into the binary that,
//! each time the binary lists one directory of the repository, tries the
//! repository's exclusive lock from inside that call. The answer is the state
//! of the lock while the walk runs, so no timing or second process is needed.
#![expect(
    clippy::disallowed_methods,
    reason = "a test builds the probe and reads the log it writes"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{CommandDeadline as _, Fixture, text};

/// The directory whose listing the probe reports. No stamp covers it, so only
/// a walk of the whole repository lists it.
const WATCHED: &str = "walk-watched";

/// The library's source. `flock` belongs to the open file, so an exclusive
/// lock on a second open of the root is refused while the binary itself holds
/// a shared one.
const SOURCE: &str = r#"
#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <unistd.h>

DIR *opendir(const char *path) {
    DIR *(*real_opendir)(const char *) = dlsym(RTLD_NEXT, "opendir");
    const char *name = strrchr(path, '/');
    if (name && !strcmp(name + 1, "walk-watched")) {
        int root = open(getenv("WALK_ROOT"), O_RDONLY | O_DIRECTORY);
        const char *state = root < 0 ? "error" : flock(root, LOCK_EX | LOCK_NB) ? "held" : "free";
        if (root >= 0) close(root);
        FILE *log = fopen(getenv("WALK_LOG"), "a");
        if (log) {
            fprintf(log, "%s\n", state);
            fclose(log);
        }
        if (getenv("WALK_LOCK")) rename(getenv("WALK_LOCK_NEXT"), getenv("WALK_LOCK"));
    }
    return real_opendir(path);
}
"#;

/// The built probe, watching one repository.
pub(crate) struct WalkProbe {
    library: PathBuf,
    root: PathBuf,
    log: PathBuf,
}

impl WalkProbe {
    /// Build the probe and give the repository at `root` its watched
    /// directory.
    pub(crate) fn new(fx: &Fixture, root: &Path) -> Self {
        let source = fx.elsewhere("walk-probe.c");
        let library = fx.elsewhere("walk-probe.so");
        std::fs::write(&source, SOURCE).unwrap();
        std::fs::create_dir_all(root.join(WATCHED)).unwrap();
        let built = fx
            .command("cc")
            .args(["-shared", "-fPIC", "-o"])
            .arg(&library)
            .arg(&source)
            .arg("-ldl")
            .output_with_deadline()
            .unwrap();
        assert!(built.status.success(), "{}", text(&built.stderr));
        Self {
            library,
            root: root.to_path_buf(),
            log: fx.elsewhere("walk.log"),
        }
    }

    /// Preload the probe into `command`.
    pub(crate) fn attach<'cmd>(&self, command: &'cmd mut Command) -> &'cmd mut Command {
        command
            .env("LD_PRELOAD", &self.library)
            .env("WALK_ROOT", &self.root)
            .env("WALK_LOG", &self.log)
    }

    /// Preload the probe into `command`, and have the first walk replace the
    /// file at `lock` with the one at `next`.
    pub(crate) fn attach_replacing<'cmd>(
        &self,
        command: &'cmd mut Command,
        lock: &Path,
        next: &Path,
    ) -> &'cmd mut Command {
        self.attach(command)
            .env("WALK_LOCK", lock)
            .env("WALK_LOCK_NEXT", next)
    }

    /// Require that the repository was walked since the last call, and that
    /// its exclusive lock was free each time.
    pub(crate) fn assert_lock_was_free(&self) {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        assert!(!log.is_empty(), "the repository was never walked");
        assert!(
            log.lines().all(|state| state == "free"),
            "a writer was excluded during a walk: {log:?}"
        );
        std::fs::remove_file(&self.log).unwrap();
    }
}
