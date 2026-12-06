//! The pure decisions of `canon setup`: what to do with one file, from what
//! is there, what ships and what the receipt recorded.

use sha2::{Digest as _, Sha256};
use std::fmt::Write as _;

/// What is at a target path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// Nothing.
    Missing,
    /// A regular file with these bytes.
    File(Vec<u8>),
    /// Something setup never touches (a link, a directory), and why.
    Other(String),
}

/// What setup does with one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Write the file; nothing is there.
    Create,
    /// Leave it: it already holds what ships.
    Keep,
    /// Replace it: it still holds what setup wrote last.
    Update,
    /// Delete it: it still holds what setup wrote, and no longer ships.
    Remove,
    /// Nothing to delete: it is already gone.
    Gone,
    /// Leave it: someone else's file or edit, for this reason.
    Preserve(String),
}

/// The SHA-256 of `bytes`, as 64 lowercase hex digits.
pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _infallible = write!(hex, "{byte:02x}");
            hex
        })
}

/// The step for a file that ships `shipped`, where the receipt recorded
/// `recorded` for it, if anything.
pub(super) fn install(found: &Found, shipped: &[u8], recorded: Option<&str>) -> Step {
    match found {
        Found::Missing => Step::Create,
        Found::File(bytes) if bytes.as_slice() == shipped => Step::Keep,
        Found::File(bytes) if recorded == Some(digest(bytes).as_str()) => Step::Update,
        Found::File(_) if recorded.is_some() => {
            Step::Preserve("edited since setup wrote it".into())
        }
        Found::File(_) => Step::Preserve("not written by setup".into()),
        Found::Other(why) => Step::Preserve(why.clone()),
    }
}

/// The step for a file the receipt recorded as `recorded` that is to go:
/// no longer shipped, or removed by `--remove`.
pub(super) fn remove(found: &Found, recorded: &str) -> Step {
    match found {
        Found::Missing => Step::Gone,
        Found::File(bytes) if digest(bytes) == recorded => Step::Remove,
        Found::File(_) => Step::Preserve("edited since setup wrote it".into()),
        Found::Other(why) => Step::Preserve(why.clone()),
    }
}
