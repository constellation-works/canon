//! `SHA256SUMS`: the digest of every other vendored file, in the form
//! `sha256sum -c` and `shasum -a 256 -c` read, sorted by path bytes.

use crate::format::Tree;
use sha2::{Digest as _, Sha256};
use std::fmt::Write as _;

/// The lines for every file in `files`, `<hex>  <path>`.
pub(super) fn text(files: &Tree) -> String {
    let mut out = String::new();
    for (path, file) in &files.files {
        let digest = Sha256::digest(&file.bytes);
        for byte in digest {
            let _infallible = write!(out, "{byte:02x}");
        }
        out.push_str("  ");
        out.push_str(path);
        out.push('\n');
    }
    out
}
