//! Names the source commit in the version `canon --version` and the MCP server report.
//!
//! Build script for the `canon` crate: it sets `CANON_VERSION` to the package
//! version, followed by the short commit and `-dirty` when the tree had
//! changes (`0.1.0 (a3f8e3f)`), so two builds of one version can be told
//! apart. A build with no git metadata of its own (a crates tarball, or a
//! source tree inside another repository) gets the version alone.
#![expect(
    clippy::disallowed_methods,
    reason = "a build script reads Cargo's environment and runs git; it is not the program"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// Git's short-hash length, fixed so the same commit prints the same text.
const SHORT_HASH: &str = "--short=7";

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    let root = workspace_root();
    let named = match commit(&root) {
        Some(commit) => format!("{version} ({commit})"),
        None => version.to_owned(),
    };
    println!("cargo:rustc-env=CANON_VERSION={named}");
    watch(&root);
}

/// The workspace root, two levels above this crate's manifest directory.
fn workspace_root() -> PathBuf {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    Path::new(&manifest).join("../..")
}

/// The short commit of the checkout rooted at `root`, with `-dirty` when its
/// tree has changes; `None` when `root` is not itself a checkout's top level.
fn commit(root: &Path) -> Option<String> {
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    if Path::new(&top).canonicalize().ok()? != root.canonicalize().ok()? {
        return None;
    }
    let hash = git(root, &["rev-parse", SHORT_HASH, "HEAD"])?;
    // `--no-optional-locks` keeps status from refreshing and writing `index`
    // under `index.lock`: a build beside a concurrent `git add` or `commit`
    // must not fail on that lock, and the write must not bump the index mtime
    // that `watch` reruns on.
    let changes = git(root, &["--no-optional-locks", "status", "--porcelain"])?;
    let dirty = if changes.is_empty() { "" } else { "-dirty" };
    Some(format!("{hash}{dirty}"))
}

/// The trimmed standard output of `git args` in `root`; `None` when git is
/// absent or the command fails.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

/// Rerun when the checked-out commit or the tree changes: the head, the index,
/// and the sources and manifests a change would touch.
fn watch(root: &Path) {
    for path in ["HEAD", "index", "refs"] {
        if let Some(found) = git(root, &["rev-parse", "--git-path", path]) {
            println!("cargo:rerun-if-changed={}", root.join(found).display());
        }
    }
    for path in ["crates", "Cargo.toml", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }
}
